import com.destroystokyo.paper.ClientOption;
import com.destroystokyo.paper.event.brigadier.AsyncPlayerSendSuggestionsEvent;
import com.destroystokyo.paper.event.server.AsyncTabCompleteEvent;
import com.google.common.base.Preconditions;
import com.google.common.net.InetAddresses;
import com.mojang.brigadier.context.StringRange;
import com.mojang.brigadier.suggestion.Suggestion;
import com.mojang.brigadier.suggestion.Suggestions;
import io.papermc.paper.chat.ChatRenderer;
import io.papermc.paper.event.player.AsyncChatEvent;
import io.papermc.paper.event.player.ChatEvent;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import java.util.function.Consumer;
import java.util.logging.Level;
import java.util.logging.Logger;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import net.md_5.bungee.api.ChatMessageType;
import net.md_5.bungee.api.chat.BaseComponent;
import net.minecraft.core.registries.BuiltInRegistries;
import org.apache.commons.lang3.StringUtils;
import org.bukkit.Bukkit;
import org.bukkit.Server;
import org.bukkit.command.Command;
import org.bukkit.command.CommandException;
import org.bukkit.command.CommandSender;
import org.bukkit.command.ConsoleCommandSender;
import org.bukkit.command.PluginCommand;
import org.bukkit.command.PluginIdentifiableCommand;
import org.bukkit.command.RemoteConsoleCommandSender;
import org.bukkit.command.SimpleCommandMap;
import org.bukkit.craftbukkit.potion.CraftPotionEffectType;
import org.bukkit.craftbukkit.potion.CraftPotionUtil;
import org.bukkit.damage.DamageSource;
import org.bukkit.damage.DamageType;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.event.Event;
import org.bukkit.event.entity.EntityDamageByEntityEvent;
import org.bukkit.event.entity.EntityDamageEvent.DamageCause;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.EntityPotionEffectEvent;
import org.bukkit.event.player.AsyncPlayerChatEvent;
import org.bukkit.event.player.PlayerChatEvent;
import org.bukkit.event.player.PlayerVelocityEvent;
import org.bukkit.event.server.RemoteServerCommandEvent;
import org.bukkit.event.server.ServerListPingEvent;
import org.bukkit.event.server.TabCompleteEvent;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.PluginManager;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.util.Vector;
import static java.lang.foreign.ValueLayout.*;
import static org.mockito.Mockito.*;

/** Synchronous command and event dispatch. Callback decisions and client packets
 * have independent return paths. */
final class CommandBridge {
    private static final ThreadLocal<CommandBridge> CHAT_DISPATCH = new ThreadLocal<>();
    private static final String DEFAULT_CHAT_FORMAT = "<%1$s> %2$s";

    private static final class ChatSchedulerOwner {
        private static final Plugin PLUGIN = create();

        private static Plugin create() {
            var plugin = mock(Plugin.class, withSettings().stubOnly());
            var meta = new PluginDescriptionFile("RustoliaChat", "1", CommandBridge.class.getName());
            doReturn(true).when(plugin).isEnabled();
            doReturn(meta.getName()).when(plugin).getName();
            doReturn(meta).when(plugin).getDescription();
            doReturn(Logger.getLogger(meta.getName())).when(plugin).getLogger();
            return plugin;
        }
    }

    private final LiveHost host;
    private final SimpleCommandMap map;
    private final Set<Command> builtinCommands;
    final PaperBrigadierCommands brigadier;
    private final PlayerLocations locations;
    private final PlayerInventoryView inventory;
    final PluginMenus menus;
    private final EnderInventory ender;
    private final PlayerTags tags;
    final PlayerPresentation presentation;
    final PlayerDisconnects disconnects;
    final PluginBossBars bossBars;
    final PluginScoreboards scoreboards;
    final PlayerOperators operators;
    final PluginAdmission admission;
    final PlayerChannels channels;
    final PlayerResourcePacks packs;
    private final MethodHandle read, write, playerState, sleepTicks, living;
    final MemorySegment callback;

