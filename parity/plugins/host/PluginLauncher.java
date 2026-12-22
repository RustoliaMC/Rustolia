import com.destroystokyo.paper.event.server.ServerTickEndEvent;
import com.destroystokyo.paper.event.server.ServerTickStartEvent;
import io.papermc.paper.event.server.ServerResourcesReloadedEvent;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent.Cause;
import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.lang.foreign.Arena;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.TreeSet;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicReference;
import java.util.logging.Logger;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.alchemy.Potions;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import org.apache.commons.lang3.StringUtils;
import org.bukkit.Bukkit;
import org.bukkit.command.CommandSender;
import org.bukkit.command.PluginIdentifiableCommand;
import org.bukkit.command.SimpleCommandMap;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.util.permissions.CraftDefaultPermissions;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.World;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.event.world.WorldInitEvent;
import org.bukkit.event.world.WorldLoadEvent;
import org.bukkit.event.server.ServerCommandEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.permissions.Permission;
import org.bukkit.permissions.PermissionAttachment;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.PluginLoadOrder;
import org.bukkit.util.permissions.DefaultPermissions;
import static org.mockito.Mockito.*;

/** Opt-in local host. JARs run as trusted code with the user's full permissions. */
public final class PluginLauncher extends LiveHost {
    private record Actor(CraftPlayer player, AtomicBoolean online, AtomicReference<Set<String>> joinCommands) {}

    private final ConcurrentHashMap<Integer, Actor> actors = new ConcurrentHashMap<>();
    // Bukkit exposes one unmodifiable, live collection. An iterator remains
    // stable when another region admits or disconnects a player mid-event.
    private final java.util.concurrent.CopyOnWriteArrayList<Player> roster = new java.util.concurrent.CopyOnWriteArrayList<>();
    private final List<Player> online = java.util.Collections.unmodifiableList(roster);
    private final CountDownLatch stop = new CountDownLatch(1);
    private final CountDownLatch finished = new CountDownLatch(1);
    // The native global scheduler requires an owner even for host work.
    private final Plugin consoleOwner = mock(Plugin.class, withSettings().stubOnly());
    // Native entity views share the non-operator defaults like CraftEntity.
    private final PermissibleBase entityPermissions = new PermissibleBase(null);
    private final PluginSet plugins;
    private final CanvasTpsCommand tps;
    private final Listener tpsInput = new Listener() {};
    private final ProfilerCommand profiler;
    private final boolean probeApi = "1".equals(System.getenv("RUSTOLIA_PLUGIN_API_PROBE"));
    private final boolean probeAdmission = "admission".equals(System.getenv("RUSTOLIA_PLUGIN_API_PROBE"));
    private final PlayerStatistics statistics;
    final PlayerVisibility visibility;
    private final PlayerConnections connections;
    private final VirtualChannelManager virtualChannels;
    private final PlayerFeedback feedback;
    private final ServerLimits limits;
    private final PlayerWarnings warnings;
    private final PlayerTeleports teleports;
    private final CanvasRegions regions;
    private final PluginAsyncScheduler async = new PluginAsyncScheduler();
    // Preserve submission order without blocking an owner on native work.
    private final PluginAsyncScheduler nativeConsole = new PluginAsyncScheduler(1, 256, 256);
    private volatile boolean worldVisible;
    private volatile boolean ready;
    private int ticksUntilEventMaskSync = 20;

    PluginLauncher(Arena arena, Path library, PaperPluginManagerImpl manager, SimpleCommandMap map)
            throws ReflectiveOperationException {
        super(arena, library, manager, map);
        statistics = new PlayerStatistics(this, symbols);
        visibility = new PlayerVisibility(this, symbols);
        connections = commands.channels.connections;
        virtualChannels = new VirtualChannelManager((CraftServer) Bukkit.getServer(), symbols, arena);
        feedback = new PlayerFeedback(this, symbols);
        limits = new ServerLimits(scheduler, symbols);
        worlds.bindLimits(limits);
        warnings = new PlayerWarnings(this, symbols);
        teleports = new PlayerTeleports(this, symbols, arena);
        api.bindEntityTransfers(arena);
        regions = new CanvasRegions(symbols, worlds);
        plugins = new PluginSet(api);
        worlds.bindRegions(regions);
        regions.bind(org.bukkit.Bukkit.getServer());
        doReturn(async).when(Bukkit.getServer()).getAsyncScheduler();
        doAnswer(c -> stop.getCount() == 0).when(Bukkit.getServer()).isStopping();
        doReturn(true).when(consoleOwner).isEnabled();
        doReturn("Rustolia").when(consoleOwner).getName();
        doReturn(new PluginDescriptionFile("Rustolia", "1", PluginLauncher.class.getName()))
            .when(consoleOwner).getDescription();
        doReturn(Logger.getLogger("Rustolia")).when(consoleOwner).getLogger();
        doReturn(new LiveTickManager(Bukkit.getServer(), consoleOwner)).when(Bukkit.getServer()).getServerTickManager();
        profiler = new ProfilerCommand(this::liveHealthJson, (sender, report) -> {
            if (stop.getCount() == 0) return;
            if (sender instanceof Player player) {
                player.getScheduler().run(consoleOwner, task -> sender.sendMessage(report), null);
            } else {
                scheduler.execute(consoleOwner, () -> sender.sendMessage(report));
            }
        });
        tps = new CanvasTpsCommand(this::liveHealthJson, profiler);
        var commandMap = Bukkit.getCommandMap();
        // Own the Canvas labels even if a Bukkit default already occupies one.
        commandMap.getKnownCommands().keySet().removeIf(name -> name.equals(tps.getName())
            || tps.getAliases().contains(name));
        commandMap.register("rustolia", tps);
        commandMap.register("rustolia", profiler);
        directory(Bukkit.getServer());
        commands.admission.bind(org.bukkit.Bukkit.getServer());
        commands.channels.bind(org.bukkit.Bukkit.getServer());
    }