    CommandBridge(LiveHost host, SimpleCommandMap map, SymbolLookup symbols, Arena arena)
            throws ReflectiveOperationException {
        this.host = host;
        this.map = map;
        builtinCommands = Set.copyOf(map.getKnownCommands().values());
        brigadier = new PaperBrigadierCommands(map);
        locations = new PlayerLocations(symbols, host.worlds);
        inventory = new PlayerInventoryView(symbols, host.api);
        ender = new EnderInventory(symbols, arena);
        tags = new PlayerTags(host, symbols);
        presentation = new PlayerPresentation(host, symbols);
        disconnects = new PlayerDisconnects(host, symbols);
        var viewerChanges = new ViewerChanges(symbols);
        bossBars = new PluginBossBars(viewerChanges);
        scoreboards = new PluginScoreboards(host, viewerChanges);
        operators = new PlayerOperators(host, symbols);
        admission = new PluginAdmission(host);
        channels = new PlayerChannels(host, symbols);
        packs = new PlayerResourcePacks(host, symbols);
        var linker = Linker.nativeLinker();
        living = linker.downcallHandle(symbols.findOrThrow("rustolia_live_player_living"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT));
        read = linker.downcallHandle(symbols.findOrThrow("rustolia_command_read"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT));
        playerState = linker.downcallHandle(symbols.findOrThrow("rustolia_live_player_state"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT));
        sleepTicks = linker.downcallHandle(symbols.findOrThrow("rustolia_live_sleep_ticks"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT));
        write = linker.downcallHandle(symbols.findOrThrow("rustolia_command_write"),
            FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_INT));
        var signature = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT);
        var method = MethodHandles.lookup().findVirtual(CommandBridge.class, "dispatch", signature.toMethodType());
        callback = linker.upcallStub(method.bindTo(this), signature, arena);
        menus = new PluginMenus(host, callback);
    }

    void bind(Server server) {
        doReturn(map).when(server).getCommandMap();
        doAnswer(call -> dispatchCommand(call.getArgument(0), call.getArgument(1), true))
            .when(server).dispatchCommand(nullable(CommandSender.class), nullable(String.class));
        doAnswer(call -> {
            Command command = command(call.getArgument(0));
            return command instanceof PluginCommand plugin ? plugin : null;
        }).when(server).getPluginCommand(anyString());
    }

    private Command command(String label) {
        synchronized (map) {
            return map.getCommand(label.toLowerCase(Locale.ROOT));
        }
    }

    private byte[] rawInput(int length) throws Throwable {
        var bytes = ByteBuffer.allocate((length + 7) & ~7);
        for (int i = 0; i < length; i += 8) bytes.putLong((long) read.invokeExact(i));
        return bytes.array();
    }

    private String input(int length) throws Throwable {
        return new String(rawInput(length), 0, length, StandardCharsets.UTF_8);
    }

    private void line(String text) throws Throwable {
        writeText(text, false);
        if ((int) write.invokeExact(0L, 0) != 0) throw new IllegalStateException("Plugin command output rejected");
    }

    private void writeText(String text, boolean nativeCommand) throws Throwable {
        var bytes = text.getBytes(StandardCharsets.UTF_8);
        for (int i = 0; i < bytes.length; i += 8) {
            int count = Math.min(bytes.length - i, 8);
            long word = 0;
            for (int j = 0; j < count; ++j) word |= (bytes[i + j] & 255L) << (56 - 8 * j);
            if ((int) write.invokeExact(word, nativeCommand ? -count : count) != 0) {
                throw new IllegalStateException("Plugin command output exceeded response limits");
            }
        }
    }

    private boolean dispatchNative(Player player, String body) {
        // Negative lengths are independent of the active callback reply.
        try {
            if ((int) write.invokeExact(0L, -10) != 0) return false;
            writeText(body, true);
            return (int) write.invokeExact((long) player.getEntityId(), -9) == 1;
        } catch (Throwable failure) {
            throw new CommandException("Could not submit native player command", failure);
        }
    }

    private long state(int id) throws Throwable {
        long snapshot = (long) playerState.invokeExact(id);
        if (snapshot == -1L) {
            return Integer.toUnsignedLong(host.api.playerState(id, RustApiBridge.PlayerState.CONTROL_STATE));
        }
        return snapshot;
    }

    private int living(int id, int field) throws Throwable {
        long value = (long) living.invokeExact(id, field);
        if (value == Long.MIN_VALUE) throw new IllegalStateException("No living state for player " + id);
        return (int) value;
    }

    private static int effectId(PotionEffectType type) {
        Preconditions.checkArgument(type != null, "Potion effect type is required");
        return BuiltInRegistries.MOB_EFFECT.getId(CraftPotionEffectType.bukkitToMinecraftHolder(type).value());
    }

    private static PotionEffectType effectType(int id) {
        return CraftPotionEffectType.minecraftHolderToBukkit(BuiltInRegistries.MOB_EFFECT.get(id).orElseThrow());
    }

    private LinkedHashMap<Integer, PotionEffect> potionEffects(int playerId, int type) {
        var effects = new LinkedHashMap<Integer, PotionEffect>();
        for (var layer : host.api.playerEffects(playerId, type)) {
            int packed = layer.packed();
            effects.put(layer.type(), new PotionEffect(effectType(layer.type()), layer.duration(), packed & 255,
                (packed & 256) != 0, (packed & 512) != 0, (packed & 1024) != 0, effects.get(layer.type())));
        }
        return effects;
    }

    private boolean editEffect(Player player, RustApiBridge.EffectEdit edit, int type, PotionEffect proposed) {
        int id = player.getEntityId();
        int duration = proposed == null ? 0 : proposed.getDuration();
        int packed = proposed == null ? 0 : proposed.getAmplifier()
            | (proposed.isAmbient() ? 256 : 0) | (proposed.hasParticles() ? 512 : 0) | (proposed.hasIcon() ? 1024 : 0);
        return host.api.editPlayerEffect(id, edit, type, duration, packed, (effectId, flags) -> {
            var previousEvent = host.enterEvent(true);
            try {
                var action = switch (flags & 3) {
                    case 0 -> EntityPotionEffectEvent.Action.ADDED;
                    case 1 -> EntityPotionEffectEvent.Action.CHANGED;
                    case 2 -> EntityPotionEffectEvent.Action.REMOVED;
                    case 3 -> EntityPotionEffectEvent.Action.CLEARED;
                    default -> throw new AssertionError(flags);
                };
                var old = potionEffects(id, effectId).get(effectId);
                var event = new EntityPotionEffectEvent(player, old, proposed, null,
                    EntityPotionEffectEvent.Cause.PLUGIN, action, (flags & 4) != 0);
                host.manager.callEvent(event);
                return event.isCancelled() ? -1 : event.isOverride() ? 1 : 0;
            } finally {
                host.leaveEvent(previousEvent);
            }
        });
    }

    @SuppressWarnings("deprecation")
    private void attachPotionEffects(Player player, int id) {
        doAnswer(call -> {
            PotionEffect effect = call.getArgument(0);
            Preconditions.checkArgument(effect != null, "Potion effect is required");
            // Canvas clamps the amplifier and discards supplied hidden layers.
            var proposed = CraftPotionUtil.toBukkit(CraftPotionUtil.fromBukkit(effect));
            return editEffect(player, RustApiBridge.EffectEdit.ADD, effectId(proposed.getType()), proposed);
        }).when(player).addPotionEffect(nullable(PotionEffect.class));
        doCallRealMethod().when(player).addPotionEffect(nullable(PotionEffect.class), anyBoolean());
        doAnswer(call -> {
            Collection<PotionEffect> effects = call.getArgument(0);
            Preconditions.checkArgument(effects != null, "Potion effects are required");
            boolean success = true;
            for (var effect : effects) success &= player.addPotionEffect(effect);
            return success;
        }).when(player).addPotionEffects(nullable(Collection.class));
        doAnswer(call -> {
            int type = effectId(call.getArgument(0));
            return potionEffects(id, type).get(type);
        }).when(player).getPotionEffect(nullable(PotionEffectType.class));
        doAnswer(call -> player.getPotionEffect(call.getArgument(0)) != null).when(player).hasPotionEffect(nullable(PotionEffectType.class));
        doAnswer(call -> {
            editEffect(player, RustApiBridge.EffectEdit.REMOVE, effectId(call.getArgument(0)), null);
            return null;
        }).when(player).removePotionEffect(nullable(PotionEffectType.class));
        doAnswer(call -> new ArrayList<>(potionEffects(id, -1).values())).when(player).getActivePotionEffects();
        doAnswer(call -> editEffect(player, RustApiBridge.EffectEdit.CLEAR, -1, null)).when(player).clearActivePotionEffects();
    }

    static DamageSource damageSource(Entity source) {
        var builder = DamageSource.builder(source == null ? DamageType.GENERIC
            : source instanceof Player ? DamageType.PLAYER_ATTACK : DamageType.MOB_ATTACK);
        if (source != null) builder.withCausingEntity(source).withDirectEntity(source);
        return builder.build();
    }

    private static DamageCause damageCause(DamageSource source) {
        return switch (source.getDamageType().getKey().getKey()) {
            case "generic_kill" -> DamageCause.KILL;
            case "player_attack", "mob_attack", "mob_attack_no_aggro", "sting", "mace_smash" -> DamageCause.ENTITY_ATTACK;
            case "arrow", "trident", "mob_projectile", "spit", "thrown", "fireball", "wither_skull", "spear",
                 "wind_charge", "unattributed_fireball" -> DamageCause.PROJECTILE;
            case "in_fire" -> DamageCause.FIRE;
            case "on_fire" -> DamageCause.FIRE_TICK;
            case "in_wall" -> DamageCause.SUFFOCATION;
            case "drown" -> DamageCause.DROWNING;
            case "starve" -> DamageCause.STARVATION;
            case "magic", "indirect_magic" -> DamageCause.MAGIC;
            case "out_of_world" -> DamageCause.VOID;
            case "outside_border" -> DamageCause.WORLD_BORDER;
            case "lightning_bolt" -> DamageCause.LIGHTNING;
            case "cactus", "sweet_berry_bush", "stalagmite" -> DamageCause.CONTACT;
            case "dry_out" -> DamageCause.DRYOUT;
            case "falling_anvil", "falling_stalactite" -> DamageCause.FALLING_BLOCK;
            case "ender_pearl" -> DamageCause.FALL;
            case "bad_respawn_point" -> DamageCause.BLOCK_EXPLOSION;
            case "explosion", "player_explosion", "fireworks" -> source.getDirectEntity() == null
                ? DamageCause.BLOCK_EXPLOSION : DamageCause.ENTITY_EXPLOSION;
            default -> {
                try { yield DamageCause.valueOf(source.getDamageType().getKey().getKey().toUpperCase(java.util.Locale.ROOT)); }
                catch (IllegalArgumentException ignored) { yield DamageCause.CUSTOM; }
            }
        };
    }

    @SuppressWarnings("removal")
    static EntityDamageEvent fireDamage(PluginManager manager, Entity target, double amount, DamageSource source, Entity fallback) {
        Preconditions.checkArgument(source != null, "damageSource cannot be null");
        var direct = source.getDirectEntity();
        if (direct == null) direct = source.getCausingEntity();
        if (direct == null) direct = fallback;
        var cause = damageCause(source);
        var event = direct == null
            ? new EntityDamageEvent(target, cause, source, amount)
            : new EntityDamageByEntityEvent(direct, target, cause, source, amount);
        manager.callEvent(event);
        return event;
    }

    static String damagePayload(DamageSource source, Entity fallback, double damage) {
        var direct = source.getDirectEntity();
        var actor = source.getCausingEntity();
        if (direct == null) direct = fallback;
        if (actor == null) actor = fallback;
        var location = source.getDamageLocation();
        return source.getDamageType().getKey() + " " + (direct == null ? 0 : direct.getEntityId())
            + " " + (actor == null ? 0 : actor.getEntityId()) + " " + damage
            + (location == null ? "" : " " + location.getX() + " " + location.getY() + " " + location.getZ());
    }

    @SuppressWarnings("removal")
    static void attachDamage(LiveHost host, Player player) {
        org.mockito.stubbing.Answer<Void> apply = call -> {
            double amount = call.getArgument(0);
            Preconditions.checkArgument(Double.isFinite(amount), "Damage must be finite");
            int id = player.getEntityId();
            host.api.checkPlayerOwner(id);
            var previousEvent = host.enterEvent(true);
            try {
                boolean typed = call.getMethod().getParameterCount() == 2
                    && call.getMethod().getParameterTypes()[1] == DamageSource.class;
                Entity actor = !typed && call.getArguments().length == 2 ? call.getArgument(1) : null;
                DamageSource source = typed ? call.getArgument(1) : damageSource(actor);
                if (EntityAdapterDefaults.invulnerableTo(player, source)) return null;
                var state = host.api.livingState(RustApiBridge.PLAYER, id);
                if (state.ticks() > state.maximum() / 2.0F && (float) amount <= state.last()
                    && !bypassesCooldown(source)) return null;
                var event = fireDamage(host.manager, player, amount, source, actor);
                double damage = event.getFinalDamage();
                if (!event.isCancelled() && Double.isFinite(damage) && damage > 0.0) {
                    int status = host.api.editEntity(RustApiBridge.PLAYER, id, RustApiBridge.DAMAGE, 0,
                        damagePayload(source, actor, damage));
                    if (status < 0) throw new IllegalStateException("Player damage is unavailable");
                    if (status == 1) player.setLastDamageCause(event);
                }
            } finally {
                host.leaveEvent(previousEvent);
            }
            return null;
        };
        doAnswer(apply).when(player).damage(anyDouble());
        doAnswer(apply).when(player).damage(anyDouble(), nullable(Entity.class));
        doAnswer(apply).when(player).damage(anyDouble(), nullable(DamageSource.class));
    }

    void attach(org.bukkit.craftbukkit.entity.CraftPlayer player) {
        admission.bindPlayer(player);
        PlayerRecipeAndRespawn.attach(host, player);
        int id = player.getEntityId();
        doAnswer(call -> {
            var velocity = host.api.playerVelocity(id);
            return new Vector(velocity[0], velocity[1], velocity[2]);
        }).when(player).getVelocity();
        doAnswer(call -> {
            Vector velocity = call.getArgument(0);
            Preconditions.checkArgument(velocity != null, "velocity");
            velocity.checkFinite();
            host.api.checkPlayerOwner(id);
            var previousEvent = host.enterEvent(true);
            try {
                var event = new PlayerVelocityEvent(player, velocity.clone());
                host.manager.callEvent(event);
                if (!event.isCancelled()) {
                    var applied = event.getVelocity();
                    applied.checkFinite();
                    host.api.setPlayerVelocity(id, applied.getX(), applied.getY(), applied.getZ());
                }
                return null;
            } finally {
                host.leaveEvent(previousEvent);
            }
        }).when(player).setVelocity(nullable(Vector.class));
        doAnswer(call -> {
            host.api.swingPlayer(id, false);
            return null;
        }).when(player).swingMainHand();
        doAnswer(call -> {
            host.api.swingPlayer(id, true);
            return null;
        }).when(player).swingOffHand();
        doAnswer(call -> {
            String command = call.getArgument(0);
            Preconditions.checkArgument(command != null, "command cannot be null");
            return Bukkit.getServer().dispatchCommand(player, command);
        }).when(player).performCommand(nullable(String.class));
        attachPotionEffects(player, id);
        locations.attach(player);
        doAnswer(call ->
            new LivePersistentData(host.api, RustApiBridge.PersistentHolder.PLAYER, 0, id, 0)).when(player).getPersistentDataContainer();
        tags.attach(player, id);
        presentation.attach(player, id);
        disconnects.attach(player, id);
        bossBars.attach(player);
        scoreboards.attach(player);
        var handle = player.getHandle();
        doAnswer(call -> player.getName()).when(handle).getScoreboardName();
        doCallRealMethod().when(player).getScoreboardEntryName();
        inventory.attach(player, host);
        menus.attach(player);
        var personal = menus.enderChest(player, ender.view(player, id));
        doReturn(personal).when(player).getEnderChest();
        doReturn(true).when(player).getCanPickupItems();
        doAnswer(call -> org.bukkit.GameMode.getByValue((int) state(id) & 255)).when(player).getGameMode();
        doAnswer(call -> org.bukkit.GameMode.getByValue(host.api.previousGameMode(id))).when(player).getPreviousGameMode();
        doAnswer(call -> {
            org.bukkit.GameMode mode = call.getArgument(0);
            if (mode == null) throw new IllegalArgumentException("Game mode is required");
            if (!host.ownsEntity(player)) throw new IllegalStateException("Game mode change requires the player owner");
            host.api.changeGameMode(id, mode.getValue(), previous -> {
                var event = new org.bukkit.event.player.PlayerGameModeChangeEvent(player, mode,
                    org.bukkit.event.player.PlayerGameModeChangeEvent.Cause.PLUGIN, null);
                host.manager.callEvent(event);
                return event.isCancelled() ? 0 : 1;
            });
            return null;
        }).when(player).setGameMode(nullable(org.bukkit.GameMode.class));
        doAnswer(call -> (state(id) & (2L << 8)) != 0).when(player).isSneaking();
        doAnswer(call -> (state(id) & (8L << 8)) != 0).when(player).isSprinting();
        doAnswer(call -> (state(id) & (16L << 8)) != 0).when(player).isSwimming();
        doAnswer(call -> (state(id) & (128L << 8)) != 0).when(player).isGliding();
        doAnswer(call -> (host.api.playerState(id, RustApiBridge.PlayerState.SHARED_FLAGS) & 0x20) != 0).when(player).isInvisible();
        doAnswer(call -> (host.api.playerState(id, RustApiBridge.PlayerState.SHARED_FLAGS) & 0x40) != 0).when(player).isGlowing();
        doAnswer(call -> host.api.editPlayerState(id, RustApiBridge.PlayerState.INVISIBLE,
            call.<Boolean>getArgument(0) ? 1 : 0)).when(player).setInvisible(anyBoolean());
        doAnswer(call -> host.api.editPlayerState(id, RustApiBridge.PlayerState.GLOWING,
            call.<Boolean>getArgument(0) ? 1 : 0)).when(player).setGlowing(anyBoolean());
        doAnswer(call -> (living(id, 0) & 4) != 0).when(player).isRiptiding();
        doAnswer(call -> (living(id, 0) & 256) != 0).when(player).isInsideVehicle();
        doAnswer(call -> living(id, 1)).when(player).getArrowsInBody();
        doAnswer(call -> living(id, 2)).when(player).getBeeStingersInBody();
        doAnswer(call -> (living(id, 0) & 1) != 0).when(player).hasActiveItem();
        doAnswer(call -> (living(id, 0) & 2) != 0
            ? org.bukkit.inventory.EquipmentSlot.OFF_HAND : org.bukkit.inventory.EquipmentSlot.HAND).when(player).getActiveItemHand();
        doCallRealMethod().when(player).isHandRaised();
        doCallRealMethod().when(player).getHandRaised();
        doAnswer(call -> {
            int flags = living(id, 0);
            if ((flags & 1) == 0) return org.bukkit.inventory.ItemStack.empty();
            var held = (flags & 2) == 0 ? player.getInventory().getItemInMainHand()
                : player.getInventory().getItemInOffHand();
            return held == null ? org.bukkit.inventory.ItemStack.empty() : held.clone();
        }).when(player).getActiveItem();
        doAnswer(call -> ((state(id) >>> 24) & 255) == 2).when(player).isSleeping();
        doAnswer(call -> Math.toIntExact((long) sleepTicks.invokeExact(id))).when(player).getSleepTicks();
        doAnswer(call -> movement((int) (state(id) >>> 16) & 127)).when(player).getCurrentInput();
        doAnswer(call -> host.api.playerState(id, RustApiBridge.PlayerState.ALLOW_FLIGHT) == 1).when(player).getAllowFlight();
        doAnswer(call -> host.api.playerState(id, RustApiBridge.PlayerState.FLYING) == 1).when(player).isFlying();
        doAnswer(call -> host.api.playerSpeed(id, RustApiBridge.PlayerState.FLY_SPEED)).when(player).getFlySpeed();
        doAnswer(call -> host.api.playerSpeed(id, RustApiBridge.PlayerState.WALK_SPEED)).when(player).getWalkSpeed();
        doAnswer(call -> host.api.editPlayerSpeed(id, RustApiBridge.PlayerState.FLY_SPEED,
            call.getArgument(0))).when(player).setFlySpeed(anyFloat());
        doAnswer(call -> host.api.editPlayerSpeed(id, RustApiBridge.PlayerState.WALK_SPEED,
            call.getArgument(0))).when(player).setWalkSpeed(anyFloat());
        doAnswer(call -> host.api.playerState(id, RustApiBridge.PlayerState.FREEZE_TICKS)).when(player).getFreezeTicks();
        doAnswer(call -> host.api.playerState(id, RustApiBridge.PlayerState.MAX_FREEZE_TICKS)).when(player).getMaxFreezeTicks();
        doAnswer(call -> player.getFreezeTicks() >= player.getMaxFreezeTicks()).when(player).isFrozen();
        doAnswer(call -> host.api.editFreezeTicks(id, call.getArgument(0))).when(player).setFreezeTicks(anyInt());
        doAnswer(call -> host.api.playerState(id, RustApiBridge.PlayerState.FIRE_TICKS)).when(player).getFireTicks();
        doAnswer(call -> host.api.playerState(id, RustApiBridge.PlayerState.REMAINING_AIR)).when(player).getRemainingAir();
        doAnswer(call -> host.api.playerState(id, RustApiBridge.PlayerState.MAXIMUM_AIR)).when(player).getMaximumAir();
        doAnswer(call -> host.api.editPlayerState(id, RustApiBridge.PlayerState.ALLOW_FLIGHT,
            call.<Boolean>getArgument(0) ? 1 : 0)).when(player).setAllowFlight(anyBoolean());
        doAnswer(call -> host.api.editPlayerState(id, RustApiBridge.PlayerState.FLYING,
            call.<Boolean>getArgument(0) ? 1 : 0)).when(player).setFlying(anyBoolean());
        doAnswer(call -> host.api.editPlayerState(id, RustApiBridge.PlayerState.FIRE_TICKS,
            call.getArgument(0))).when(player).setFireTicks(anyInt());
        doAnswer(call -> host.api.editPlayerState(id, RustApiBridge.PlayerState.REMAINING_AIR,
            call.getArgument(0))).when(player).setRemainingAir(anyInt());
        doAnswer(call -> switch ((int) (state(id) >>> 24) & 255) {
            case 0 -> org.bukkit.entity.Pose.STANDING;
            case 1 -> org.bukkit.entity.Pose.FALL_FLYING;
            case 2 -> org.bukkit.entity.Pose.SLEEPING;
            case 3 -> org.bukkit.entity.Pose.SWIMMING;
            case 4 -> org.bukkit.entity.Pose.SPIN_ATTACK;
            case 5 -> org.bukkit.entity.Pose.SNEAKING;
            default -> throw new IllegalStateException("Unsupported player pose");
        }).when(player).getPose();
        doAnswer(call -> {
            var at = player.getLocation();
            var pose = player.getPose();
            double radius = pose == org.bukkit.entity.Pose.SLEEPING ? 0.1F : 0.3F;
            double height = switch (pose) {
                case SLEEPING -> 0.2F;
                case SWIMMING, FALL_FLYING, SPIN_ATTACK -> 0.6F;
                case SNEAKING -> 1.5F;
                default -> 1.8F;
            };
            return new org.bukkit.util.BoundingBox(at.getX() - radius, at.getY(), at.getZ() - radius,
                at.getX() + radius, at.getY() + height, at.getZ() + radius);
        }).when(player).getBoundingBox();
        org.mockito.stubbing.Answer<Void> messages = call -> {
            if (!player.isOnline()
                || player.getClientOption(ClientOption.CHAT_VISIBILITY) == ClientOption.ChatVisibility.HIDDEN) return null;
            var arguments = call.getRawArguments();
            var content = arguments[arguments.length - 1];
            if (content instanceof String[] texts) {
                for (String text : texts) player.sendRawMessage(text);
            } else {
                player.sendRawMessage((String) content);
            }
            return null;
        };
        doAnswer(messages).when(player).sendMessage(nullable(String.class));
        doAnswer(messages).when(player).sendMessage(any(String[].class));
        doAnswer(messages).when(player).sendMessage(nullable(java.util.UUID.class), nullable(String.class));
        doAnswer(messages).when(player).sendMessage(nullable(java.util.UUID.class), any(String[].class));
        doCallRealMethod().when(player).sendMessage(any(ChatMessageType.class), any(BaseComponent[].class));
    }

    boolean dispatchCommand(CommandSender rawSender, String commandLine, boolean nativeFallback) {
        Preconditions.checkArgument(rawSender != null, "sender cannot be null");
        Preconditions.checkArgument(commandLine != null, "commandLine cannot be null");
        if (rawSender instanceof Entity entity) {
            if (!host.ownsEntity(entity) && (entity instanceof Player || !entity.isValid()
                    || !Bukkit.isOwnedByCurrentRegion(entity.getLocation()))) {
                throw new IllegalStateException("Dispatching command async");
            }
        } else if (rawSender instanceof ConsoleCommandSender || rawSender instanceof RemoteConsoleCommandSender
                || rawSender instanceof io.papermc.paper.commands.FeedbackForwardingSender) {
            if (!Bukkit.isGlobalTickThread()) throw new IllegalStateException("Dispatching command async");
        } else {
            throw new UnsupportedOperationException("Dispatching command for " + rawSender);
        }

        var previousEvent = host.enterEvent(true);
        try {
            if (rawSender instanceof RemoteConsoleCommandSender) {
                var event = new RemoteServerCommandEvent(rawSender, commandLine);
                if (!event.callEvent()) return true;
                commandLine = event.getCommand();
            }
            String body = StringUtils.normalizeSpace(commandLine);
            if (body.startsWith("/")) body = body.substring(1).stripLeading();
            if (body.isEmpty()) return false;
            var target = command(body.split(" ", 2)[0]);
            if (target == null) {
                if (!nativeFallback) return false;
                body = StringUtils.removeStart(body, "minecraft:");
                if (body.isEmpty() || body.length() > 32500 || body.indexOf('\0') >= 0) return false;
                if (rawSender instanceof Player player) return dispatchNative(player, body);
                return host instanceof PluginLauncher launcher && launcher.dispatchNative(rawSender, body);
            }
            if (target instanceof PluginIdentifiableCommand owned
                    && (owned.getPlugin() == null || !owned.getPlugin().isEnabled())) return false;
            try {
                if (!(target instanceof PluginCommand) && !brigadier.owns(target) && isPluginCommand(target)
                        && !target.testPermission(rawSender)) return true;
                return map.dispatch(rawSender, body);
            } catch (CommandException error) {
                logCommandFailure(target, error);
                rawSender.sendMessage("An internal error occurred while attempting to perform this command");
                return true;
            }
        } finally {
            host.leaveEvent(previousEvent);
        }
    }

    private Command registeredCommand(String body) {
        if (body.isEmpty()) return null;
        var command = command(body.split(" ", 2)[0]);
        return isPluginCommand(command) ? command : null;
    }

    private boolean isPluginCommand(Command command) {
        if (command instanceof PluginIdentifiableCommand owned) {
            return owned.getPlugin() != null && owned.getPlugin().isEnabled();
        }
        return command != null && !builtinCommands.contains(command);
    }

    private void logCommandFailure(Command command, CommandException error) {
        var logger = command instanceof PluginIdentifiableCommand owned && owned.getPlugin() != null
            ? owned.getPlugin().getLogger() : Bukkit.getLogger();
        logger.log(Level.WARNING, "Plugin command failed", error);
    }

    private boolean execute(CommandSender sender, String body, Command command) {
        try {
            if (brigadier.owns(command)) return brigadier.executeInput(sender, canonicalLabel(body, command));
            // Legacy PluginCommand checks permissions during execute.
            if (!(command instanceof PluginCommand) && !command.testPermission(sender)) return true;
            return map.dispatch(sender, StringUtils.normalizeSpace(body));
        } catch (CommandException error) {
            logCommandFailure(command, error);
            sender.sendMessage("An internal error occurred while attempting to perform this command");
            return true;
        }
    }

    private static String canonicalLabel(String body, Command command) {
        int space = body.indexOf(' ');
        return space < 0 ? command.getLabel() : command.getLabel() + body.substring(space);
    }

    private List<String> tabComplete(CommandSender sender, String buffer, boolean explicit) {
        String body = buffer.startsWith("/") ? buffer.substring(1) : buffer;
        List<String> completions = null;
        boolean handled = false;
        if (AsyncTabCompleteEvent.getHandlerList().getRegisteredListeners().length != 0) {
            var async = new AsyncTabCompleteEvent(sender, buffer, true, null);
            var previous = host.enterEvent(false);
            try {
                host.manager.callEvent(async);
            } finally {
                host.leaveEvent(previous);
            }
            if (async.isCancelled()) return List.of();
            handled = async.isHandled();
            if (handled) completions = async.getCompletions();
        }
        if (!handled) {
            var command = registeredCommand(body);
            if (body.indexOf(' ') < 0) {
                completions = map.tabComplete(sender, body);
            } else if (command != null && command.testPermissionSilent(sender)) {
                completions = brigadier.owns(command)
                    ? brigadier.completeInput(sender, canonicalLabel(body, command))
                    : map.tabComplete(sender, body);
            }
        }
        if (PaperExtraEvents.listening(TabCompleteEvent.getHandlerList())) {
            var sync = new TabCompleteEvent(sender, buffer, completions == null
                ? new ArrayList<>() : new ArrayList<>(completions));
            host.manager.callEvent(sync);
            if (sync.isCancelled()) return List.of();
            if (completions != null || !sync.getCompletions().isEmpty()) completions = sync.getCompletions();
        }
        if (sender instanceof Player player) {
            completions = playerSuggestions(player, buffer, completions);
        }
        return completions == null && explicit ? List.of() : completions;
    }

    private List<String> playerSuggestions(Player player, String buffer, List<String> completions) {
        if (!PaperExtraEvents.listening(AsyncPlayerSendSuggestionsEvent.getHandlerList())) return completions;
        int start = Math.max(buffer.startsWith("/") ? 1 : 0, buffer.lastIndexOf(' ') + 1);
        var range = StringRange.between(start, buffer.length());
        var suggestions = new Suggestions(range, completions == null ? List.of()
            : completions.stream().map(text -> new Suggestion(range, text)).toList());
        // The native callback sends the proposals after the normal tab event.
        // Its synchronous variant keeps the same region ownership.
        var event = PaperExtraEvents.playerSuggestions(host.manager, player, suggestions, buffer);
        if (event == null) return completions;
        if (event.isCancelled()) return List.of();
        if (event.getSuggestions() == suggestions) return completions;
        return event.getSuggestions().getList().stream().map(Suggestion::getText).toList();
    }

    @SuppressWarnings("deprecation")
    List<ChatEvents.Delivery> chat(Player player, String text) {
        if (!PaperExtraEvents.listening(PlayerChatEvent.getHandlerList())
                && !PaperExtraEvents.listening(ChatEvent.getHandlerList())) {
            return ChatEvents.dispatch(host, player, text);
        }
        var outer = CHAT_DISPATCH.get();
        CHAT_DISPATCH.set(this);
        try {
            return ChatEvents.dispatch(host, player, text);
        } finally {
            if (outer == null) CHAT_DISPATCH.remove();
            else CHAT_DISPATCH.set(outer);
        }
    }

    @SuppressWarnings("deprecation")
    static void callChatEvent(Event event, Consumer<Event> dispatch) {
        var bridge = CHAT_DISPATCH.get();
        if (bridge == null) {
            dispatch.accept(event);
            return;
        }
        // Observe only the host's event. A plugin can publish a different
        // AsyncChatEvent of its own from inside the listener.
        CHAT_DISPATCH.remove();
        try {
            if (event instanceof AsyncPlayerChatEvent legacy) {
                dispatch.accept(legacy);
                bridge.legacyChat(legacy);
            } else if (event instanceof AsyncChatEvent modern) {
                if (!PaperExtraEvents.listening(AsyncPlayerChatEvent.getHandlerList())) {
                    bridge.legacyChat(modern);
                }
                dispatch.accept(modern);
                bridge.modernChat(modern);
            }
        } finally {
            CHAT_DISPATCH.set(bridge);
        }
    }

    @SuppressWarnings("deprecation")
    private void legacyChat(AsyncPlayerChatEvent async) {
        if (!PaperExtraEvents.listening(PlayerChatEvent.getHandlerList())) return;
        onChatOwner(() -> {
            var event = PaperExtraEvents.playerChat(host.manager, async.getPlayer(), async.getMessage(),
                async.getFormat(), async.getRecipients(), async.isCancelled());
            if (event == null) return;
            async.setMessage(event.getMessage());
            async.setFormat(event.getFormat());
            async.setCancelled(event.isCancelled());
        });
    }

    @SuppressWarnings("deprecation")
    private void legacyChat(AsyncChatEvent async) {
        if (!PaperExtraEvents.listening(PlayerChatEvent.getHandlerList())) return;
        onChatOwner(() -> {
            var serializer = ChatEvents.LEGACY;
            var initial = serializer.serialize(async.message());
            var recipients = new LinkedHashSet<>(host.onlinePlayers());
            var event = PaperExtraEvents.playerChat(host.manager, async.getPlayer(), initial, DEFAULT_CHAT_FORMAT,
                recipients, async.isCancelled());
            if (event == null) return;
            async.viewers().retainAll(event.getRecipients());
            async.viewers().addAll(event.getRecipients());
            async.setCancelled(event.isCancelled());
            if (!initial.equals(event.getMessage())) async.message(serializer.deserialize(event.getMessage()));
            String format = event.getFormat();
            if (!format.equals(DEFAULT_CHAT_FORMAT)) {
                async.renderer(ChatRenderer.viewerUnaware((player, name, message) ->
                    serializer.deserialize(String.format(format, player.getDisplayName(), serializer.serialize(message)))));
            }
        });
    }

    private void modernChat(AsyncChatEvent async) {
        if (!PaperExtraEvents.listening(ChatEvent.getHandlerList())) return;
        onChatOwner(() -> {
            var event = PaperExtraEvents.chat(host.manager, async.getPlayer(), async.viewers(), async.renderer(),
                async.message(), async.originalMessage(), async.signedMessage(), async.isCancelled());
            if (event == null) return;
            async.message(event.message());
            async.renderer(event.renderer());
            async.setCancelled(event.isCancelled());
        });
    }

    private void onChatOwner(Runnable dispatch) {
        var done = new CompletableFuture<Void>();
        var task = host.scheduler.run(ChatSchedulerOwner.PLUGIN, ignored -> {
            try {
                dispatch.run();
                done.complete(null);
            } catch (Throwable error) {
                done.completeExceptionally(error);
            }
        });
        try {
            done.get(5, TimeUnit.SECONDS);
        } catch (InterruptedException error) {
            task.cancel();
            Thread.currentThread().interrupt();
            throw new IllegalStateException("Interrupted waiting for chat listeners", error);
        } catch (ExecutionException | TimeoutException error) {
            task.cancel();
            throw new IllegalStateException("Synchronous chat listeners failed", error);
        }
    }

    private int serverEvent(int id, int length) throws Throwable {
        byte[] data = rawInput(length);
        if (data[0] == 0) {
            var sender = id == -1 ? Bukkit.getConsoleSender() : onlinePlayer(id);
            if (sender == null) return 0;
            String buffer = new String(data, 1, length - 1, StandardCharsets.UTF_8);
            for (String completion : tabComplete(sender, buffer, true)) line(completion);
            return 1;
        }
        if (data[0] != 1 || id != -1) return 0;
        if (ServerListPingEvent.getHandlerList().getRegisteredListeners().length != 0) {
            String address = new String(data, 1, length - 1, StandardCharsets.UTF_8);
            var remote = InetAddresses.isInetAddress(address) ? InetAddresses.forString(address) : InetAddress.getLoopbackAddress();
            var players = new ArrayList<>(host.onlinePlayers());
            var event = new ServerListPingEvent("", new InetSocketAddress(remote, 0), Bukkit.getServer().motd(),
                players.size(), Bukkit.getMaxPlayers()) {
                @Override public int getNumPlayers() { return players.size(); }
                @SuppressWarnings("removal")
                @Override public java.util.Iterator<Player> iterator() { return players.iterator(); }
            };
            var previous = host.enterEvent(false);
            try {
                host.manager.callEvent(event);
            } finally {
                host.leaveEvent(previous);
            }
        }
        line("allow");
        return 1;
    }

    private Player onlinePlayer(int id) {
        return id < 0 ? null : host.onlinePlayers().stream()
            .filter(player -> player.getEntityId() == id).findFirst().orElse(null);
    }

    private static org.bukkit.Input movement(int bits) {
        return new org.bukkit.craftbukkit.CraftInput(new net.minecraft.world.entity.player.Input(
            (bits & 1) != 0, (bits & 2) != 0, (bits & 4) != 0, (bits & 8) != 0,
            (bits & 16) != 0, (bits & 32) != 0, (bits & 64) != 0));
    }

    private void control(Player player, int action, String input) throws Throwable {
        if (action == 5) {
            var event = new org.bukkit.event.player.PlayerCommandPreprocessEvent(player, input,
                new java.util.LinkedHashSet<>(host.onlinePlayers()));
            host.manager.callEvent(event);
            line(event.isCancelled() || !event.getMessage().startsWith("/") ? "cancel" : event.getMessage());
            return;
        }
        if (action == 8) {
            host.manager.callEvent(new org.bukkit.event.player.PlayerInputEvent(player,
                movement(Integer.parseInt(input))));
            line("allow");
            return;
        }
        if (action >= 9 && action <= 11) {
            var enabled = Boolean.parseBoolean(input);
            var event = switch (action) {
                case 9 -> new org.bukkit.event.player.PlayerToggleSneakEvent(player, enabled);
                case 10 -> new org.bukkit.event.player.PlayerToggleSprintEvent(player, enabled);
                default -> new org.bukkit.event.player.PlayerToggleFlightEvent(player, enabled);
            };
            host.manager.callEvent(event);
            line(event.isCancelled() ? "cancel" : "allow");
            return;
        }
        var fields = input.split(" ");
        int from = Integer.parseInt(fields[0]), to = Integer.parseInt(fields[1]);
        if (action == 6) {
            var event = new org.bukkit.event.player.PlayerItemHeldEvent(player, from, to);
            host.manager.callEvent(event);
            line(event.isCancelled() ? "cancel" : "allow");
            return;
        }
        var cause = org.bukkit.event.player.PlayerGameModeChangeEvent.Cause.valueOf(fields[2]);
        var event = new org.bukkit.event.player.PlayerGameModeChangeEvent(player,
            org.bukkit.GameMode.getByValue(to), cause, null);
        host.manager.callEvent(event);
        if (event.isCancelled() && event.cancelMessage() != null) {
            line("cancel " + PlainTextComponentSerializer.plainText().serialize(event.cancelMessage()));
            return;
        }
        line(event.isCancelled() ? "cancel" : "allow");
    }

    private int writeBinaryReply(byte[] reply) throws Throwable {
        if (reply == null) return 0;
        var bytes = ByteBuffer.wrap(reply);
        while (bytes.remaining() >= Long.BYTES) {
            if ((int) write.invokeExact(bytes.getLong(), Long.BYTES) != 0) return 0;
        }
        int count = bytes.remaining();
        long tail = 0;
        for (int n = 0; n < count; n++) tail |= Byte.toUnsignedLong(bytes.get()) << (56 - 8 * n);
        return count == 0 || (int) write.invokeExact(tail, count) == 0 ? 1 : 0;
    }

    private static boolean bypassesCooldown(DamageSource source) {
        return org.bukkit.craftbukkit.damage.CraftDamageType.bukkitToMinecraftHolder(source.getDamageType())
            .is(net.minecraft.tags.DamageTypeTags.BYPASSES_COOLDOWN);
    }

    @SuppressWarnings("removal")
    private String nativeDamage(org.bukkit.craftbukkit.entity.CraftPlayer player, byte[] payload, int length) {
        int id = player.getEntityId();
        var state = host.api.livingState(RustApiBridge.PLAYER, id);
        // Explicit API damage has already passed the synchronous Bukkit event.
        if (state.flag(5)) return "allow";
        var previous = state.flag(0) ? player.getLastDamageCause() : null;
        String reply = LifeEvents.dispatch(host, player, 16, payload, length);
        if (!reply.startsWith("damage ")) return reply;
        var event = player.getLastDamageCause();
        if (state.flag(0) && event != null && EntityAdapterDefaults.invulnerableTo(player, event.getDamageSource())) {
            player.setLastDamageCause(previous);
            return "cancel";
        }
        // Rust commits the event-adjusted last damage and original window
        // together, after validating the reply and accepting the hit.
        return reply;
    }

    private int dispatch(int id, int action, int length) {
        if (!host.scheduler.enter()) return 0;
        // Chat shares only the bounded byte exchange. Never promote its
        // connection worker to a command sender or a primary tick thread.
        var previousEvent = host.enterEvent(action != 4);
        try {
            if (action == MobDeathEvents.ACTION) {
                if (id != -1 || length < MobDeathEvents.HEADER || length > PluginMenus.LIMIT) return 0;
                var data = rawInput(length);
                try {
                    return writeBinaryReply(MobDeathEvents.dispatch(host, data, length));
                } catch (RuntimeException error) {
                    Bukkit.getLogger().log(Level.WARNING, "Could not dispatch mob death event", error);
                    return 0;
                }
            }
            if (action == 253) {
                if (id != -1 || length < 11 || length > PluginMenus.LIMIT) return 0;
                var data = rawInput(length);
                boolean worldEvent = Byte.toUnsignedInt(data[0]) <= 4 && Byte.toUnsignedInt(data[1]) < 3;
                if (!worldEvent || data[0] == 4 && length < 23) return 0;
                var level = host.worlds.level(data[1]);
                if (level != null) line(WorldLifecycleEvents.dispatch(host.manager, level.world, data, length));
                else line("allow");
                return 1;
            }
            if (action == 254) {
                if (id < 0 || length != 10) return 0;
                var data = rawInput(length);
                var player = onlinePlayer(id);
                var level = host.worlds.level(Byte.toUnsignedInt(data[1]));
                line(player == null || level == null ? "allow"
                    : WorldLifecycleEvents.dispatchPlayer(host.manager, level.world, player, data));
                return 1;
            }
            if (action == 255) {
                if (id < -1 || length < InventoryExtraEvents.HEADER || length > PluginMenus.LIMIT) return 0;
                long header = (long) read.invokeExact(0);
                int sub = (int) (header >>> 56);
                if (sub == 0) {
                    if (!InventoryExtraEvents.listening(sub)) return writeBinaryReply(new byte[]{1});
                    var player = onlinePlayer(id);
                    return writeBinaryReply(player == null ? new byte[]{0} : menus.openNative(player));
                }
                if (sub >= 11 && sub <= 16 || sub == 19) {
                    if (!InventoryExtraEvents.listening(sub)) return writeBinaryReply(new byte[]{1});
                    var level = host.worlds.level((int) (header >>> 48) & 255);
                    var player = sub == 14 ? onlinePlayer(id) : null;
                    if (level == null || sub == 14 && player == null) return 0;
                    return writeBinaryReply(InventoryExtraEvents.machine(host.manager, level.world, player, rawInput(length)));
                }
                if (!InventoryExtraEvents.listening(sub)) {
                    line("allow");
                    return 1;
                }
                var player = onlinePlayer(id);
                var level = host.worlds.level((int) (header >>> 48) & 255);
                if (level == null || InventoryExtraEvents.needsPlayer(sub) && player == null) {
                    line("allow");
                } else if (sub == 1) {
                    var payload = rawInput(length);
                    line(menus.closeNative(player, () ->
                        InventoryExtraEvents.dispatch(host.manager, level.world, player, payload, length)));
                } else {
                    line(InventoryExtraEvents.dispatch(host.manager, level.world, player, rawInput(length), length));
                }
                return 1;
            }
            if (action == 256) {
                if (id < -1 || length < 1 || length > 8193) return 0;
                return serverEvent(id, length);
            }
            if (action == PlayerEntityExtraEvents.ACTION) {
                if (id < -1 || length < PlayerEntityExtraEvents.HEADER || length > PluginMenus.LIMIT) return 0;
                long header = (long) read.invokeExact(0);
                int sub = (int) (header >>> 56);
                if (!PlayerEntityExtraEvents.listening(sub)) {
                    line("allow");
                    return 1;
                }
                var level = host.worlds.level((int) (header >>> 48) & 255);
                String reply = "allow";
                if (level != null) {
                    // Chat decoration is asynchronous in Paper, even though the
                    // callback waits for its reply before returning to Rust.
                    var scope = sub == 13 ? host.enterEvent(false) : null;
                    try {
                        reply = PlayerEntityExtraEvents.dispatch(host.manager, level.world, level::liveEntity,
                            id, rawInput(length), length);
                    } finally {
                        if (sub == 13) host.leaveEvent(scope);
                    }
                }
                line(reply);
                return 1;
            }
            if (PluginMenus.isCallback(action)) {
                if (length < Integer.BYTES || length > PluginMenus.LIMIT) return 0;
                var player = host.onlinePlayers().stream().filter(p -> p.getEntityId() == id).findFirst().orElse(null);
                if (player == null || !host.ownsEntity(player)) return 0;
                return writeBinaryReply(menus.dispatch(player, action, rawInput(length), length));
            }
            if (action >= 234 && action <= 238) {
                if (length < 0 || length > 256 * 1024) return 0;
                line(channels.configure(id, action, rawInput(length), length) ? "allow" : "cancel");
                return 1;
            }
            if (action == 117) {
                if (id != -1 || length <= 16 || length > 1024) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 231) {
                if (id != -1 || length < 102 || length > 256 + ExplosionEvents.MAX_ENTITY_BLOCKS * 12) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action >= 112 && action <= 115) {
                if (id != -1 || length < 101 || length > (action == 113 ? HopperEvents.MAX_BYTES : 265)) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 72 || action == 73) {
                if (id != -1 || length != ConversionEvents.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 150 && id == -1) {
                if (length < 102 || length > 256 * 1024) return 0;
                line(StandEvents.dispatch(host, null, rawInput(length), length));
                return 1;
            }
            if (action == 90 && id == -1) {
                int header = 10 + 2 * MobSnapshot.LENGTH;
                if (length < header || length > header + 8 || (length - header) % 4 != 0) return 0;
                line(AnimalEvents.ride(host, null, rawInput(length), length));
                return 1;
            }
            if (action == 188 || action == 189 || action == 190) {
                if (id != -1 || length <= 0 || length > HopperEvents.MAX_BYTES || action == 188 && length != 16)
                    return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 186) {
                if (id != -1 || length <= 32 || length > HopperEvents.MAX_BYTES) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 203) {
                if (id != -1 || length != 5 + MobSnapshot.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 196) {
                if (id != -1 || length != 30 + MobSnapshot.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 194 && id == -1) {
                if (length <= 96 || length > HopperEvents.MAX_BYTES) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 193) {
                if (id != -1 || length < 8 + MobSnapshot.LENGTH || length > 15 + 3 * (MobSnapshot.LENGTH + 13))
                    return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 191) {
                if (id != -1 || length != 14) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 251) {
                if (id != -1 || length != EnvironmentEvents.DESTROY_LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 185 || action == 197) {
                if (id != -1 || length < 16 || length > HopperEvents.MAX_BYTES) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 183 && id == -1) {
                if (length <= 17 || length > 256 * 1024) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 182 && id == -1) {
                if (length != 33) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 180) {
                if (id != -1 || length != 6 + MobSnapshot.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 174) {
                if (id != -1 || length <= 85 || length > 256 * 1024) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 173) {
                if (id != -1 || length != 96 && length != 176) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 119) {
                if (id != -1 || length != 12 + MobSnapshot.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 146) {
                if (id < -1 || length < 6 + 2 * (Integer.BYTES + MobSnapshot.LENGTH)
                    || length > HopperEvents.MAX_BYTES) return 0;
                if (id == -1) {
                    line(host.environment(action, rawInput(length), length));
                    return 1;
                }
            }
            if (action == 143) {
                if (id < -1 || length != 87 && length != 103) return 0;
                if (id == -1) {
                    line(host.environment(action, rawInput(length), length));
                    return 1;
                }
            }
            if (action == 142 || action == 147) {
                if (id < -1 || (action == 147 ? length != 34
                    : !AnimalEvents.leashLength(length))) return 0;
                if (id == -1) {
                    line(host.environment(action, rawInput(length), length));
                    return 1;
                }
            }
            if (action == 151) {
                if (id < -1 || length < 86 || length > 339) return 0;
                if (id == -1) {
                    line(host.environment(action, rawInput(length), length));
                    return 1;
                }
            }
            if (action == 164) {
                if (id != -1 || !LaunchEvents.validLength(length)) return 0;
                line(LaunchEvents.dispatch(host, null, rawInput(length), length, action));
                return 1;
            }
            if (action == 168) {
                if (id != -1 || length != 84 + MobSnapshot.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 166) {
                if (id != -1 || length != 5 + MobSnapshot.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 161) {
                if (id != -1 || length != 16 + MobSnapshot.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 162) {
                if (id < -1 || length < 15 || length > 256 * 1024) return 0;
                if (id == -1) {
                    line(host.environment(action, rawInput(length), length));
                    return 1;
                }
            }
            if (action == 169) {
                if (id < -1 || length < 58 || length > 256 * 1024) return 0;
                if (id == -1) {
                    line(host.environment(action, rawInput(length), length));
                    return 1;
                }
            }
            if (action == 159) {
                if (id < -1 || (id == -1 ? length != 13 && length != 17 + MobSnapshot.LENGTH : length != 29)) return 0;
                if (id == -1) {
                    line(host.environment(action, rawInput(length), length));
                    return 1;
                }
            }
            if (action == 172) {
                if (id != -1 || length != 16) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 171) {
                if (id < -1 || length < 21 || length > 256 * 1024) return 0;
                if (id == -1) {
                    line(host.environment(action, rawInput(length), length));
                    return 1;
                }
            }
            if (action == 145) {
                if (id < -1 || length < 14 || length > 256 * 1024 || id != -1 && length != 14) return 0;
                if (id == -1) {
                    line(host.environment(action, rawInput(length), length));
                    return 1;
                }
            }
            if (action == 154) {
                if (id < -1 || !VillagerEvents.validTradeLength(length)) return 0;
                if (id == -1) {
                    line(host.environment(action, rawInput(length), length));
                    return 1;
                }
            }
            if (action == 140 && id == -1) {
                if (length < 93 || length > 109) return 0;
                line(AnimalEvents.horse(host, null, rawInput(length), length));
                return 1;
            }
            if (action == 221) {
                if (id != -1 || length < 60 || length > HopperEvents.MAX_BYTES) return 0;
                line(CampfireEvents.dispatch(host, rawInput(length), length));
                return 1;
            }
            if (action == 218) {
                if (id != -1 || length < 6 + MobSnapshot.LENGTH || length > HopperEvents.MAX_BYTES) return 0;
                line(MobSnapshot.resurrect(host, rawInput(length), length));
                return 1;
            }
            if (action == 211) {
                if (id != -1 || length < 82 || length > HopperEvents.MAX_BYTES) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 209) {
                if (id != -1 || length <= 6 + MobSnapshot.LENGTH || length > HopperEvents.MAX_BYTES) return 0;
                line(VillagerEvents.barter(host, rawInput(length), length));
                return 1;
            }
            if (action == 157) {
                if (id != -1 || length < 164 || length > 256 * 1024) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 153) {
                if (id != -1 || length < 92 || length > 854) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 250) {
                if (id != -1 || length < 18 + MobSnapshot.LENGTH || length > HopperEvents.MAX_BYTES) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 239) {
                if (id != -1 || length < 12 + MobSnapshot.LENGTH || length > 8 + MobSnapshot.LENGTH + 4 * 65535
                    || length % 4 != 0) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 230) {
                if (id != -1 || length < 30 || length > HopperEvents.MAX_BYTES) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 152) {
                if (id != -1 || length < 14 || length > 302 || (length - 14) % 12 != 0) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 148) {
                if (id != -1 || length != 17 + MobSnapshot.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 156) {
                if (id != -1 || length < 95 || length > 89 + 6 * 257 || (length - 89) % 6 != 0) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 160) {
                if (id != -1 || (length != 12 && length != 13)) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 155) {
                if (id != -1 || length != 112 + MobSnapshot.LENGTH && length != 40 + MobSnapshot.LENGTH
                    && length != 28 + MobSnapshot.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 141) {
                if (id != -1 || length != 13 + MobSnapshot.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 109 || action == 111) {
                if (id != -1 || length != 5 + MobSnapshot.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 108) {
                if (id != -1 || length != 2 * (6 + MobSnapshot.LENGTH)) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 104) {
                if (id != -1 || length != Integer.BYTES + MobSnapshot.LENGTH + 3 * Double.BYTES) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 68 || action == 71) {
                if (id != -1 || length != SlimeEvents.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 86 && (id < 0 || length != 49)) return 0;
            if (action == 88 && (id < 0 || length != 59)) return 0;
            if (action >= 130 && action <= 132) {
                if (id != -1 || !ArrowEvents.validLength(action, length)) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if ((action >= 124 && action <= 128) || action == 134) {
                if (id != -1 || !LightningEvents.validLength(action, length)) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action >= 120 && action <= 123) {
                if (id != -1 || !CreeperEvents.validLength(action, length)) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 87 || action == 99) {
                int blocks = length - (action == 87 ? CrystalEvents.LENGTH + 1 + Float.BYTES : Integer.BYTES + MobSnapshot.LENGTH);
                if (id != -1 || blocks < 0 || blocks > 2048 * 12 || blocks % 12 != 0) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 215) {
                if (id != -1 || length < 14 + MobSnapshot.LENGTH || length > 112 + 2 * MobSnapshot.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 95 || action == 214) {
                if (id != -1 || length != CrystalEvents.LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 89) {
                if (id != -1 || length != EnvironmentEvents.CHANGE_LENGTH) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 84) {
                if (id != -1 || !ExplosionEvents.validLength(length)) return 0;
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            if (action == 216) {
                if (id != -1 || length != 26 && length != 34 || !host.scheduler.isGlobal()) return 0;
                line(LiveWorldBorder.dispatch(host, rawInput(length), length));
                return 1;
            }
            if (action == 213) {
                if (id != -1 || length != 4 || !host.scheduler.isGlobal()) return 0;
                line(WorldMetadata.changeWeather(host, rawInput(length)));
                return 1;
            }
            if (action == 42) {
                if (id != -1 || length != 2 * Long.BYTES || !host.scheduler.isGlobal()) return 0;
                var data = ByteBuffer.wrap(rawInput(length));
                line(host.blocks.nightSkip(host.manager, data.getLong(), data.getLong()));
                return 1;
            }
            if (action == 33 && (id < -1 || length != EnvironmentEvents.LENGTH
                && (id != -1 || length != EnvironmentEvents.LENGTH + 4 + MobSnapshot.LENGTH))) return 0;
            if (action == 34 && !GrowthEvents.validLength(length)) return 0;
            if (action == 78 && (id < -1 || !PortalCreation.validLength(length))) return 0;
            if (action == 35 && (id < -1 || length != FireEvents.LENGTH)) return 0;
            if (action == 36 && (id < 0 || length <= 0 || length > 8192)) return 0;
            if (action == 37 && (id < 0 || length != BedEvents.LENGTH)) return 0;
            if (action == 38 && (id < 0 || length != PlayerLocations.SET_SPAWN_LENGTH)) return 0;
            if ((action == 39 || action == 43 || action == 139) && (id != -1 || length <= 0 || length > HopperEvents.MAX_BYTES)) return 0;
            if (action == 40 && (id < 0 || length != 2 * Integer.BYTES)) return 0;
            if (action == 41 && (id < 0 || length != 0)) return 0;
            if ((action == 44 || action == 45) && (id < 0 || !SignEvents.validLength(length))) return 0;
            if (action >= 46 && action <= 48 && (id < 0 || !LecternEvents.validLength(length))) return 0;
            if (action == 149 && (id < 0 || length < 17 || length > HopperEvents.MAX_BYTES)) return 0;
            if (action == 49 && (id < 0 || !InteractEvents.validLength(length))) return 0;
            if (action == 50 && (id < 0 || !AnimalEvents.validLength(length))) return 0;
            if (action == 54 && (id < 0 || length != 8)) return 0;
            if (action == 58 && (id < 0 || length < 8 || length > 8 + 32767)) return 0;
            if (action == 55 && (id < 0 || !LaunchEvents.validLength(length))) return 0;
            if (action == 61 && (id < -1 || !CloudEvents.validLength(length))) return 0;
            if (LaunchEvents.impact(action) && (id < -1 || !LaunchEvents.validLength(length))) return 0;
            if (action == 64 && (id < -1 || (id < 0
                ? length != EnvironmentEvents.MOB_CHANGE_LENGTH && length != FallingEvents.LENGTH
                : length != EnvironmentEvents.CHANGE_LENGTH))) return 0;
            if ((action == 79 || action == 80) && (id < 0 || length != 3)) return 0;
            if (action == 81 && (id < 0 || length != PortalEvents.LENGTH + 1)) return 0;
            if (action == 82 && (id < 0 || length != 1)) return 0;
            if (action == 107 && (id < -1 || length <= 101 || length > 256 * 1024)) return 0;
            if (action == 110 && (id < 0 || length != 5 + MobSnapshot.LENGTH)) return 0;
            if (action == 105 && (id < 0 || length <= 41 || length > 256 * 1024)) return 0;
            if (action == 93 && (id < 0 || length <= 20 || length > 256 * 1024)) return 0;
            if ((action == 91 || action == 97 || action == 98) && (id < 0 || !BoatEvents.validLength(action, length))) return 0;
            if (action == 90 && (id < 0 || length < 6 + MobSnapshot.LENGTH || length > 22 + MobSnapshot.LENGTH
                || (length - 6 - MobSnapshot.LENGTH) % 4 != 0)) return 0;
            if (action == 85 && (id < 0 || length < 35 || length > 256 * 1024)) return 0;
            if (action == 83 && (id < 0 || length < 7 || length > 256 * 1024)) return 0;
            if ((action == 74 || action == 75) && (id < 0 || length != PortalEvents.LENGTH)) return 0;
            if ((action == 76 || action == 77) && (id < 0 || length != (action == 76 ? 5 : 3))) return 0;
            if (action == 167 && (id < 0 || length != 109 && length != 109 + MobSnapshot.LENGTH
                && length != 110 && length != 110 + MobSnapshot.LENGTH)) return 0;
            if (action == 163 && (id < 0 || length != 4 + MobSnapshot.LENGTH)) return 0;
            if (action == 70 && (id < 0 || length != EffectEvents.TICK_LENGTH)) return 0;
            if (action == 65 && (id < 0 || !EffectEvents.validLength(length))) return 0;
            if (id == -1 && (action == 78 || (action >= 31 && action <= 35) || action == 39 || action == 43 || action == 64 || action == 139)) {
                line(host.environment(action, rawInput(length), length));
                return 1;
            }
            var player = onlinePlayer(id);
            if (action == 175 || action == 176) {
                if (id < -1 || length <= 101 || length > 256 * 1024 || action == 176 && id != -1) return 0;
                var shooter = player != null && host.ownsEntity(player) ? player : null;
                line(RocketEvents.dispatch(host, shooter, action, rawInput(length), length));
                return 1;
            }
            if (action == 202) {
                if (length < 25 || length > HopperEvents.MAX_BYTES || id < -1
                    || id != -1 && (player == null || !host.ownsEntity(player))) return 0;
                line(PlateEvents.geyser(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 198) {
                if (length < 104 || length > HopperEvents.MAX_BYTES || id < -1
                    || id != -1 && (player == null || !host.ownsEntity(player))) return 0;
                line(DecorationEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 204) {
                if (length < 13 || length > TntEvents.BLAST_HEADER + ExplosionEvents.MAX_ENTITY_BLOCKS * 12
                    || id != -1 && (player == null || !host.ownsEntity(player))) return 0;
                line(TntEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 170 || action == 192 || action == 199 || action == 205 || action == 226) {
                if (id < -1 || !LaunchEvents.validLength(length)) return 0;
                var shooter = player != null && host.ownsEntity(player) ? player : null;
                var data = rawInput(length);
                int size = length - 1;
                line(switch (data[size]) {
                    case 0 -> LaunchEvents.dispatch(host, shooter, data, size, action);
                    case 1 -> ArrowEvents.dispatch(host, null, action, data, size);
                    case 2 -> FireballEvents.dispatch(host, null, action, data, size);
                    case 3 -> RocketEvents.dispatch(host, shooter, action, data, size);
                    default -> "cancel";
                });
                return 1;
            }
            if (action == 107 && (player == null || !host.ownsEntity(player))) {
                line(RocketEvents.dispatch(host, null, action, rawInput(length), length));
                return 1;
            }
            if (action == 61 && (player == null || !host.ownsEntity(player))) {
                line(CloudEvents.apply(host, null, rawInput(length), length));
                return 1;
            }
            if (LaunchEvents.impact(action) && (player == null || !host.ownsEntity(player))) {
                // The shooter can retire or move between the Rust and Java checks.
                line(LaunchEvents.dispatch(host, null, rawInput(length), length, action));
                return 1;
            }
            if (player == null) return 0;
            if (action == 4) {
                for (var delivery : chat(player, input(length))) {
                    line(Integer.toString(delivery.recipient()));
                    line(delivery.encoded());
                }
                return 1;
            }
            if (action == 206) {
                if (!host.ownsEntity(player) || length < 5 + Integer.BYTES + MobSnapshot.LENGTH
                    || length > HopperEvents.MAX_BYTES) return 0;
                line(NameEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 229) {
                if (!host.ownsEntity(player) || length <= 7 + MobSnapshot.LENGTH || length > HopperEvents.MAX_BYTES) return 0;
                line(MobSnapshot.shear(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 228) {
                if (!host.ownsEntity(player) || length != 18) return 0;
                packs.status(player, rawInput(length));
                line("allow");
                return 1;
            }
            if (action == 224 || action == 225) {
                if (!host.ownsEntity(player) || length < 6 || length > 256 * 1024) return 0;
                line(channels.dispatch(player, action, rawInput(length), length) ? "allow" : "cancel");
                return 1;
            }
            if (action == 222) {
                if (!host.ownsEntity(player) || length < 6 || length > 2 * (5 + MobSnapshot.LENGTH)) return 0;
                line(SpectatorEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 220) {
                if (!host.ownsEntity(player) || length < 4 || length > HopperEvents.MAX_BYTES) return 0;
                line(disconnects.dispatch(player, rawInput(length), length));
                return 1;
            }
            if (action == 217) {
                if (!host.ownsEntity(player) || length != 1) return 0;
                int hand = Byte.toUnsignedInt(rawInput(length)[0]);
                if (hand > 2) return 0;
                line(MobSnapshot.resurrect(host, player, hand));
                return 1;
            }
            if (action == 212) {
                if (!host.ownsEntity(player) || length <= 1 || length > HopperEvents.MAX_BYTES) return 0;
                line(ItemChanges.editBook(host.manager, player, rawInput(length), length));
                return 1;
            }
            if (action == 223) {
                if (!host.ownsEntity(player) || length <= 29 || length > HopperEvents.MAX_BYTES) return 0;
                line(InteractEvents.placement(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 210) {
                if (!host.ownsEntity(player) || length <= 4 || length > HopperEvents.MAX_BYTES) return 0;
                line(InteractEvents.stopUsing(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 207) {
                if (!host.ownsEntity(player) || length <= 1 || length > HopperEvents.MAX_BYTES) return 0;
                line(InteractEvents.air(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 208) {
                if (!host.ownsEntity(player) || length != 12) return 0;
                line(AnimalEvents.phantom(host, player, rawInput(length)));
                return 1;
            }
            if (action == 194 || action == 195) {
                if (!host.ownsEntity(player) || length <= (action == 194 ? 96 : 22)
                    || length > HopperEvents.MAX_BYTES) return 0;
                line(action == 194 ? CushionEvents.dispatch(host, player, rawInput(length), length)
                    : PickEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 187) {
                if (!host.ownsEntity(player) || length < 24 || length > HopperEvents.MAX_BYTES) return 0;
                line(RepairEvents.anvil(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 183 || action == 184 || action == 219) {
                if (!host.ownsEntity(player) || length <= (action == 183 ? 17 : 13)
                    || length > 256 * 1024) return 0;
                line(GardenEvents.dispatch(host, player, action, rawInput(length), length));
                return 1;
            }
            if (action == 182) {
                if (!host.ownsEntity(player) || (length != 42 && length != 44)) return 0;
                line(BeaconEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 179) {
                if (!host.ownsEntity(player) || length <= 20 + MobSnapshot.LENGTH || length > 256 * 1024) return 0;
                line(FishEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 133 || action == 135 || action == 136 || action == 138
                || action == 177 || action == 178 || action == 181) {
                // Arrow count resets run on the detached pre-respawn owner.
                if (!ArrowEvents.validLength(action, length) || (action != 135 && !host.ownsEntity(player))) return 0;
                line(ArrowEvents.dispatch(host, player, action, rawInput(length), length));
                return 1;
            }
            if (action == 29 || action == 30) {
                if (length != 33) return 0;
                // The player is detached during the first callback. Its
                // original spawn chunk, not the entity, owns that call.
                line(PlayerLocations.respawn(host, player, action == 30, rawInput(length)));
                return 1;
            }
            if (action == 149 || action == 78 || (action >= 33 && action <= 38) || action == 40 || action == 41
                || (action >= 44 && action <= 50) || (action >= 54 && action <= 58) || (action >= 60 && action <= 65)
                || action == 67 || action == 69 || action == 70 || action == 163 || (action >= 74 && action <= 77) || (action >= 79 && action <= 83) || action == 85 || action == 86 || action == 88 || action == 90 || action == 91 || action == 93 || action == 97 || action == 98 || action == 105 || action == 110 || action == 118 || action == 165 || action == 167) {
                // Block callbacks also verify ownership of their positions.
                // A spawn reset belongs to the detached old point.
                if (action != 38 && !host.ownsEntity(player)) return 0;
                var data = rawInput(length);
                String decision = switch (action) {
                    case 33 -> EnvironmentEvents.dispatch(host, player, data, length, true);
                    case 34 -> GrowthEvents.dispatch(host, player, data, length);
                    case 78 -> PortalCreation.dispatch(host, player, data, length);
                    case 35 -> FireEvents.dispatch(host, player, data, length);
                    case 36 -> ItemChanges.fillMap(host.manager, player, data, length);
                    case 37 -> BedEvents.dispatch(host, player, data, length);
                    case 38 -> PlayerLocations.setSpawn(host, player, data, length);
                    case 44, 45 -> SignEvents.dispatch(host, player, data, length, action == 45);
                    case 46, 47, 48 -> LecternEvents.dispatch(host, player, action, data, length);
                    case 49 -> InteractEvents.dispatch(host, player, data, length);
                    case 149 -> InteractEvents.shear(host, player, data, length);
                    case 50 -> AnimalEvents.dispatch(host, player, data, length);
                    case 167 -> FireballEvents.deflect(host, player, data, length);
                    case 54 -> AttackEvents.dispatch(host, player, data, length);
                    case 55, 56, 57, 60, 62, 63, 67, 69, 118, 165 -> LaunchEvents.dispatch(host, player, data, length, action);
                    case 58 -> LaunchEvents.cooldown(host, player, data, length);
                    case 61 -> CloudEvents.apply(host, player, data, length);
                    case 64 -> EnvironmentEvents.change(host, player, ByteBuffer.wrap(data, 0, length));
                    case 65 -> EffectEvents.dispatch(host, player, data, length);
                    case 163 -> EffectEvents.appearance(host, player, data, length);
                    case 70 -> EffectEvents.tick(host, player, data, length);
                    case 74, 75 -> PortalEvents.contact(host, player, data, length, action == 75);
                    case 79, 80 -> PortalEvents.transfer(host, player, data, length, action == 80);
                    case 81 -> PortalEvents.endContact(host, player, data, length);
                    case 82 -> PortalEvents.credits(host, player, data, length);
                    case 76 -> RecipeEvents.recipe(host, player, data, length);
                    case 77 -> RecipeEvents.settings(host, player, data, length);
                    case 86, 88 -> CrystalEvents.dispatch(host, player, action, data, length);
                    case 93 -> RecipeEvents.bundle(host, player, data, length);
                    case 91, 97, 98 -> BoatEvents.dispatch(host, player, action, data, length);
                    case 110 -> MobSnapshot.enderman(host, player, data, length);
                    case 105 -> FrameEvents.dispatch(host, player, data, length);
                    case 90 -> AnimalEvents.ride(host, player, data, length);
                    case 85 -> EyeEvents.dispatch(host, player, data, length);
                    case 83 -> RecipeEvents.slot(host, player, data, length);
                    case 41 -> {
                        if (!player.isSleeping() || player.getSleepTicks() != 100) yield "cancel";
                        yield PlayerEntityExtraEvents.deepSleep(host.manager, player) ? "allow" : "cancel";
                    }
                    default -> {
                        var levels = ByteBuffer.wrap(data);
                        int old = levels.getInt(), current = levels.getInt();
                        if (old < 0 || current < 0 || current == old || player.getLevel() != current) {
                            throw new IllegalStateException("Invalid player level change");
                        }
                        org.bukkit.craftbukkit.event.CraftEventFactory.callPlayerLevelChangeEvent(player, old, current);
                        yield "allow";
                    }
                };
                line(decision);
                return 1;
            }
            if (!host.ownsEntity(player)) return 0;
            if (action == 151) {
                line(BoatEvents.movement(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 162) {
                line(TrialEvents.vault(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 169) {
                line(RaidEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 159) {
                line(PlateEvents.bell(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 171) {
                line(PlateEvents.game(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 145) {
                line(PlateEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 154) {
                line(VillagerEvents.trade(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 150) {
                if (length < 102 || length > 256 * 1024) return 0;
                line(StandEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 158) {
                if (length < 4 || length > 8192) return 0;
                line(AdvancementEvents.dispatch(host.advancements, player, rawInput(length), length));
                return 1;
            }
            if (action == 144) {
                if (length < 11 || length > 1024) return 0;
                line(StatisticEvents.increment(player, rawInput(length), length));
                return 1;
            }
            if (action == 31) {
                line(CauldronEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 28) {
                for (String result : DeathEvents.dispatch(host, player, rawInput(length), length)) line(result);
                return 1;
            }
            if (action == 27) {
                operators.begin(player);
                try {
                    operators.refresh(player);
                    for (String key : input(length).split("\n")) {
                        line(Boolean.toString(player.hasPermission(key)));
                    }
                    return 1;
                } finally {
                    operators.end();
                }
            }
            if (action == 252) {
                if (player == null || !host.ownsEntity(player) || length <= 72 || length > 1024) return 0;
                line(GroundItemView.dispatchRose(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 26) {
                line(GroundItemView.dispatchThrow(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 25) {
                line(ItemPickup.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 24) {
                line(BlockDrops.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action >= 21 && action <= 23) {
                line(ExperienceEvents.dispatch((org.bukkit.craftbukkit.entity.CraftPlayer) player,
                    action, rawInput(length), length));
                return 1;
            }
            if ((action == 51 || action == 52 || action == 66) && (length <= 0 || length > 256 * 1024)) return 0;
            if (action == 53 && length != 8 && length != 8 + MobSnapshot.LENGTH) return 0;
            if (action == 227 && (length <= 10 || length > 10 + 32767 + MobSnapshot.LENGTH)) return 0;
            if (action == 146) {
                line(BreedEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 143) {
                line(AnimalEvents.wolf(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 147) {
                line(KnotEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 142) {
                line(AnimalEvents.leash(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 140) {
                if (length < 93 || length > 113) return 0;
                line(AnimalEvents.horse(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 137) {
                if (length < 87 || length > 256 * 1024) return 0;
                line(FishingEvents.dispatch(host, player, rawInput(length), length));
                return 1;
            }
            if (action == 129) {
                if (!host.ownsEntity(player) || length != LightningEvents.LENGTH) return 0;
                line(LightningEvents.dispatch(host, player, action, rawInput(length), length));
                return 1;
            }
            if (action == 268) {
                if (!host.ownsEntity(player) || length != 8) return 0;
                line(AttackEvents.combust(host, player, rawInput(length)));
                return 1;
            }
            if (action == 116) {
                if (!host.ownsEntity(player) || length != 101 && length != 181 && length != 105 && length != 185) return 0;
                line(FireballEvents.dispatch(host, player, action, rawInput(length), length));
                return 1;
            }
            if (action == 102 || action == 103 || action == 106 || action == 107) {
                if (!host.ownsEntity(player) || length <= 84 || length > 256 * 1024) return 0;
                line(RocketEvents.dispatch(host, player, action, rawInput(length), length));
                return 1;
            }
            if ((action >= 16 && action <= 20) || (action >= 51 && action <= 53) || action == 66 || action == 227) {
                var payload = rawInput(length);
                line(action == 16 ? nativeDamage((org.bukkit.craftbukkit.entity.CraftPlayer) player, payload, length)
                    : LifeEvents.dispatch(host, (org.bukkit.craftbukkit.entity.CraftPlayer) player, action, payload, length));
                return 1;
            }
            if (action == 12) {
                line(ItemChanges.swap(host.manager, player, rawInput(length), length));
                return 1;
            }
            if (action == 201) {
                if ((length != 65 && length != 66) || !host.ownsEntity(player)) return 0;
                line(PlayerLocations.dispatch(host, player, action, rawInput(length), length));
                return 1;
            }
            if (action == 200) {
                if (length != 67 || !host.ownsEntity(player)) return 0;
                line(PlayerLocations.post(host, player, rawInput(length)));
                return 1;
            }
            if ((action >= 13 && action <= 15) || action == 59 || action == 96) {
                if (length != 64 && (length != 65 || (action != 14 && action != 15 && action != 59))) return 0;
                line(PlayerLocations.dispatch(host, player, action, rawInput(length), length));
                return 1;
            }
            if (action == 101) {
                if (!host.ownsEntity(player) || (length != 4 && length != 5)) return 0;
                String state = input(length);
                if (!state.equals("true") && !state.equals("false")) return 0;
                var event = new org.bukkit.event.entity.EntityToggleGlideEvent(player, Boolean.parseBoolean(state));
                host.manager.callEvent(event);
                line(event.isCancelled() ? "cancel" : "allow");
                return 1;
            }
            if (action >= 5 && action <= 11) {
                control(player, action, input(length));
                return 1;
            }
            if (action == 0 || action == 1) {
                LinkedHashMap<String, Command> known;
                synchronized (map) {
                    known = new LinkedHashMap<>(map.getKnownCommands());
                }
                for (var entry : known.entrySet()) {
                    var command = entry.getValue();
                    if (!isPluginCommand(command) || !command.testPermissionSilent(player)) continue;
                    if (action == 0) line(entry.getKey());
                    else if (entry.getKey().equals(command.getLabel())) {
                        line(command.getUsage().replace("<command>", command.getLabel()));
                    }
                }
                return 1;
            }
            String body = input(length);
            var command = registeredCommand(body);
            if (action == 2) return command != null && execute(player, body, command) ? 1 : 0;
            try {
                if (action == 3) {
                    var values = tabComplete(player, body.startsWith("/") ? body : "/" + body, false);
                    if (values == null) return command == null ? 0 : 1;
                    for (var value : values) line(value);
                    return 1;
                }
                return 0;
            } catch (CommandException error) {
                logCommandFailure(command, error);
                return 1;
            }
        } catch (Throwable ex) {
            host.failure.compareAndSet(null, ex);
            return -1;
        } finally {
            host.leaveEvent(previousEvent);
            host.scheduler.leave();
        }
    }
}