    @SuppressWarnings("deprecation")
    private void directory(org.bukkit.Server server) {
        var console = server.getConsoleSender();
        doAnswer(call -> {
            Bootstrap.realStdoutPrintln(PlainTextComponentSerializer.plainText().serialize(call.<Component>getArgument(0)));
            return null;
        }).when(console).sendMessage(any(Component.class));
        org.mockito.stubbing.Answer<Void> messages = call -> {
            var arguments = call.getRawArguments();
            var content = arguments[arguments.length - 1];
            if (content instanceof String[] lines) {
                for (String line : lines) Bootstrap.realStdoutPrintln(line);
            } else {
                Bootstrap.realStdoutPrintln((String) content);
            }
            return null;
        };
        doAnswer(messages).when(console).sendMessage(anyString());
        doAnswer(messages).when(console).sendMessage(any(String[].class));
        doAnswer(messages).when(console).sendMessage(nullable(UUID.class), anyString());
        doAnswer(messages).when(console).sendMessage(nullable(UUID.class), any(String[].class));
        doAnswer(messages).when(console).sendRawMessage(anyString());
        doAnswer(messages).when(console).sendRawMessage(nullable(UUID.class), anyString());
        doAnswer(call -> selectEntities(server, call.getArgument(0), call.getArgument(1)))
            .when(server).selectEntities(nullable(CommandSender.class), nullable(String.class));
        doCallRealMethod().when(server).createWorldBorder();
        commands.bossBars.bind(server);
        doReturn(commands.scoreboards.manager()).when(server).getScoreboardManager();
        doCallRealMethod().when(server).getScoreboardCriteria(nullable(String.class));
        var holder = org.bukkit.inventory.InventoryHolder.class;
        var type = org.bukkit.event.inventory.InventoryType.class;
        var component = net.kyori.adventure.text.Component.class;
        // CraftServer's implementations validate inputs and use CraftInventoryCreator.
        doCallRealMethod().when(server).createInventory(nullable(holder), anyInt());
        doCallRealMethod().when(server).createInventory(nullable(holder), anyInt(), nullable(component));
        doCallRealMethod().when(server).createInventory(nullable(holder), anyInt(), nullable(String.class));
        doCallRealMethod().when(server).createInventory(nullable(holder), nullable(type));
        doCallRealMethod().when(server).createInventory(nullable(holder), nullable(type), nullable(component));
        doCallRealMethod().when(server).createInventory(nullable(holder), nullable(type), nullable(String.class));
        doAnswer(call -> commands.operators.list()).when(server).getOperators();
        doAnswer(call -> { stop.countDown(); return null; }).when(server).shutdown();
        doReturn(online).when(server).getOnlinePlayers();
        doAnswer(call -> advancements.get(call.getArgument(0)))
            .when(server).getAdvancement(nullable(org.bukkit.NamespacedKey.class));
        doAnswer(call -> advancements.iterator()).when(server).advancementIterator();
        doAnswer(call -> {
            String name = call.getArgument(0);
            if (name == null) throw new IllegalArgumentException("name cannot be null");
            return server.getWorlds().stream().filter(w -> name.equalsIgnoreCase(w.getName())).findFirst().orElse(null);
        }).when(server).getWorld(nullable(String.class));
        doThrow(new UnsupportedOperationException("Unsupported in region threading"))
            .when(server).unloadWorld(nullable(String.class), anyBoolean());
        doThrow(new UnsupportedOperationException("Unsupported in region threading"))
            .when(server).unloadWorld(nullable(org.bukkit.World.class), anyBoolean());
        doAnswer(call -> {
            String name = call.getArgument(0);
            var world = com.google.common.base.Preconditions.checkNotNull(server.getWorld(name), "Unknown world with name " + name);
            server.unloadWorldAsync(world, call.getArgument(1), call.getArgument(2));
            return null;
        }).when(server).unloadWorldAsync(nullable(String.class), anyBoolean(), org.mockito.ArgumentMatchers.any());
        doAnswer(call -> {
            unloadWorld(call.getArgument(0), call.getArgument(1), call.getArgument(2));
            return null;
        }).when(server).unloadWorldAsync(nullable(org.bukkit.World.class), anyBoolean(), org.mockito.ArgumentMatchers.any());
        doAnswer(call -> worlds.byUid(call.getArgument(0), server.getWorlds())).when(server).getWorld(any(UUID.class));
        // CraftServer handles substring matches, permission subscriptions,
        // and BroadcastMessageEvent on this view.
        doCallRealMethod().when(server).matchPlayer(nullable(String.class));
        doCallRealMethod().when(server).broadcastMessage(anyString());
        doCallRealMethod().when(server).broadcast(anyString(), anyString());
        doCallRealMethod().when(server).broadcast(any(net.kyori.adventure.text.Component.class));
        doCallRealMethod().when(server).broadcast(any(net.kyori.adventure.text.Component.class), anyString());
        doAnswer(call -> {
            UUID id = call.getArgument(0);
            if (id == null) throw new IllegalArgumentException("uuid cannot be null");
            var player = server.getPlayer(id);
            if (player != null) return player;
            // Prefer the event actor while its state is still being published.
            Entity[] local = { MobSnapshot.current.get(), MobSnapshot.target.get(), StandEvents.current.get(),
                PlateEvents.current.get(), LaunchEvents.current.get(), ArrowEvents.current.get(),
                RocketEvents.current.get(), FireballEvents.current.get(), BoatEvents.current.get(),
                FallingEvents.current.get(), HopperEvents.current.get(), GroundItemView.child.get(), TntEvents.current.get(),
                CrystalEvents.current.get(), FrameEvents.current.get(), DecorationEvents.current.get() };
            for (Entity entity : local) {
                if (entity != null && id.equals(entity.getUniqueId()) && ownsEntity(entity)) return entity;
            }
            for (int dimension = 0; dimension < 3; dimension++) {
                var level = worlds.level(dimension);
                if (level == null) continue;
                var entity = level.liveEntity(id);
                if (entity != null) return entity;
            }
            return null;
        }).when(server).getEntity(nullable(UUID.class));
    }

    static List<Entity> selectEntities(org.bukkit.Server server, CommandSender sender, String selector) {
        java.util.Objects.requireNonNull(sender, "sender");
        java.util.Objects.requireNonNull(selector, "selector");
        if (!selector.startsWith("@")) {
            var exact = server.getPlayerExact(selector);
            return exact == null ? List.of() : List.of(exact);
        }

        var reader = new com.mojang.brigadier.StringReader(selector);
        net.minecraft.commands.arguments.selector.EntitySelector query;
        try {
            query = new net.minecraft.commands.arguments.selector.EntitySelectorParser(reader, true).parse();
            if (reader.canRead()) throw new IllegalArgumentException("Invalid entity selector: " + selector);
        } catch (com.mojang.brigadier.exceptions.CommandSyntaxException error) {
            throw new IllegalArgumentException("Invalid entity selector: " + selector, error);
        }
        var origin = sender instanceof Entity entity ? entity.getLocation()
            : sender instanceof org.bukkit.command.BlockCommandSender block ? block.getBlock().getLocation().add(.5, .5, .5)
            : server.getWorlds().stream().findFirst().map(World::getSpawnLocation).orElse(null);
        var candidates = new java.util.LinkedHashMap<UUID, Entity>();
        char kind = selector.charAt(1);
        if (kind == 's') {
            if (sender instanceof Entity entity) candidates.put(entity.getUniqueId(), entity);
        } else {
            for (var player : server.getOnlinePlayers()) candidates.put(player.getUniqueId(), player);
            if (kind == 'e') {
                for (var world : server.getWorlds()) {
                    for (var entity : world.getEntities()) candidates.putIfAbsent(entity.getUniqueId(), entity);
                }
            }
        }

        // Canvas's parser validates the syntax. Apply the options supported by the live Bukkit views.
        java.util.function.Predicate<Entity> filter = entity -> true;
        int start = selector.indexOf('[');
        if (start >= 0) {
            for (String field : selector.substring(start + 1, selector.length() - 1).split(",")) {
                if (field.isBlank()) continue;
                var option = field.trim().split("\\s*=\\s*", 2);
                filter = filter.and(switch (option[0]) {
                    case "type" -> {
                        boolean negate = option[1].startsWith("!");
                        var key = org.bukkit.NamespacedKey.fromString(negate ? option[1].substring(1) : option[1]);
                        yield entity -> negate != entity.getType().getKey().equals(key);
                    }
                    case "distance" -> {
                        var range = option[1].split("\\.\\.", -1);
                        double min = range[0].isEmpty() ? 0 : Double.parseDouble(range[0]);
                        double max = range.length == 1 ? min
                            : range[1].isEmpty() ? Double.POSITIVE_INFINITY : Double.parseDouble(range[1]);
                        yield entity -> origin != null && entity.getWorld() == origin.getWorld()
                            && distanceSquared(origin, entity) >= min * min && distanceSquared(origin, entity) <= max * max;
                    }
                    case "limit" -> entity -> true;
                    default -> throw new IllegalArgumentException("Unsupported selector option: " + option[0]);
                });
            }
        }
        var matches = new java.util.ArrayList<>(candidates.values().stream().filter(filter).toList());
        if (kind == 'p' && origin != null) {
            matches.sort(java.util.Comparator.comparingDouble(entity -> distanceSquared(origin, entity)));
        } else if (kind == 'r') {
            java.util.Collections.shuffle(matches);
        }
        return List.copyOf(matches.subList(0, Math.min(matches.size(), query.getMaxResults())));
    }

    private static double distanceSquared(org.bukkit.Location origin, Entity entity) {
        var at = entity.getLocation();
        return at == null || at.getWorld() != origin.getWorld()
            ? Double.POSITIVE_INFINITY : at.distanceSquared(origin);
    }

    private Actor actor(int id, String name, UUID uuid) {
        var pending = commands.admission.takeLoginPlayer(id);
        var player = pending != null ? pending
            : CraftHandles.player(id, new com.mojang.authlib.GameProfile(uuid, name));
        var tasks = scheduler.entity(id);
        var handle = player.getHandle();
        doAnswer(call -> io.papermc.paper.adventure.PaperAdventure.asVanilla(player.displayName()))
            .when(handle).getDisplayName();
        visibility.attach(player, id);
        doAnswer(call -> org.bukkit.craftbukkit.block.CraftBlock.notchToBlockFace(
            net.minecraft.core.Direction.fromYRot(player.getYaw()))).when(player).getFacing();
        doAnswer(call -> player.getLocation().getChunk()).when(player).getChunk();
        doAnswer(call -> worlds.player(id)).when(player).getWorld();
        worlds.distances.attach(player, id);
        connections.attach(player, id);
        feedback.attach(player, id);
        commands.channels.attach(player, id);
        commands.packs.attach(player, id);
        LifeEvents.attach(player);
        statistics.attach(player, id);
        doAnswer(call -> advancements.progress(id, call.getArgument(0)))
            .when(player).getAdvancementProgress(nullable(org.bukkit.advancement.Advancement.class));
        warnings.attach(player, id);
        teleports.attach(player, id);
        doReturn(tasks).when(player).getScheduler();
        var online = new AtomicBoolean(true);
        doAnswer(ignored -> online.get()).when(player).isOnline();
        doAnswer(ignored -> online.get()).when(player).isConnected();
        doAnswer(ignored -> online.get() && !player.isDead()).when(player).isValid();
        doAnswer(ignored -> online.get()).when(player).isInWorld();
        // CraftHumanEntity passes itself as the parent. Attachments and
        // subscriptions must point back to the same login seen by plugins.
        commands.operators.attach(player, id, uuid);
        org.mockito.stubbing.Answer<Object> query = call -> {
            commands.operators.refresh(player);
            return call.callRealMethod();
        };
        doAnswer(query).when(player).hasPermission(nullable(String.class));
        doAnswer(query).when(player).hasPermission(nullable(Permission.class));
        doAnswer(query).when(player).isPermissionSet(nullable(String.class));
        doAnswer(query).when(player).isPermissionSet(nullable(Permission.class));
        doAnswer(query).when(player).getEffectivePermissions();
        doCallRealMethod().when(player).recalculatePermissions();
        doCallRealMethod().when(player).addAttachment(nullable(Plugin.class));
        doCallRealMethod().when(player).addAttachment(nullable(Plugin.class), nullable(String.class), anyBoolean());
        doCallRealMethod().when(player).addAttachment(nullable(Plugin.class), anyInt());
        doCallRealMethod().when(player).addAttachment(nullable(Plugin.class), nullable(String.class), anyBoolean(), anyInt());
        doCallRealMethod().when(player).removeAttachment(nullable(PermissionAttachment.class));
        commands.attach(player);
        commands.admission.attach(player);
        LiveGame.attachPlayerMethods(this, player);
        PlayerEntityExtraEvents.bindSignOpen(manager, player);
        return new Actor(player, online, new AtomicReference<>());
    }

    @Override boolean ownsEntity(Entity entity) {
        if (regions.disabling()) return true;
        if (SpectatorEvents.owns(entity)) return true;
        if (entity != null && TntEvents.current.get() == entity) return true;
        if (PlateEvents.current.get() == entity && entity != null) return true;
        if (entity instanceof org.bukkit.entity.EnderCrystal) return CrystalEvents.current.get() == entity
            && owns(entity.getWorld(), entity.getLocation().getBlockX() >> 4, entity.getLocation().getBlockZ() >> 4);
        if (entity instanceof org.bukkit.entity.FishHook) return FishingEvents.current.get() == entity;
        if (entity instanceof org.bukkit.entity.LeashHitch) return KnotEvents.current.get() == entity;
        if (entity instanceof org.bukkit.entity.LlamaSpit && FangEvents.spit.get() == entity) return true;
        if (entity instanceof org.bukkit.entity.EvokerFangs) return FangEvents.current.get() == entity;
        if (entity instanceof org.bukkit.entity.ArmorStand) return StandEvents.current.get() == entity;
        if (entity instanceof org.bukkit.entity.Cushion) return CushionEvents.current.get() == entity;
        if (entity instanceof org.bukkit.entity.Painting) return DecorationEvents.current.get() == entity;
        if (entity instanceof org.bukkit.entity.ItemFrame) return FrameEvents.current.get() == entity;
        if (entity instanceof org.bukkit.entity.Boat || entity instanceof org.bukkit.entity.Minecart)
            return BoatEvents.owns(entity);
        if (entity instanceof org.bukkit.entity.FallingBlock) return FallingEvents.current.get() == entity;
        if (entity instanceof org.bukkit.entity.Item) return HopperEvents.current.get() == entity || GroundItemView.child.get() == entity;
        if (entity instanceof org.bukkit.entity.Mob
            && (MobSnapshot.current.get() == entity || MobSnapshot.target.get() == entity || TargetEvents.previous(entity)
                || ConversionEvents.candidate.get() == entity || BreedEvents.owns(entity) || RaidEvents.owns(entity)
                || AnimalEvents.leashAnimal.get() == entity || BoatEvents.passenger(entity))) return true;
        var change = CauldronEvents.current.get();
        if (entity instanceof org.bukkit.entity.Mob && change != null && change.getEntity() == entity) return true;
        if (entity instanceof org.bukkit.entity.Animals) return AnimalEvents.current.get() == entity;
        if (entity instanceof org.bukkit.entity.LightningStrike) return LightningEvents.current.get() == entity;
        if (entity instanceof org.bukkit.entity.Projectile && LaunchEvents.current.get() == entity) return true;
        if ((entity instanceof org.bukkit.entity.Breeze || entity instanceof org.bukkit.entity.Witch
            || entity instanceof org.bukkit.entity.Snowman || entity instanceof org.bukkit.entity.Llama) && LaunchEvents.current.get() != null
            && LaunchEvents.current.get().getShooter() == entity) return true;
        if (entity instanceof org.bukkit.entity.AbstractArrow) return ArrowEvents.current.get() == entity;
        if (entity instanceof org.bukkit.entity.Monster && ArrowEvents.current.get() != null
            && ArrowEvents.current.get().getShooter() == entity) return true;
        if (entity instanceof org.bukkit.entity.SizedFireball) return FireballEvents.current.get() == entity;
        if ((entity instanceof org.bukkit.entity.Blaze || entity instanceof org.bukkit.entity.Ghast)
            && FireballEvents.current.get() != null
            && FireballEvents.current.get().getShooter() == entity) return true;
        if (entity instanceof org.bukkit.entity.Firework) return RocketEvents.current.get() == entity;
        if (entity instanceof org.bukkit.entity.Villager && RocketEvents.owns(entity)) return true;
        if (entity instanceof org.bukkit.entity.AreaEffectCloud) return CloudEvents.current.get() == entity;
        int id = entity.getEntityId();
        var actor = actors.get(id);
        return actor != null && entity == actor.player && scheduler.ownsEntity(id);
    }

    @Override List<Player> onlinePlayers() {
        return online;
    }

    @Override void onPlayerSave(int id, boolean quit) {
        // A disconnect keeps the actor until the native entity retires. Do
        // not republish it in the online roster after the quit callback.
        var actor = actors.get(id);
        if (ready && actor != null)
            manager.callEvent(new io.canvasmc.canvas.event.PlayerSaveEvent(actor.player, quit));
    }

    @Override void onPlayer(String name, UUID uuid, int id, int x, int z, Lifecycle event) {
        if (!ready) return;
        if (event == Lifecycle.JOIN) {
            var joining = actor(id, name, uuid);
            if (actors.putIfAbsent(id, joining) != null) throw new IllegalStateException("Duplicate player join");
            virtualChannels.attach(joining.player, joining.player.getAddress());
        }
        var actor = actors.get(id);
        if (actor == null) return;
        if (event == Lifecycle.JOIN) roster.add(actor.player);
        if (event == Lifecycle.QUIT) commands.admission.markSeen(actor.player);
        try {
            if (event == Lifecycle.JOIN) {
                if (probeApi && name.equals("BridgeProbe")) LiveApiProbe.verify(this, actor.player);
                commands.channels.advertise(id);
                PaperExtraEvents.beforeJoin(manager, actor.player);
                PlayerEntityExtraEvents.addedToWorld(manager, actor.player, actor.player.getWorld());
            }
            var personal = event == Lifecycle.QUIT ? commands.menus.disconnect(actor.player) : null;
            notifyPlayer(actor.player, event);
            if (personal != null) {
                new org.bukkit.event.inventory.InventoryCloseEvent(personal,
                    org.bukkit.event.inventory.InventoryCloseEvent.Reason.UNLOADED).callEvent();
            }
            if (event == Lifecycle.JOIN && PaperExtraEvents.listeningForCommands()) {
                actor.joinCommands.set(PaperExtraEvents.commandLabels(manager, actor.player));
            }
            if (event == Lifecycle.QUIT) {
                PlayerEntityExtraEvents.removedFromWorld(manager, actor.player, actor.player.getWorld());
                PaperExtraEvents.connectionClosed(manager, actor.player);
            }
        } finally {
            if (event == Lifecycle.QUIT) {
                commands.menus.detach(actor.player);
                actor.online.set(false);
                virtualChannels.detach(actor.player);
                commands.bossBars.detach(actor.player);
                commands.scoreboards.detach(actor.player);
                commands.presentation.detach(id);
                visibility.detach(id);
                commands.channels.detach(id);
                commands.packs.detach(id);
                roster.remove(actor.player);
            }
        }
    }

    @Override Set<String> commandLabels(Player player) {
        var actor = actors.get(player.getEntityId());
        var labels = actor == null ? null : actor.joinCommands.getAndSet(null);
        return labels == null ? super.commandLabels(player) : labels;
    }

    private void unloadWorld(World world, boolean save,
            java.util.function.Consumer<io.canvasmc.canvas.WorldUnloadResult> callback) {
        java.util.Objects.requireNonNull(world, "world");
        java.util.Objects.requireNonNull(callback, "callback");
        MountedWorlds.requireGlobal("Can only unload worlds on global tick");
        if (!Bukkit.getServer().isStopping() && WorldLifecycleEvents.listeningForUnload()) {
            int dimension;
            try {
                dimension = worlds.index(world);
            } catch (IllegalArgumentException unavailable) {
                worlds.unload(world, save, callback);
                return;
            }
            if (api.unloadCheck(dimension) == io.canvasmc.canvas.WorldUnloadResult.SUCCESS.ordinal()
                    && !WorldLifecycleEvents.allowUnload(manager, world)) {
                callback.accept(io.canvasmc.canvas.WorldUnloadResult.FAIL_UNLOAD_EVENT);
                return;
            }
        }
        worlds.unload(world, save, callback);
    }

    @Override int onEdit(long nameHi, long nameLo, long uuidHi, long uuidLo,
                         int x, int y, int z, int old, int next,
                         int ax, int ay, int az, int hand, int item, int count) throws Throwable {
        if (!ready) return 1;
        var uuid = new UUID(uuidHi, uuidLo);
        var actor = actors.get(scheduler.findEntity(uuid));
        if (actor == null || !actor.online.get() || !actor.player.getName().equals(playerName(nameHi, nameLo))) {
            return 1;
        }
        if (hand == -1) {
            var event = new org.bukkit.event.block.BlockBreakEvent(actor.player.getWorld().getBlockAt(x, y, z), actor.player);
            event.setExpToDrop(count);
            manager.callEvent(event);
            if (event.isCancelled()) return 1;
            return (int) breakRewards.invokeExact(event.isDropItems() ? 1 : 0, event.getExpToDrop());
        }
        var pos = new BlockPos(x, y, z);
        if (probeApi && actor.player.getName().equals("BridgeSetup")) {
            LiveApiProbe.verifyPreview(this, actor.player, pos, next);
        }
        var held = placementStack(item, count, next);
        var slot = hand == 1 ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND;
        return BlockEvents.dispatch(manager, actor.player.getWorld(), actor.player, pos,
            Block.stateById(old), new BlockPos(ax, ay, az), held, slot);
    }

    // The fixed placement callback accepts exactly the plain water
    // component for this conversion. Rust rejects any additional patch.
    static ItemStack placementStack(int item, int count, int next) {
        var type = BuiltInRegistries.ITEM.byId(item);
        if ((type == Items.POTION || type == Items.SPLASH_POTION || type == Items.LINGERING_POTION)
            && Block.stateById(next).is(Blocks.MUD)) {
            return PotionContents.createItemStack(type, Potions.WATER).copyWithCount(count);
        }
        return new ItemStack(type, count);
    }

    private static final Set<String> NATIVE_CONSOLE_COMMANDS = Set.of(
        "save-all", "save-on", "save-off", "op", "deop", "whitelist", "ban", "banlist",
        "pardon", "ban-ip", "pardon-ip", "kick", "say", "tick", "time", "weather",
        "gamerule", "difficulty", "gamemode", "defaultgamemode", "tp", "teleport",
        "give", "clear", "summon", "kill", "seed", "effect", "enchant", "xp",
        "experience", "forceload", "setworldspawn", "spawnpoint", "worldborder",
        "datapack", "reload", "locate", "scoreboard", "team", "bossbar", "tag",
        "title", "tellraw", "playsound", "stopsound", "particle", "fill", "setblock",
        "clone", "spreadplayers", "transfer", "setidletimeout", "execute", "function", "data");

    boolean dispatchNative(CommandSender sender, String body) {
        String label = body.split(" ", 2)[0];
        if (sender instanceof Entity entity) {
            var permissions = java.lang.reflect.Proxy.isProxyClass(entity.getClass()) ? entityPermissions : entity;
            String node = switch (label) {
                case "tp" -> "teleport";
                case "xp" -> "experience";
                default -> label;
            };
            if (!permissions.isOp() && !permissions.hasPermission("minecraft.command." + node)) return false;
            if (body.contains(" @") && !permissions.isOp()
                    && !permissions.hasPermission("minecraft.command.selector")) return false;
            // Capture identity on the owner. Never resolve @s as the console,
            // or replace literal text in a chat or component argument.
            if (label.equals("kill") && body.equals("kill")) body = "kill @s";
            if (Set.of("tag", "kill", "tp", "teleport", "give", "clear", "enchant", "title", "tellraw").contains(label)
                    && (body.startsWith(label + " @s ") || body.equals(label + " @s"))) {
                body = label + " " + entity.getUniqueId() + body.substring(label.length() + 3);
            }
        } else if (consoleBuiltin(sender, body)) {
            return true;
        }
        if (!NATIVE_CONSOLE_COMMANDS.contains(label)) return false;
        String command = body;
        // The native dispatcher may need the calling region or global tick.
        // Never wait for that work from inside the Bukkit callback.
        try {
            nativeConsole.runNow(consoleOwner, task -> {
                String output = runNativeConsoleCommand(command);
                if (output != null && !(sender instanceof Entity)) {
                    scheduler.execute(consoleOwner, () -> output.lines().filter(line -> !line.isEmpty()).forEach(sender::sendMessage));
                }
            });
        } catch (java.util.concurrent.RejectedExecutionException full) {
            return false;
        }
        return true;
    }

    // Bukkit dispatch belongs to the global scheduler. Return native work to the
    // console reader so a command can wait for global or region callbacks.
    @SuppressWarnings("deprecation")
    private Runnable runConsoleCommand(String line) {
        var sender = Bukkit.getConsoleSender();
        var event = new ServerCommandEvent(sender, line);
        if (!event.callEvent()) return null;
        String commandLine = event.getCommand();
        var body = StringUtils.normalizeSpace(commandLine);
        if (body.startsWith("/")) body = body.substring(1).trim();
        if (consoleBuiltin(sender, body) || commands.dispatchCommand(sender, commandLine, false)) return null;
        return () -> {
            String nativeOut = runNativeConsoleCommand(commandLine);
            if (nativeOut == null) {
                if (PaperExtraEvents.listening(org.bukkit.event.command.UnknownCommandEvent.getHandlerList())) {
                    scheduler.execute(consoleOwner, () -> PaperExtraEvents.unknownConsoleCommand(manager, sender, commandLine));
                } else {
                    sender.sendMessage("Unknown command. Type help for available commands.");
                }
            } else {
                for (String message : nativeOut.split("\n")) {
                    if (!message.isEmpty()) sender.sendMessage(message);
                }
                // Successful reloads are reported once by LiveHost action 265.
            }
        };
    }

    @SuppressWarnings("deprecation")
    private boolean consoleBuiltin(CommandSender sender, String body) {
        var words = body.split(" ");
        String commandLabel = words[0].toLowerCase(Locale.ROOT);
        switch (commandLabel) {
            case "tps", "bukkit:tps", "paper:tps", "canvas:tps", "rustolia:tps" -> {
                tps.execute(sender, commandLabel, Arrays.copyOfRange(words, 1, words.length));
                return true;
            }
            case "profiler", "rustolia:profiler", "canvas:profiler" -> {
                profiler.execute(sender, commandLabel, Arrays.copyOfRange(words, 1, words.length));
                return true;
            }
            default -> {}
        }
        String label = body.toLowerCase(Locale.ROOT);
        switch (label) {
            case "stop", "minecraft:stop" -> stop.countDown();
            case "" -> {}
            case "plugins", "pl", "bukkit:plugins", "bukkit:pl" -> {
                var names = Arrays.stream(manager.getPlugins()).filter(Plugin::isEnabled)
                    .map(Plugin::getName).sorted(String.CASE_INSENSITIVE_ORDER).toList();
                sender.sendMessage("Plugins (" + names.size() + "): " + String.join(", ", names));
            }
            case "version", "ver", "bukkit:version", "bukkit:ver" ->
                sender.sendMessage(Bukkit.getVersion() + " (Bukkit API " + Bukkit.getBukkitVersion() + ")");
            case "list", "list uuids", "minecraft:list", "minecraft:list uuids" -> {
                boolean uuids = label.endsWith(" uuids");
                var names = online.stream().map(player -> uuids
                    ? player.getName() + " (" + player.getUniqueId() + ")" : player.getName()).toList();
                sender.sendMessage("There are " + names.size() + " of a max of " + Bukkit.getMaxPlayers()
                    + " players online: " + String.join(", ", names));
            }
            case "status", "rustolia:status" -> {
                for (String outLine : liveStatus().split("\n")) {
                    if (!outLine.isEmpty()) sender.sendMessage(outLine);
                }
            }
            case "help", "bukkit:help", "minecraft:help" -> {
                var labels = new TreeSet<>(List.of(
                    "help", "list", "pl", "plugins", "profiler", "status", "stop", "tps", "ver", "version"));
                labels.addAll(NATIVE_CONSOLE_COMMANDS);
                Bukkit.getCommandMap().getKnownCommands().forEach((name, command) -> {
                    if (command instanceof PluginIdentifiableCommand owned) {
                        var plugin = owned.getPlugin();
                        if (plugin == null || !plugin.isEnabled()) return;
                    }
                    labels.add(name);
                });
                sender.sendMessage("Available console commands: " + String.join(", ", labels));
            }
            default -> { return false; }
        }
        return true;
    }

    private void console() {
        try {
            var input = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
            for (String line; stop.getCount() != 0 && (line = input.readLine()) != null;) {
                String command = line.strip();
                String label = command.startsWith("/") ? command.substring(1).strip() : command;
                if (label.isEmpty()) continue;
                var completed = new CountDownLatch(1);
                var fallback = new AtomicReference<Runnable>();
                scheduler.execute(consoleOwner, () -> {
                    try {
                        if (stop.getCount() != 0) fallback.set(runConsoleCommand(command));
                    } catch (RuntimeException error) {
                        Bootstrap.realStdoutPrintln("Command failed: " + error);
                    } catch (Error error) {
                        failure.compareAndSet(null, error);
                        stop.countDown();
                    } finally {
                        completed.countDown();
                    }
                });
                // Commands read from a pipe must finish before the following stop or EOF.
                while (!completed.await(250, TimeUnit.MILLISECONDS) && stop.getCount() != 0) {
                    // Shutdown may cancel the task before its callback runs.
                }
                if (stop.getCount() != 0 && fallback.get() != null) fallback.get().run();
            }
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
        } catch (IOException | RuntimeException error) {
            if (stop.getCount() != 0) failure.compareAndSet(null, error);
        } finally {
            stop.countDown();
        }
    }

    boolean worldVisible() {
        return worldVisible;
    }

    private void observeGlobalTick(LiveTickManager tickManager) {
        if (--ticksUntilEventMaskSync == 0) {
            syncEventMask();
            ticksUntilEventMaskSync = 20;
        }
        boolean startListening = ServerTickStartEvent.getHandlerList().getRegisteredListeners().length > 0;
        if (!startListening && ServerTickEndEvent.getHandlerList().getRegisteredListeners().length == 0) {
            tickManager.observe();
            return;
        }

        // The native queue calls us once per global tick, before it advances game clocks.
        // The end event measures this Java callback, which has no native tick-end hook.
        int tick = tickManager.nextObservedTick();
        long started = System.nanoTime();
        if (startListening) {
            manager.callEvent(new ServerTickStartEvent(tick));
        }
        tickManager.observe();
        if (ServerTickEndEvent.getHandlerList().getRegisteredListeners().length > 0) {
            long budget = tickManager.isSprinting() ? 0 : (long) (1_000_000_000.0 / tickManager.getTickRate());
            long elapsed = System.nanoTime() - started;
            manager.callEvent(new ServerTickEndEvent(tick, elapsed / 1_000_000.0, budget - elapsed));
        }
    }

    private org.bukkit.craftbukkit.help.SimpleHelpMap helpMap() {
        return (org.bukkit.craftbukkit.help.SimpleHelpMap) Bukkit.getHelpMap();
    }

    @Override void onResourcesReloaded(ServerResourcesReloadedEvent.Cause cause) {
        scheduler.execute(consoleOwner, () -> {
            commands.brigadier.rebuild(Cause.RELOAD);
            var help = helpMap();
            help.clear();
            help.initializeGeneralTopics();
            help.initializeCommands();
            refreshCommands(-1);
            super.onResourcesReloaded(cause);
        });
    }

    @SuppressWarnings({"deprecation", "removal"})
    private void startPlugins() {
        worlds.distances.attach(org.bukkit.Bukkit.getServer());
        limits.attach(Bukkit.getServer());
        var tickManager = (LiveTickManager) Bukkit.getServer().getServerTickManager();
        scheduler.runAtFixedRate(consoleOwner, task -> observeGlobalTick(tickManager), 1, 1);
        if (probeApi) plugins.verifyActivePreflight();
        plugins.load(manager, commands.brigadier);
        var config = Bukkit.getServer().spigot();
        boolean earlyPermissions = config.getPaperConfig().getBoolean("misc.load-permissions-yml-before-plugins", true);
        if (earlyPermissions) PluginProbe.loadCustomPermissions(manager, PluginLibraries.serverRoot(), config.getBukkitConfig());
        var help = helpMap();
        help.clear();
        help.initializeGeneralTopics();
        plugins.enable(manager, PluginLoadOrder.STARTUP);
        syncEventMask();
        worldVisible = true;
        for (var world : worlds.list()) {
            new WorldInitEvent(world).callEvent();
            new WorldLoadEvent(world).callEvent();
        }
        plugins.enable(manager, PluginLoadOrder.POSTWORLD);
        syncEventMask();
        commands.brigadier.rebuild(Cause.INITIAL);
        DefaultPermissions.registerCorePermissions();
        CraftDefaultPermissions.registerCorePermissions();
        if (!earlyPermissions) PluginProbe.loadCustomPermissions(manager, PluginLibraries.serverRoot(), config.getBukkitConfig());
        help.initializeCommands();
        manager.callEvent(new io.papermc.paper.threadedregions.RegionizedServerInitEvent());
        manager.callEvent(new ServerLoadEvent(ServerLoadEvent.LoadType.STARTUP));
        ready = true;
    }

    @Override void onServer(int port) throws Exception {
        try {
            // Older native hosts handle bare operator /tps before Bukkit's
            // command exchange. Its equivalent subcommand reaches the map.
            manager.registerEvent(PlayerCommandPreprocessEvent.class, tpsInput, EventPriority.HIGHEST, (listener, raw) -> {
                var event = (PlayerCommandPreprocessEvent) raw;
                if (event.getMessage().strip().equalsIgnoreCase("/tps")) event.setMessage("/tps server");
            }, consoleOwner, true);
            runPlugins(port);
        } finally {
            HandlerList.unregisterAll(tpsInput);
        }
    }

    private void runPlugins(int port) throws Exception {
        doReturn(port).when(Bukkit.getServer()).getPort();
        scheduler.startup(this::startPlugins);
        if (probeAdmission) {
            LiveApiProbe.verifyAdmission(this, port);
            Bootstrap.realStdoutPrintln("RUSTOLIA LIVE ADMISSION VERIFIED");
            return;
        }
        if ("worlds".equals(System.getenv("RUSTOLIA_PLUGIN_API_PROBE"))) {
            LiveApiProbe.verifyMountedWorlds(this, port);
            Bootstrap.realStdoutPrintln("RUSTOLIA LIVE WORLD LIFECYCLE VERIFIED");
            return;
        }
        if ("async-chunks".equals(System.getenv("RUSTOLIA_PLUGIN_API_PROBE"))) {
            LiveApiProbe.verifyAsyncChunkLoads(this, false);
            Bootstrap.realStdoutPrintln("RUSTOLIA LIVE ASYNC CHUNKS VERIFIED");
            return;
        }
        if ("advancements".equals(System.getenv("RUSTOLIA_PLUGIN_API_PROBE"))) {
            boolean reopen = Boolean.getBoolean("rustolia.probe.advancementReopen");
            LiveApiProbe.verifyAdvancementsAndAsyncChunks(this, port, reopen);
            Bootstrap.realStdoutPrintln("RUSTOLIA LIVE ADVANCEMENTS AND ASYNC CHUNKS VERIFIED (reopen=" + reopen + ")");
            return;
        }
        if ("player-storage".equals(System.getenv("RUSTOLIA_PLUGIN_API_PROBE"))) {
            int phase = Integer.getInteger("rustolia.probe.storagePhase", 0);
            LiveApiProbe.verifyRecipeBookAndRespawn(this, port, phase);
            Bootstrap.realStdoutPrintln("RUSTOLIA LIVE RECIPE BOOK AND RESPAWN VERIFIED (phase=" + phase + ")");
            return;
        }
        if (probeApi && Integer.getInteger("rustolia.probe.configFlags", 0) == 1) {
            PluginAsyncSchedulerTest.verify();
        }
        Bootstrap.realStdoutPrintln("RUSTOLIA READY 127.0.0.1:" + port);
        Thread.ofPlatform().name("Rustolia console").daemon(true).start(this::console);
        while (!stop.await(250, TimeUnit.MILLISECONDS)) {
            if (failure.get() != null || scheduler.taskFailure() != null) break;
            scheduler.collectCompleted();
            regions.drainMigrations();
            actors.forEach((id, actor) -> {
                if (scheduler.collectRetired(id) && actors.remove(id, actor)) {
                    commands.operators.detach(id);
                }
            });
        }
    }

    @Override void onStopped() {
        // Quit and save callbacks have returned. Keep the async scheduler and
        // region checkpoints available through plugin disable, then drain
        // their workers before the native registration is released.
        try (regions; async; profiler; nativeConsole) {
            retirePlugins();
        }
    }

    private void retirePlugins() {
        stop.countDown();
        ready = false;
        try {
            teleports.close();
            api.closeEntityTransfers();
            scheduler.quiesce();
        } finally {
            try {
                regions.disablePlugins(manager::disablePlugins);
            } finally {
                actors.forEach((id, actor) -> virtualChannels.detach(actor.player));
                virtualChannels.close();
            }
        }
        actors.forEach((id, actor) -> {
            commands.bossBars.detach(actor.player);
            commands.scoreboards.detach(actor.player);
            commands.presentation.detach(id);
            visibility.detach(id);
            commands.channels.detach(id);
            commands.packs.detach(id);
            commands.operators.detach(id);
        });
        roster.clear();
        actors.clear();
        for (var plugin : manager.getPlugins()) {
            if (plugin.isEnabled() || !org.bukkit.event.HandlerList.getRegisteredListeners(plugin).isEmpty()
                || !scheduler.services.getRegistrations(plugin).isEmpty()) {
                throw new IllegalStateException("Plugin survived shutdown: " + plugin.getName());
            }
        }
    }

    private void shutdown() {
        stop.countDown();
        try {
            if (!finished.await(20, TimeUnit.SECONDS)) {
                System.err.println("Plugin host shutdown timed out");
            }
        } catch (InterruptedException ex) {
            Thread.currentThread().interrupt();
        }
    }

    public static void main(String[] args) throws Throwable {
        if (args.length < 2) throw new IllegalArgumentException("Use parity/plugins/launch.sh --plugin <local.jar>");
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Throwable fatal = null;
        try (var arena = Arena.ofShared()) {
            var host = PluginProbe.launcher(arena, Path.of(args[0]));
            var hook = new Thread(host::shutdown, "Rustolia shutdown");
            Runtime.getRuntime().addShutdownHook(hook);
            try (var plugins = host.plugins; var regions = host.regions; var async = host.async;
                 var profiler = host.profiler) {
                try {
                    plugins.prepare(Arrays.stream(args).skip(1).map(Path::of).toList());
                    host.runSession();
                } catch (Throwable error) {
                    // Bootstrap redirects System.err to asynchronous logging.
                    // Preserve a concise failure even during JVM shutdown.
                    Bootstrap.realStdoutPrintln("RUSTOLIA FAILED " + error);
                    error.printStackTrace(System.err);
                    writeCrashLog(error);
                    fatal = error;
                }
                if (fatal == null) {
                    Bootstrap.realStdoutPrintln("RUSTOLIA STOPPED");
                }
            } finally {
                host.finished.countDown();
                try {
                    Runtime.getRuntime().removeShutdownHook(hook);
                } catch (IllegalStateException shuttingDown) {
                    // The shutdown hook is already waiting for us.
                }
            }
        }
        if (fatal != null) {
            System.exit(1);
        }
        String workspace = System.getProperty("rustolia.probe.admissionWorkspace");
        if (workspace != null && "1".equals(System.getProperty("rustolia.probe.configFlags"))) {
            LiveApiProbe.runConfiguredAdmission(args, Path.of(workspace));
        }
    }

    private static void writeCrashLog(Throwable error) {
        var logs = PluginLibraries.serverRoot().resolve("logs");
        if (!java.nio.file.Files.isDirectory(logs)) return;
        var out = new java.io.StringWriter();
        out.write("[" + java.time.Instant.now() + "] RUSTOLIA FAILED " + error + System.lineSeparator());
        error.printStackTrace(new java.io.PrintWriter(out));
        var report = out.toString();
        try {
            java.nio.file.Files.writeString(logs.resolve("crash-latest.log"), report, StandardCharsets.UTF_8);
        } catch (IOException ignored) {
        }
        try {
            java.nio.file.Files.writeString(
                logs.resolve("latest.log"),
                report,
                StandardCharsets.UTF_8,
                java.nio.file.StandardOpenOption.CREATE,
                java.nio.file.StandardOpenOption.APPEND);
        } catch (IOException ignored) {
        }
    }
}
