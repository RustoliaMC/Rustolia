import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import io.netty.buffer.Unpooled;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.ClientboundCustomChatCompletionsPacket;
import net.minecraft.network.protocol.game.ClientboundCustomChatCompletionsPacket.Action;
import net.minecraft.network.protocol.game.ClientboundHurtAnimationPacket;
import net.minecraft.network.protocol.game.GameProtocols;
import static java.lang.foreign.ValueLayout.*;
import java.nio.file.Path;
import java.time.Duration;
import java.time.Instant;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Date;
import java.util.List;
import java.util.LinkedHashSet;
import java.util.Objects;
import java.util.Optional;
import java.util.SequencedCollection;
import java.util.Set;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Predicate;
import java.util.function.UnaryOperator;
import com.destroystokyo.paper.ClientOption;
import com.destroystokyo.paper.profile.CraftPlayerProfile;
import com.destroystokyo.paper.profile.PlayerProfile;
import com.mojang.authlib.GameProfile;
import io.papermc.paper.entity.LookAnchor;
import io.papermc.paper.entity.PlayerPostEffects;
import io.papermc.paper.math.Angle;
import io.papermc.paper.math.Position;
import io.papermc.paper.datacomponent.DataComponentTypes;
import io.papermc.paper.datacomponent.item.WrittenBookContent;
import io.papermc.paper.dialog.Dialog;
import io.papermc.paper.dialog.PaperDialog;
import net.kyori.adventure.dialog.DialogLike;
import net.kyori.adventure.inventory.Book;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.object.ObjectContents;
import net.kyori.adventure.text.object.PlayerHeadObjectContents;
import net.kyori.adventure.util.TriState;
import net.minecraft.commands.arguments.EntityAnchorArgument;
import net.minecraft.network.protocol.game.ClientboundEntityEventPacket;
import net.minecraft.network.protocol.game.ClientboundGameEventPacket;
import net.minecraft.network.protocol.game.ClientboundMapItemDataPacket;
import net.minecraft.network.protocol.common.ClientboundClearDialogPacket;
import net.minecraft.network.protocol.common.ClientboundShowDialogPacket;
import net.minecraft.network.protocol.game.ClientboundOpenBookPacket;
import net.minecraft.network.protocol.game.ClientboundSetPlayerInventoryPacket;
import net.minecraft.network.protocol.game.ClientboundOpenSignEditorPacket;
import net.minecraft.network.protocol.game.ClientboundPlayerLookAtPacket;
import net.minecraft.network.protocol.game.ClientboundSetHealthPacket;
import net.minecraft.network.protocol.game.ClientboundTakeItemEntityPacket;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.level.block.entity.SignTextSlot;
import net.minecraft.world.level.saveddata.maps.MapDecoration;
import net.minecraft.world.level.saveddata.maps.MapId;
import net.minecraft.world.level.saveddata.maps.MapItemSavedData.MapPatch;
import org.bukkit.Bukkit;
import org.bukkit.Chunk;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.block.Sign;
import org.bukkit.block.sign.Side;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.map.CraftMapCursor;
import org.bukkit.craftbukkit.map.CraftMapView;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Item;
import org.bukkit.entity.EnderPearl;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Pose;
import org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import net.minecraft.core.BlockPos;
import net.minecraft.core.UUIDUtil;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.Block;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.entity.Player;
import org.bukkit.event.HandlerList;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.InventoryView;
import org.bukkit.map.MapView;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.permissions.PermissionAttachment;
import org.bukkit.plugin.java.JavaPlugin;

import static org.mockito.Mockito.*;

/** Scripted two-lifetime fixture using the shared JVM host. */
@SuppressWarnings({"deprecation", "removal"})
final class LiveGame extends LiveHost {
    private static final int LOOK_AT_ROTATION = 4;

    private JavaPlugin plugin;
    private PermissibleBase permissions;
    private PermissionAttachment grant;
    private volatile Player player;
    private LocalClient first;

    LiveGame(Arena arena, Path library, PaperPluginManagerImpl manager) throws ReflectiveOperationException {
        super(arena, library, manager, null);
    }

    @Override boolean ownsEntity(org.bukkit.entity.Entity entity) {
        return entity == player && scheduler.ownsEntity(entity.getEntityId());
    }

    @Override List<Player> onlinePlayers() {
        var current = player;
        return current != null && current.isOnline() ? List.of(current) : List.of();
    }

    @Override void onPlayer(String name, UUID uuid, int id, int x, int z, Lifecycle event) {
        if (!plugin.isEnabled()) return; // Second visit reopens the world without a plugin.
        if (x != (event == Lifecycle.QUIT ? 98 : 2) || z != 2) {
            throw new AssertionError("Incorrect lifecycle location or player");
        }
        notifyPlayer(actor(name, uuid), event);
    }

    @Override void onServer(int port) throws Exception {
        blocks.world.setViewDistance(2);
        blocks.world.setSimulationDistance(2);
        if (first == null) exercisePlugin(port);
        else LiveClient.visit(port, first, () -> {}, () -> null, () -> null);
    }

    // The session registration is live only during the native run. Keep
    // enable, disable and all task state queries inside that lifetime.
    private void exercisePlugin(int port) throws Exception {
        manager.enablePlugin(plugin);
        try {
            if (!plugin.isEnabled() || HandlerList.getRegisteredListeners(plugin).size() != 11) {
                throw new AssertionError("Missing live plugin listeners");
            }
            first = LiveClient.visit(port, null,
                () -> grant = permissions.addAttachment(plugin, "fixture.edit", true),
                this::verifyTasks, () -> checkEntity("awaitDestination", List.of(
                    "destination true true NEXT_RUNS_CANCELLED", "arrival true false GRASS_BLOCK", "CANCELLED")));
            checkEntity("awaitDisconnect", List.of("retired true true", "removed true false",
                "CANCELLED", "CANCELLED", "after false true 0"));
            checkEntity("lifecycle", List.of("join PluginPlayer true true true true",
                "loaded false PluginPlayer true true true true", "quit PluginPlayer true true true true"));
            System.out.println("TRACE LiveSession verified join, client loaded and quit on two owners");
            if (scheduler.findEntity(player.getUniqueId()) != -1) throw new AssertionError("Disconnected player retained");
            System.out.println("TRACE LiveEntity verified 11 observations across migration and retirement");
        } finally {
            if (grant != null) permissions.removeAttachment(grant);
            manager.disablePlugin(plugin);
        }
        var cancelled = plugin.getClass().getMethod("cancellations").invoke(plugin);
        if (!List.of("CANCELLED_BY_CALLER", "CANCELLED", "CANCELLED").equals(cancelled)) {
            throw new AssertionError("Task states after disable " + cancelled);
        }
        System.out.println("TRACE LiveScheduler verified 5 task observations and 3 cancellation states");
    }

    private Object checkEntity(String method, List<String> expected) throws ReflectiveOperationException {
        var trace = plugin.getClass().getMethod(method).invoke(plugin);
        if (!expected.equals(trace)) throw new AssertionError(method + " " + trace);
        return trace;
    }

    private Object verifyTasks() throws ReflectiveOperationException {
        var expected = List.of(
            "global true true true NEXT_RUNS_CANCELLED",
            "immediate true GRASS_BLOCK",
            "published true false AIR STONE distant-owned=false distant-denied=true"
                + " outside-view-loaded=true outside-view-owned=true outside-view-visible=false"
                + " outside-view-type=GRASS_BLOCK NEXT_RUNS_CANCELLED",
            "nested true false true",
            "delayed RUNNING true STONE");
        var trace = plugin.getClass().getMethod("awaitTasks").invoke(plugin);
        if (!expected.equals(trace)) throw new AssertionError("Live task trace " + trace);
        checkEntity("awaitOrigin", List.of("execute true", "next RUNNING true", "origin true false true"));
        System.out.println("Live task trace " + trace);
        return trace;
    }

    private synchronized Player actor(String name, UUID id) {
        if (!LiveClient.PLAYER.equals(name) || !UUIDUtil.createOfflinePlayerUUID(name).equals(id)) {
            throw new AssertionError("Incorrect event profile " + name + " " + id);
        }
        if (player == null) {
            int entity = scheduler.findEntity(id);
            if (entity < 0) throw new AssertionError("Missing connected player entity");
            var tasks = scheduler.entity(entity);
            player = CraftHandles.player(entity, new com.mojang.authlib.GameProfile(id, name));
            doReturn(tasks).when(player).getScheduler();
            var inventory = new PlayerInventoryView(symbols, api);
            inventory.attach(player, this);
            new PlayerLocations(symbols, worlds).attach(player);
            worlds.distances.attach(player, entity);
            new PlayerFeedback(this, symbols).attach(player, entity);
            new PluginBossBars(new ViewerChanges(symbols)).attach(player);
            doReturn(Component.text(name)).when(player).displayName();
            doReturn(name).when(player).getDisplayName();
            bindMovement(this, player);
            CommandBridge.attachSwing(this, player, entity);
            var admission = new PluginAdmission(this);
            admission.bindPlayer(player);
            PlayerRecipeAndRespawn.attach(this, (CraftPlayer) player);
            admission.attach(player);
            attachPlayerMethods(this, player);
            doAnswer(call -> scheduler.findEntity(id) == entity).when(player).isOnline();
            doAnswer(call -> worlds.player(entity)).when(player).getWorld();
            doAnswer(call -> {
                synchronized (permissions) {
                    return permissions.hasPermission((String) call.getArgument(0));
                }
            }).when(player).hasPermission(anyString());
        }
        return player;
    }

    static RustWorld entitySource(LiveHost host, Player player) {
        if (!host.ownsEntity(player)) throw new IllegalStateException("Not on player owner");
        var level = RustWorld.liveLevel(player.getWorld());
        if (level == null) throw new IllegalStateException("Player world is unavailable");
        return level;
    }

    private static void bindMovement(LiveHost host, Player player) {
        int id = player.getEntityId();
        doAnswer(call -> host.api.playerState(id, RustApiBridge.PlayerState.ALLOW_FLIGHT) == 1).when(player).getAllowFlight();
        doAnswer(call -> host.api.playerSpeed(id, RustApiBridge.PlayerState.FLY_SPEED)).when(player).getFlySpeed();
        doAnswer(call -> host.api.playerSpeed(id, RustApiBridge.PlayerState.WALK_SPEED)).when(player).getWalkSpeed();
        doAnswer(call -> {
            int bits = host.api.playerState(id, RustApiBridge.PlayerState.CONTROL_STATE) >>> 16;
            return new org.bukkit.craftbukkit.CraftInput(new net.minecraft.world.entity.player.Input(
                (bits & 1) != 0, (bits & 2) != 0, (bits & 4) != 0, (bits & 8) != 0,
                (bits & 16) != 0, (bits & 32) != 0, (bits & 64) != 0));
        }).when(player).getCurrentInput();
    }

    static void attachPlayerMethods(LiveHost host, Player player) {
        var packets = new PlayPackets(host.symbols);
        attachPlayerState(host, player);
        attachLivingMethods(host, player, packets);
        attachEntityMethods(host, player, packets);
        attachProfile(host, player);
        attachPlayerPresentation(host, player, packets);
        attachHumanMethods(host, player);
        doReturn(EntityType.PLAYER).when(player).getType();
        doAnswer(call -> player.getBoundingBox().getWidthX()).when(player).getWidth();
        doAnswer(call -> player.getBoundingBox().getHeight()).when(player).getHeight();
        doAnswer(call -> {
            var gravity = player.getAttribute(org.bukkit.attribute.Attribute.GRAVITY);
            return gravity == null ? 0.08 : gravity.getValue();
        }).when(player).getDefaultGravity();
        doReturn(0.98F).when(player).getAirDrag();
        doReturn(org.bukkit.SoundCategory.PLAYERS).when(player).getSoundCategory();
        doReturn(org.bukkit.entity.SpawnCategory.MISC).when(player).getSpawnCategory();
        doReturn(org.bukkit.block.PistonMoveReaction.MOVE).when(player).getPistonMoveReaction();
        doAnswer(call ->
            EntityAdapterDefaults.alliedTo(player, call.getArgument(0))).when(player).isAlliedTo(nullable(org.bukkit.entity.Entity.class));
        doAnswer(call ->
            EntityAdapterDefaults.collidesAt(player, call.getArgument(0))).when(player).collidesAt(nullable(Location.class));
        doAnswer(call ->
            EntityAdapterDefaults.collides(player, call.getArgument(0))).when(player).wouldCollideUsing(nullable(org.bukkit.util.BoundingBox.class));
        doReturn(org.bukkit.entity.EntityCategory.NONE).when(player).getCategory();
        doReturn(true).when(player).isCollidable();
        doReturn(java.util.concurrent.ConcurrentHashMap.<UUID>newKeySet()).when(player).getCollidableExemptions();
        doAnswer(call -> player.isHandRaised() ? player.getActiveItem() : null).when(player).getItemInUse();
        doAnswer(call ->
            EntityAdapterDefaults.hasLineOfSight(player, call.getArgument(0))).when(player).hasLineOfSight(nullable(org.bukkit.entity.Entity.class));
        doAnswer(call ->
            EntityAdapterDefaults.hasLineOfSight(player, call.getArgument(0))).when(player).hasLineOfSight(nullable(Location.class));
        doAnswer(call ->
            EntityAdapterDefaults.lineOfSight(player, call.getArgument(0), call.getArgument(1))).when(player).getLineOfSight(nullable(java.util.Set.class), anyInt());
        doAnswer(call -> {
            var blocks = EntityAdapterDefaults.lineOfSight(player, call.getArgument(0), call.getArgument(1));
            return blocks.isEmpty() ? null : blocks.getLast();
        }).when(player).getTargetBlock(nullable(java.util.Set.class), anyInt());
        doAnswer(call -> host.api.playerState(player.getEntityId(), RustApiBridge.PlayerState.AFFECTS_SPAWNING) == 1)
            .when(player).getAffectsSpawning();
        doAnswer(call -> host.api.editPlayerState(player.getEntityId(), RustApiBridge.PlayerState.AFFECTS_SPAWNING,
            call.<Boolean>getArgument(0) ? 1 : 0)).when(player).setAffectsSpawning(anyBoolean());
        doAnswer(call -> new java.util.ArrayList<>(player.getWorld().getNearbyEntities(player.getBoundingBox()
            .expand(call.<Double>getArgument(0), call.<Double>getArgument(1), call.<Double>getArgument(2)),
            entity -> entity != player))).when(player).getNearbyEntities(anyDouble(), anyDouble(), anyDouble());
        doAnswer(call -> Bukkit.getWorlds().stream()
            .flatMap(world -> world.getEntities().stream()).filter(EnderPearl.class::isInstance).map(EnderPearl.class::cast)
            .filter(pearl -> player.getUniqueId().equals(pearl.getOwnerUniqueId())).toList()).when(player).getEnderPearls();
        doAnswer(call -> {
            String text = Objects.requireNonNull(call.getArgument(0), "message");
            if (text.isEmpty()) return null;
            player.resetIdleDuration();
            if (text.startsWith("/")) {
                var event = new org.bukkit.event.player.PlayerCommandPreprocessEvent(player, text,
                    new LinkedHashSet<>(host.onlinePlayers()));
                host.manager.callEvent(event);
                if (!event.isCancelled() && event.getMessage().startsWith("/")) {
                    Bukkit.dispatchCommand(player, event.getMessage().substring(1));
                }
            } else if (player.isConversing()) {
                player.acceptConversationInput(text);
            } else {
                CompletableFuture.runAsync(() -> {
                    for (var delivery : ChatEvents.dispatch(host, player, text)) {
                        var recipient = host.onlinePlayers().stream()
                            .filter(viewer -> viewer.getEntityId() == delivery.recipient()).findFirst().orElse(null);
                        if (recipient != null) recipient.sendMessage(delivery.component());
                    }
                }).exceptionally(error -> {
                    Bukkit.getLogger().log(java.util.logging.Level.WARNING, "Plugin chat failed", error);
                    return null;
                });
            }
            return null;
        }).when(player).chat(nullable(String.class));
        doAnswer(call -> sendCompletions(packets, player, Action.ADD, call.getArgument(0)))
            .when(player).addCustomChatCompletions(nullable(Collection.class));
        doAnswer(call -> sendCompletions(packets, player, Action.REMOVE, call.getArgument(0)))
            .when(player).removeCustomChatCompletions(nullable(Collection.class));
        doAnswer(call -> sendCompletions(packets, player, Action.SET, call.getArgument(0)))
            .when(player).setCustomChatCompletions(nullable(Collection.class));
        doAnswer(call -> sendCompletions(packets, player, Action.ADD, call.getArgument(0)))
            .when(player).addAdditionalChatCompletions(nullable(Collection.class));
        doAnswer(call -> sendCompletions(packets, player, Action.REMOVE, call.getArgument(0)))
            .when(player).removeAdditionalChatCompletions(nullable(Collection.class));
        doAnswer(call -> {
            packets.send(player.getEntityId(), new ClientboundHurtAnimationPacket(player.getEntityId(),
                call.<Float>getArgument(0) + 90F));
            return null;
        }).when(player).sendHurtAnimation(anyFloat());
        doAnswer(call -> {
            Collection<Player> viewers = call.getArgument(0);
            var packet = new ClientboundHurtAnimationPacket(player.getEntityId(), 0F);
            for (var viewer : viewers) packets.send(viewer.getEntityId(), packet);
            return null;
        }).when(player).broadcastHurtAnimation(nullable(Collection.class));
    }

    private static void attachPlayerState(LiveHost host, Player player) {
        var deathScreenScore = new java.util.concurrent.atomic.AtomicInteger();
        int id = player.getEntityId();
        doAnswer(call -> deathScreenScore.get()).when(player).getDeathScreenScore();
        doAnswer(call -> { deathScreenScore.set(call.getArgument(0)); return null; }).when(player).setDeathScreenScore(anyInt());
        doAnswer(call -> host.api.playerState(id, RustApiBridge.PlayerState.SATURATED_REGEN)).when(player).getSaturatedRegenRate();
        doAnswer(call -> host.api.playerState(id, RustApiBridge.PlayerState.UNSATURATED_REGEN)).when(player).getUnsaturatedRegenRate();
        doAnswer(call -> host.api.playerState(id, RustApiBridge.PlayerState.STARVATION)).when(player).getStarvationRate();
        doAnswer(call -> host.api.editPlayerState(id, RustApiBridge.PlayerState.SATURATED_REGEN, call.getArgument(0)))
            .when(player).setSaturatedRegenRate(anyInt());
        doAnswer(call -> host.api.editPlayerState(id, RustApiBridge.PlayerState.UNSATURATED_REGEN, call.getArgument(0)))
            .when(player).setUnsaturatedRegenRate(anyInt());
        doAnswer(call -> host.api.editPlayerState(id, RustApiBridge.PlayerState.STARVATION, call.getArgument(0)))
            .when(player).setStarvationRate(anyInt());
        bindPhysics(host.api, player, id);
        doAnswer(call -> environment(host, id, 1)).when(player).isInWater();
        doAnswer(call -> environment(host, id, 2)).when(player).isUnderWater();
        doAnswer(call -> environment(host, id, 4)).when(player).isInLava();
        doAnswer(call -> environment(host, id, 8)).when(player).isInBubbleColumn();
        doAnswer(call -> environment(host, id, 16)).when(player).isInPowderedSnow();
        doAnswer(call -> environment(host, id, 32)).when(player).isInRain();
        doAnswer(call -> breakBlock(host, player, call.getArgument(0))).when(player).breakBlock(nullable(org.bukkit.block.Block.class));
        doCallRealMethod().when(player).boostElytra(nullable(org.bukkit.inventory.ItemStack.class));
    }

    private static boolean environment(LiveHost host, int id, int mask) {
        return (host.api.playerState(id, RustApiBridge.PlayerState.ENVIRONMENT) & mask) != 0;
    }

    static void attachProfile(LiveHost host, Player player) {
        var handle = ((org.bukkit.craftbukkit.entity.CraftPlayer) player).getHandle();
        doAnswer(call -> new CraftPlayerProfile(handle.getGameProfile())).when(player).getPlayerProfile();
        doAnswer(call -> {
            PlayerProfile value = Objects.requireNonNull(call.getArgument(0), "profile");
            var copy = CraftPlayerProfile.asAuthlibCopy(value);
            // The live roster and the client's entity tracker use the admitted UUID.
            var profile = new GameProfile(player.getUniqueId(), copy.name(), copy.properties());
            synchronized (player) {
                if (!host.replacePlayerProfile(player.getEntityId(), profile)) {
                    throw new IllegalArgumentException("Invalid player profile or expired connection");
                }
                handle.gameProfile = profile;
            }
            return null;
        }).when(player).setPlayerProfile(nullable(PlayerProfile.class));
    }

    private static final class Presentation {
        volatile double healthScale = 20;
        volatile boolean healthScaled, seenWinScreen;
        volatile Instant activeSince = Instant.now();
    }

    private static void attachPlayerPresentation(LiveHost host, Player player, PlayPackets packets) {
        var state = new Presentation();
        int id = player.getEntityId();
        doAnswer(call -> state.healthScale).when(player).getHealthScale();
        doAnswer(call -> state.healthScaled).when(player).isHealthScaled();
        doAnswer(call -> {
            double scale = call.getArgument(0);
            if (!(scale > 0) || !Float.isFinite((float) scale) || (float) scale == 0) {
                throw new IllegalArgumentException("Health scale must be finite and positive");
            }
            host.api.editLiving(RustApiBridge.PLAYER, id, RustApiBridge.PLAYER_HEALTH_SCALE, 0, Double.toString(scale));
            state.healthScale = scale;
            state.healthScaled = true;
            return null;
        }).when(player).setHealthScale(anyDouble());
        doAnswer(call -> {
            boolean scaled = call.getArgument(0);
            if (state.healthScaled != scaled) {
                host.api.editPlayerState(id, RustApiBridge.PlayerState.HEALTH_SCALED, scaled ? 1 : 0);
                state.healthScaled = scaled;
            }
            return null;
        }).when(player).setHealthScaled(anyBoolean());
        doAnswer(call -> Duration.between(state.activeSince, Instant.now())).when(player).getIdleDuration();
        doAnswer(call -> { state.activeSince = Instant.now(); return null; }).when(player).resetIdleDuration();
        doAnswer(call -> state.seenWinScreen).when(player).hasSeenWinScreen();
        doAnswer(call -> { state.seenWinScreen = call.getArgument(0); return null; }).when(player).setHasSeenWinScreen(anyBoolean());
        doAnswer(call -> {
            sendIfOnline(packets, player, new ClientboundGameEventPacket(ClientboundGameEventPacket.WIN_GAME, 1));
            state.seenWinScreen = true;
            return null;
        }).when(player).showWinScreen();
        doAnswer(call -> sentChunks(player)).when(player).getSentChunks();
        doAnswer(call -> {
            var keys = new LinkedHashSet<Long>();
            for (var chunk : player.getSentChunks()) keys.add(Chunk.getChunkKey(chunk.getX(), chunk.getZ()));
            return Set.copyOf(keys);
        }).when(player).getSentChunkKeys();
        doAnswer(call -> player.getSentChunkKeys().contains(call.<Long>getArgument(0))).when(player).isChunkSent(anyLong());
        doAnswer(call -> {
            Chunk chunk = call.getArgument(0);
            return chunk != null && chunk.getWorld() == player.getWorld()
                && player.isChunkSent(Chunk.getChunkKey(chunk.getX(), chunk.getZ()));
        }).when(player).isChunkSent(nullable(Chunk.class));
        doAnswer(call -> sendIfOnline(packets, player, new ClientboundSetHealthPacket(
            (float) call.<Double>getArgument(0).doubleValue(), call.getArgument(1), call.getArgument(2))))
            .when(player).sendHealthUpdate(anyDouble(), anyInt(), anyFloat());
        doAnswer(call -> {
            double health = player.getHealth();
            if (state.healthScaled && player.getMaxHealth() > 0) health = health / player.getMaxHealth() * state.healthScale;
            player.sendHealthUpdate(health, player.getFoodLevel(), player.getSaturation());
            return null;
        }).when(player).sendHealthUpdate();
        doAnswer(call -> {
            int level = call.<Byte>getArgument(0);
            if (level >= 0 && level <= 4 && player instanceof CraftPlayer craft) {
                sendIfOnline(packets, player, new ClientboundEntityEventPacket(craft.getHandle(), (byte) (24 + level)));
            }
            return null;
        }).when(player).sendOpLevel(anyByte());
        doAnswer(call -> sendMap(packets, player, call.getArgument(0))).when(player).sendMap(nullable(MapView.class));
        attachBooksAndDialogs(player, packets);
        doCallRealMethod().when(player).openSign(nullable(Sign.class));
        doAnswer(call -> {
            Sign sign = Objects.requireNonNull(call.getArgument(0), "sign");
            if (sign.getWorld() != player.getWorld()) throw new IllegalArgumentException("Sign must be in the player's world");
            return openSign(packets, player, BlockPos.containing(sign.getX(), sign.getY(), sign.getZ()), call.getArgument(1));
        }).when(player).openSign(nullable(Sign.class), nullable(Side.class));
        doAnswer(call -> {
            Position at = Objects.requireNonNull(call.getArgument(0), "position");
            return openSign(packets, player, new BlockPos(at.blockX(), at.blockY(), at.blockZ()), call.getArgument(1));
        }).when(player).openVirtualSign(nullable(Position.class), nullable(Side.class));
        doAnswer(call -> Bukkit.getServer() == null ? null : Bukkit.getServer().getResourcePackHash())
            .when(player).getResourcePackHash();
        doReturn(new PostEffects(player, packets)).when(player).postEffects();
        doAnswer(call -> {
            if (player.isOnline()) host.refreshCommands(player.getEntityId());
            return null;
        }).when(player).updateCommands();
        doAnswer(call -> null).when(player).resetFlyingTicks();
        doAnswer(call -> host.api.editPlayerState(id, RustApiBridge.PlayerState.RESET_ATTACK, 0)).when(player).resetCooldown();
        doAnswer(call -> host.api.playerSpeed(id, RustApiBridge.PlayerState.ATTACK_PERIOD)).when(player).getCooldownPeriod();
        doAnswer(call -> {
            int elapsed = host.api.playerState(id, RustApiBridge.PlayerState.ATTACK_ELAPSED);
            if (elapsed == -1) return 1F;
            return Math.clamp((elapsed + call.<Float>getArgument(0)) / player.getCooldownPeriod(), 0F, 1F);
        }).when(player).getCooledAttackStrength(anyFloat());
        doCallRealMethod().when(player).banPlayerIP(nullable(String.class));
        doCallRealMethod().when(player).banPlayerIP(nullable(String.class), anyBoolean());
        doCallRealMethod().when(player).banPlayerIP(nullable(String.class), nullable(String.class));
        doCallRealMethod().when(player).banPlayerIP(nullable(String.class), nullable(String.class), anyBoolean());
        doCallRealMethod().when(player).banPlayerIP(nullable(String.class), nullable(Date.class));
        doCallRealMethod().when(player).banPlayerIP(nullable(String.class), nullable(Date.class), anyBoolean());
        doCallRealMethod().when(player).banPlayerIP(nullable(String.class), nullable(Date.class), nullable(String.class));
        doAnswer(call -> {
            var address = player.getAddress();
            if (address == null || address.getAddress() == null) return null;
            var list = Bukkit.getServer().getBanList(io.papermc.paper.ban.BanListType.IP);
            String reason = call.getArgument(0);
            var entry = list.addBan(address.getAddress(), reason, call.<Date>getArgument(1), call.getArgument(2));
            if (call.<Boolean>getArgument(3) && player.isOnline()) player.kickPlayer(reason);
            return entry;
        }).when(player).banPlayerIP(nullable(String.class), nullable(Date.class), nullable(String.class), anyBoolean());
        doAnswer(call -> {
            PlayerHeadObjectContents.Builder builder = Objects.requireNonNull(call.getArgument(0), "builder");
            var profile = player.getPlayerProfile();
            if (profile != null) profile.applySkinToPlayerHeadContents(builder);
            var parts = player.getClientOption(ClientOption.SKIN_PARTS);
            if (parts != null) builder.hat(parts.hasHatsEnabled());
            return null;
        }).when(player).applySkinToPlayerHeadContents(nullable(PlayerHeadObjectContents.Builder.class));
        doAnswer(call -> ObjectContents.playerHead(player)).when(player).asObjectContents();
        doAnswer(call -> {
            var display = player.displayName();
            var hover = net.kyori.adventure.text.event.HoverEvent.ShowEntity.showEntity(
                player.getType().getKey(), player.getUniqueId(), display);
            UnaryOperator<net.kyori.adventure.text.event.HoverEvent.ShowEntity> operator = call.getArgument(0);
            return net.kyori.adventure.text.event.HoverEvent.showEntity(operator.apply(hover));
        }).when(player).asHoverEvent(any(UnaryOperator.class));
        doAnswer(call -> player.asHoverEvent(UnaryOperator.identity())).when(player).asHoverEvent();
    }

    private static Set<Chunk> sentChunks(Player player) {
        var world = player.getWorld();
        if (world == null) return Set.of();
        var location = player.getLocation();
        if (location == null) return Set.of();
        int x = location.getBlockX() >> 4;
        int z = location.getBlockZ() >> 4;
        int distance = player.getSendViewDistance();
        if (distance <= 0) distance = player.getViewDistance();
        if (distance <= 0) distance = world.getViewDistance();
        var sent = new LinkedHashSet<Chunk>();
        for (var chunk : world.getLoadedChunks()) {
            if (Math.abs(chunk.getX() - x) <= distance && Math.abs(chunk.getZ() - z) <= distance) sent.add(chunk);
        }
        return Set.copyOf(sent);
    }

    private static Void sendIfOnline(PlayPackets packets, Player player, Packet<? super ClientGamePacketListener> packet) {
        if (player.isOnline()) packets.send(player.getEntityId(), packet);
        return null;
    }

    static void attachBooksAndDialogs(Player player, PlayPackets packets) {
        doAnswer(call -> {
            org.bukkit.inventory.ItemStack book = call.getArgument(0);
            if (book == null || !book.hasData(DataComponentTypes.WRITTEN_BOOK_CONTENT)) {
                throw new IllegalArgumentException("ItemStack must have a written_book_content component");
            }
            return openBook(packets, player, CraftItemStack.asNMSCopy(book));
        }).when(player).openBook(nullable(org.bukkit.inventory.ItemStack.class));
        doAnswer(call -> {
            Book book = Objects.requireNonNull(call.getArgument(0), "book");
            var item = org.bukkit.inventory.ItemType.WRITTEN_BOOK.createItemStack();
            item.setData(DataComponentTypes.WRITTEN_BOOK_CONTENT,
                WrittenBookContent.writtenBookContent("", "").addPages(book.pages()));
            return openBook(packets, player, CraftItemStack.unwrap(item));
        }).when(player).openBook(nullable(Book.class));
        doAnswer(call -> {
            if (!player.isOnline()) return null;
            DialogLike dialog = Objects.requireNonNull(call.getArgument(0), "dialog");
            return sendIfOnline(packets, player,
                new ClientboundShowDialogPacket(PaperDialog.bukkitToMinecraftHolder((Dialog) dialog)));
        }).when(player).showDialog(nullable(DialogLike.class));
        doAnswer(call -> sendIfOnline(packets, player, ClientboundClearDialogPacket.INSTANCE)).when(player).closeDialog();
    }

    private static Void openBook(PlayPackets packets, Player player, ItemStack book) {
        if (player.isOnline()) {
            var inventory = player.getInventory();
            int slot = inventory.getHeldItemSlot();
            var held = CraftItemStack.asNMSCopy(inventory.getItemInMainHand());
            packets.sendBundle(player.getEntityId(), List.of(
                new ClientboundSetPlayerInventoryPacket(slot, book),
                new ClientboundOpenBookPacket(InteractionHand.MAIN_HAND),
                new ClientboundSetPlayerInventoryPacket(slot, held)));
        }
        return null;
    }

    private static Void openSign(PlayPackets packets, Player player, BlockPos position, Side side) {
        var slot = Objects.requireNonNull(side, "side") == Side.FRONT ? SignTextSlot.FRONT : SignTextSlot.BACK;
        return sendIfOnline(packets, player, new ClientboundOpenSignEditorPacket(position, slot));
    }

    private static Void sendMap(PlayPackets packets, Player player, MapView map) {
        if (!(map instanceof CraftMapView view) || !(player instanceof CraftPlayer craft) || !player.isOnline()) return null;
        var data = view.render(craft);
        var cursors = new ArrayList<MapDecoration>();
        for (var cursor : data.cursors) {
            if (!cursor.isVisible()) continue;
            var type = CraftMapCursor.CraftType.bukkitToMinecraftHolder(cursor.getType());
            var caption = org.bukkit.craftbukkit.util.CraftChatMessage.fromStringOrOptional(cursor.getCaption());
            cursors.add(new MapDecoration(type, cursor.getX(), cursor.getY(), cursor.getDirection(), caption));
        }
        var patch = new MapPatch(0, 0, 128, 128, data.buffer);
        return sendIfOnline(packets, player, new ClientboundMapItemDataPacket(
            new MapId(map.getId()), map.getScale().getValue(), map.isLocked(), cursors, patch));
    }

    private static final class PostEffects implements PlayerPostEffects {
        private final Player player;
        private final PlayPackets packets;
        private final LinkedHashSet<Key> effects = new LinkedHashSet<>();

        PostEffects(Player player, PlayPackets packets) {
            this.player = player;
            this.packets = packets;
        }

        @Override public synchronized List<Key> values() { return List.copyOf(effects); }
        @Override public synchronized boolean set(SequencedCollection<Key> values) {
            var replacement = new LinkedHashSet<>(List.copyOf(values));
            if (replacement.size() != values.size()) throw new IllegalArgumentException("Duplicate post effects");
            if (values().equals(List.copyOf(replacement))) return false;
            effects.clear();
            effects.addAll(replacement);
            return true;
        }
        @Override public synchronized boolean add(Key key) { return effects.add(Objects.requireNonNull(key)); }
        @Override public synchronized boolean remove(Key key) { return effects.remove(key); }
        @Override public synchronized boolean clear() {
            if (effects.isEmpty()) return false;
            effects.clear();
            return true;
        }
        @Override public void update() {
            var identifiers = values().stream().map(io.papermc.paper.adventure.PaperAdventure::asVanilla).toList();
            sendIfOnline(packets, player, new net.minecraft.network.protocol.common.ClientboundPostEffectsPacket(identifiers));
        }
    }

    private static void attachItemUse(RustApiBridge api, Player player) {
        int id = player.getEntityId();
        doAnswer(call -> api.playerState(id, RustApiBridge.PlayerState.USE_HAND) != 0).when(player).hasActiveItem();
        doAnswer(call -> api.playerState(id, RustApiBridge.PlayerState.USE_HAND) == 2
            ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND).when(player).getActiveItemHand();
        doAnswer(call -> {
            int hand = api.playerState(id, RustApiBridge.PlayerState.USE_HAND);
            if (hand == 0) return org.bukkit.inventory.ItemStack.empty();
            var item = hand == 2 ? player.getInventory().getItemInOffHand() : player.getInventory().getItemInMainHand();
            return item == null ? org.bukkit.inventory.ItemStack.empty() : item.clone();
        }).when(player).getActiveItem();
        doAnswer(call -> {
            EquipmentSlot slot = call.getArgument(0);
            if (slot != EquipmentSlot.HAND && slot != EquipmentSlot.OFF_HAND)
                throw new IllegalArgumentException("A hand slot is required");
            api.checkPlayerOwner(id);
            if (player.hasActiveItem() || player.isDead() || player.getGameMode() == org.bukkit.GameMode.SPECTATOR)
                return null;
            boolean off = slot == EquipmentSlot.OFF_HAND;
            var held = off ? player.getInventory().getItemInOffHand() : player.getInventory().getItemInMainHand();
            if (held == null || held.isEmpty() || player.hasCooldown(held)) return null;
            var field = held.getType() == Material.SHIELD
                ? (off ? RustApiBridge.PlayerState.SHIELD_OFF : RustApiBridge.PlayerState.SHIELD_MAIN)
                : (off ? RustApiBridge.PlayerState.USE_OFF : RustApiBridge.PlayerState.USE_MAIN);
            return api.editPlayerState(id, field, held.getMaxItemUseDuration(player));
        }).when(player).startUsingItem(nullable(EquipmentSlot.class));
        doAnswer(call -> api.editPlayerState(id, RustApiBridge.PlayerState.END_USE, 0)).when(player).clearActiveItem();
        doAnswer(call -> api.editPlayerState(id, RustApiBridge.PlayerState.END_USE, 1)).when(player).completeUsingActiveItem();
        doAnswer(call -> api.playerState(id, RustApiBridge.PlayerState.USE_REMAINING)).when(player).getActiveItemRemainingTime();
        doAnswer(call -> api.playerState(id, RustApiBridge.PlayerState.USE_ELAPSED)).when(player).getActiveItemUsedTime();
        doAnswer(call -> {
            int ticks = call.getArgument(0);
            if (ticks < 0) throw new IllegalArgumentException("Ticks must be non-negative");
            return api.editPlayerState(id, RustApiBridge.PlayerState.USE_REMAINING, ticks);
        }).when(player).setActiveItemRemainingTime(anyInt());
        doAnswer(call -> player.getActiveItemRemainingTime()).when(player).getItemInUseTicks();
        doAnswer(call -> { player.setActiveItemRemainingTime(call.getArgument(0)); return null; })
            .when(player).setItemInUseTicks(anyInt());
        doCallRealMethod().when(player).isHandRaised();
        doCallRealMethod().when(player).getHandRaised();
        doCallRealMethod().when(player).getHandRaisedTime();
        doCallRealMethod().when(player).getItemUseRemainingTime();
        doAnswer(call -> api.playerState(id, RustApiBridge.PlayerState.BLOCKING) != 0).when(player).isBlocking();
    }

    private static void attachSleep(LiveHost host, Player player) {
        int id = player.getEntityId();
        var api = host.api;
        doAnswer(call -> api.playerState(id, RustApiBridge.PlayerState.SLEEPING) != 0).when(player).isSleeping();
        doAnswer(call -> api.playerState(id, RustApiBridge.PlayerState.SLEEP_TICKS)).when(player).getSleepTicks();
        doAnswer(call -> api.playerState(id, RustApiBridge.PlayerState.SLEEP_IGNORED) != 0).when(player).isSleepingIgnored();
        doAnswer(call -> api.editPlayerState(id, RustApiBridge.PlayerState.SLEEP_IGNORED,
            call.<Boolean>getArgument(0) ? 1 : 0)).when(player).setSleepingIgnored(anyBoolean());
        doAnswer(call -> {
            if (!player.isSleeping()) throw new IllegalStateException("Not sleeping");
            return new Location(player.getWorld(), api.playerState(id, RustApiBridge.PlayerState.BED_X),
                api.playerState(id, RustApiBridge.PlayerState.BED_Y), api.playerState(id, RustApiBridge.PlayerState.BED_Z));
        }).when(player).getBedLocation();
        doAnswer(call -> {
            api.checkPlayerOwner(id);
            if (!player.isSleeping()) throw new IllegalStateException("Cannot wakeup if not sleeping");
            var leave = new org.bukkit.event.player.PlayerBedLeaveEvent(player,
                player.getBedLocation().getBlock(), call.getArgument(0));
            host.manager.callEvent(leave);
            if (leave.isCancelled() || !player.isSleeping()) return null;
            return api.editPlayerState(id, RustApiBridge.PlayerState.WAKE, leave.shouldSetSpawnLocation() ? 1 : 0);
        }).when(player).wakeup(anyBoolean());
        doAnswer(call -> {
            Location at = call.getArgument(0);
            if (at == null || at.getWorld() == null || at.getWorld() != player.getWorld())
                throw new IllegalArgumentException("Sleep location must be in the player's world");
            at.checkFinite();
            api.checkPlayerOwner(id);
            boolean force = call.getArgument(1);
            var world = at.getWorld();
            if (!host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
                throw new IllegalStateException("Bed belongs to a different region");
            if (player.isDead() || player.isSleeping() || player.getGameMode() == org.bukkit.GameMode.SPECTATOR)
                return false;
            var block = at.getBlock();
            if (!(block.getBlockData() instanceof org.bukkit.block.data.type.Bed bed) || bed.isOccupied()) return false;
            var head = bed.getPart() == org.bukkit.block.data.type.Bed.Part.HEAD ? block : block.getRelative(bed.getFacing());
            var foot = head.getRelative(bed.getFacing().getOppositeFace());
            if (!host.owns(world, head.getX() >> 4, head.getZ() >> 4)
                || !host.owns(world, foot.getX() >> 4, foot.getZ() >> 4))
                throw new IllegalStateException("Bed belongs to a different region");
            if (head.getType() != foot.getType() || !(head.getBlockData() instanceof org.bukkit.block.data.type.Bed top)
                || top.isOccupied() || top.getPart() != org.bukkit.block.data.type.Bed.Part.HEAD
                || !(foot.getBlockData() instanceof org.bukkit.block.data.type.Bed bottom)
                || bottom.getPart() != org.bukkit.block.data.type.Bed.Part.FOOT || top.getFacing() != bottom.getFacing())
                return false;
            // Expose cancellation before returning from sleep(), while the player is still awake.
            boolean dark = force || !world.isDayTime() || world.isThundering();
            int problem = 0;
            if (!force) {
                if (world.getEnvironment() != org.bukkit.World.Environment.NORMAL) problem = 11;
                else if (!nearBed(player.getLocation(), head) && !nearBed(player.getLocation(), foot)) problem = 1;
                else if (head.getRelative(0, 1, 0).getType().isOccluding()
                    || foot.getRelative(0, 1, 0).getType().isOccluding()) problem = 2;
                else if (!dark) problem = 3;
                else if (player.getGameMode() != org.bukkit.GameMode.CREATIVE
                    && api.bedThreat(id, host.worlds.index(world), head.getX(), head.getY(), head.getZ())) problem = 4;
            }
            var input = java.nio.ByteBuffer.allocate(BedEvents.LENGTH)
                .putInt(head.getX()).putInt(head.getY()).putInt(head.getZ())
                .put((byte) problem).put((byte) (dark ? 1 : 0));
            String decision = BedEvents.dispatch(host, player, input.array(), BedEvents.LENGTH);
            boolean allow = decision.equals("allow");
            if (decision.equals("cancel") || problem != 0 && !allow || player.isSleeping()
                || !head.getBlockData().equals(top) || !foot.getBlockData().equals(bottom)) return false;
            return api.sleep(id, head.getX(), head.getY(), head.getZ(), force || allow);
        }).when(player).sleep(nullable(Location.class), anyBoolean());
    }

    private static boolean nearBed(Location player, org.bukkit.block.Block block) {
        return Math.abs(player.getX() - block.getX() - 0.5) <= 3 && Math.abs(player.getY() - block.getY()) <= 2
            && Math.abs(player.getZ() - block.getZ() - 0.5) <= 3;
    }

    private static void attachHumanMethods(LiveHost host, Player player) {
        var leftShoulder = new AtomicReference<Entity>();
        var rightShoulder = new AtomicReference<Entity>();
        doAnswer(call -> leftShoulder.get()).when(player).getShoulderEntityLeft();
        doAnswer(call -> rightShoulder.get()).when(player).getShoulderEntityRight();
        doAnswer(call -> { leftShoulder.set(call.getArgument(0)); return null; }).when(player).setShoulderEntityLeft(nullable(Entity.class));
        doAnswer(call -> { rightShoulder.set(call.getArgument(0)); return null; }).when(player).setShoulderEntityRight(nullable(Entity.class));
        doAnswer(call -> leftShoulder.getAndSet(null)).when(player).releaseLeftShoulderEntity();
        doAnswer(call -> rightShoulder.getAndSet(null)).when(player).releaseRightShoulderEntity();
        var deathLocation = new AtomicReference<Optional<Location>>();
        var savedDeathLocation = previousAnswer(player, "getLastDeathLocation", null);
        doAnswer(call -> {
            var override = deathLocation.get();
            return override == null ? savedDeathLocation.answer(call) : override.map(Location::clone).orElse(null);
        }).when(player).getLastDeathLocation();
        doAnswer(call -> {
            Location location = call.getArgument(0);
            deathLocation.set(Optional.ofNullable(location).map(Location::clone));
            return null;
        }).when(player).setLastDeathLocation(nullable(Location.class));
        doAnswer(call -> !player.isOnGround() && player.getFallDistance() > 0 && !player.isInWater()
            && !player.isClimbing() && !player.isInsideVehicle()).when(player).canCriticalAttack(nullable(Entity.class));
        doCallRealMethod().when(player).launchProjectile(nullable(Class.class));
        doCallRealMethod().when(player).launchProjectile(nullable(Class.class), nullable(org.bukkit.util.Vector.class));
        doAnswer(call -> entitySource(host, player).launchFromPlayer(player, call.getArgument(0),
            call.getArgument(1), call.getArgument(2)))
            .when(player).launchProjectile(nullable(Class.class), nullable(org.bukkit.util.Vector.class),
                nullable(java.util.function.Consumer.class));
        doCallRealMethod().when(player).fireworkBoost();
        doAnswer(call -> entitySource(host, player).playerFirework(player, call.getArgument(0), true, null, null))
            .when(player).fireworkBoost(nullable(org.bukkit.inventory.ItemStack.class));
        doAnswer(call -> player.getCooledAttackStrength(0.5F)).when(player).getAttackCooldown();
        attachSleep(host, player);
        doAnswer(call -> player.getRespawnLocation()).when(player).getPotentialBedLocation();
        doAnswer(call -> {
            var hook = FishingEvents.current.get();
            if (hook != null && hook.getShooter() == player) return hook.isDead() ? null : hook;
            var world = player.getWorld();
            if (world == null) return null;
            for (var entity : world.getEntities()) {
                if (entity instanceof org.bukkit.entity.FishHook candidate && candidate.getShooter() == player) return candidate;
            }
            return null;
        }).when(player).getFishHook();
        attachItemUse(host.api, player);
        doAnswer(call -> player.isSleeping() && player.getSleepTicks() >= 100).when(player).isDeeplySleeping();
        doReturn(false).when(player).setWindowProperty(nullable(InventoryView.Property.class), anyInt());
        doAnswer(call -> {
            int duration = call.getArgument(0);
            float damage = call.getArgument(1);
            if (duration <= 0 || !Float.isFinite(damage) || damage < 0) {
                throw new IllegalArgumentException("Riptide requires a positive duration and finite, non-negative damage");
            }
            var item = CraftItemStack.asNMSCopy(call.<org.bukkit.inventory.ItemStack>getArgument(2));
            host.api.startRiptide(player.getEntityId(), duration, damage, PlayerInventoryView.stackPayload(item));
            return null;
        }).when(player).startRiptideAttack(anyInt(), anyFloat(), nullable(org.bukkit.inventory.ItemStack.class));
        if (host.commands == null) new PluginMenus(host, MemorySegment.NULL).attach(player);
    }

    // Preserve the installed live getter until a plugin supplies an override.
    private static org.mockito.stubbing.Answer<?> previousAnswer(Player player, String name, Object fallback) {
        org.mockito.stubbing.Answer<?> answer = call -> fallback;
        for (var stubbing : mockingDetails(player).getStubbings()) {
            var method = stubbing.getInvocation().getMethod();
            if (method.getName().equals(name) && method.getParameterCount() == 0) answer = stubbing;
        }
        return answer;
    }

    private static void attachEntityMethods(LiveHost host, Player player, PlayPackets packets) {
        org.mockito.stubbing.Answer<Object> shared = call ->
            EntityAdapterDefaults.entity(player, call.getMethod().getName(), call.getArguments());
        doAnswer(shared).when(player).getAdditionalAlliedRules();
        doAnswer(shared).when(player).addAdditionalAlliedRule(any(Key.class), any(Predicate.class));
        doAnswer(shared).when(player).removeAdditionalAlliedRule(any(Key.class));
        doAnswer(shared).when(player).removeAdditionalAlliedRule(any(net.kyori.adventure.key.Namespaced.class));
        doAnswer(shared).when(player).createSnapshot();
        doAnswer(shared).when(player).getInvulnerableTime();
        doAnswer(shared).when(player).setInvulnerableTime(anyInt());
        doAnswer(shared).when(player).getVehicle();
        doAnswer(shared).when(player).isInsideVehicle();
        doAnswer(shared).when(player).getPassengers();
        doAnswer(shared).when(player).getPassenger();
        doAnswer(shared).when(player).isEmpty();
        doAnswer(shared).when(player).setPassenger(nullable(Entity.class));
        doAnswer(shared).when(player).addPassenger(nullable(Entity.class));
        doAnswer(shared).when(player).removePassenger(nullable(Entity.class));
        doAnswer(shared).when(player).leaveVehicle();
        doAnswer(shared).when(player).eject();
        doAnswer(shared).when(player).spawnAt(nullable(Location.class), nullable(SpawnReason.class));
        doAnswer(shared).when(player).spawnAt(nullable(Location.class));
        int id = player.getEntityId();
        doAnswer(call -> movementFlag(host, id, 0x02)).when(player).isSneaking();
        doAnswer(call -> movementFlag(host, id, 0x08)).when(player).isSprinting();
        doAnswer(call -> movementFlag(host, id, 0x10)).when(player).isSwimming();
        doAnswer(call -> movementFlag(host, id, 0x80)).when(player).isGliding();
        doAnswer(call -> movementFlag(host, id, 0x100)).when(player).isRiptiding();
        doAnswer(call -> editFlag(host, id, RustApiBridge.PlayerState.SNEAK, call.getArgument(0))).when(player).setSneaking(anyBoolean());
        doAnswer(call -> editFlag(host, id, RustApiBridge.PlayerState.SPRINT, call.getArgument(0))).when(player).setSprinting(anyBoolean());
        doAnswer(call -> editFlag(host, id, RustApiBridge.PlayerState.SWIM, call.getArgument(0))).when(player).setSwimming(anyBoolean());
        doAnswer(call -> editFlag(host, id, RustApiBridge.PlayerState.GLIDE, call.getArgument(0))).when(player).setGliding(anyBoolean());
        doAnswer(call -> editFlag(host, id, RustApiBridge.PlayerState.RIPTIDE, call.getArgument(0))).when(player).setRiptiding(anyBoolean());
        doAnswer(call -> Pose.values()[host.api.playerState(id, RustApiBridge.PlayerState.POSE) & 255]).when(player).getPose();
        doAnswer(call -> {
            var pose = Objects.requireNonNull(call.<Pose>getArgument(0), "pose");
            int flags = call.<Boolean>getArgument(1) ? 256 : 0;
            return host.api.editPlayerState(id, RustApiBridge.PlayerState.POSE, pose.ordinal() | flags);
        }).when(player).setPose(nullable(Pose.class), anyBoolean());
        doCallRealMethod().when(player).setPose(nullable(Pose.class));
        doAnswer(call -> (host.api.playerState(id, RustApiBridge.PlayerState.POSE) & 256) != 0).when(player).hasFixedPose();
        doAnswer(call -> host.api.editPlayerState(id, RustApiBridge.PlayerState.POSE, -1)).when(player).unsetFixedPose();
        doAnswer(call -> setRotation(host, id, call.getArgument(0), call.getArgument(1), 0))
            .when(player).setRotation(anyFloat(), anyFloat());
        doAnswer(call -> {
            Angle yaw = Objects.requireNonNull(call.getArgument(0), "yaw");
            Angle pitch = Objects.requireNonNull(call.getArgument(1), "pitch");
            int flags = (yaw.relative() ? 1 : 0) | (pitch.relative() ? 2 : 0);
            return setRotation(host, id, yaw.degrees(), pitch.degrees(), flags);
        }).when(player).setRotation(nullable(Angle.class), nullable(Angle.class));
        doAnswer(call -> {
            double x = call.getArgument(0), y = call.getArgument(1), z = call.getArgument(2);
            LookAnchor anchor = Objects.requireNonNull(call.getArgument(3), "anchor");
            var at = anchor == LookAnchor.EYES ? player.getEyeLocation() : player.getLocation();
            double dx = x - at.getX(), dy = y - at.getY(), dz = z - at.getZ();
            var delta = new org.bukkit.util.Vector(dx, dy, dz);
            delta.checkFinite();
            float yaw = (float) Math.toDegrees(net.minecraft.util.Mth.atan2(dz, dx)) - 90F;
            float pitch = (float) -Math.toDegrees(net.minecraft.util.Mth.atan2(dy, Math.hypot(dx, dz)));
            setRotation(host, id, yaw, pitch, LOOK_AT_ROTATION);
            return sendIfOnline(packets, player, new ClientboundPlayerLookAtPacket(
                anchor == LookAnchor.EYES ? EntityAnchorArgument.Anchor.EYES : EntityAnchorArgument.Anchor.FEET, x, y, z));
        }).when(player).lookAt(anyDouble(), anyDouble(), anyDouble(), nullable(LookAnchor.class));
        doCallRealMethod().when(player).lookAt(nullable(Position.class), nullable(LookAnchor.class));
        doAnswer(call -> {
            Entity target = Objects.requireNonNull(call.getArgument(0), "target");
            LookAnchor targetAnchor = Objects.requireNonNull(call.getArgument(2), "target anchor");
            var at = targetAnchor == LookAnchor.EYES && target instanceof org.bukkit.entity.LivingEntity living
                ? living.getEyeLocation() : target.getLocation();
            player.lookAt(at.getX(), at.getY(), at.getZ(), call.getArgument(1));
            return null;
        }).when(player).lookAt(nullable(Entity.class), nullable(LookAnchor.class), nullable(LookAnchor.class));
    }

    private static boolean movementFlag(LiveHost host, int id, int mask) {
        return (host.api.playerState(id, RustApiBridge.PlayerState.MOVEMENT_FLAGS) & mask) != 0;
    }

    private static Void editFlag(LiveHost host, int id, RustApiBridge.PlayerState field, boolean value) {
        return host.api.editPlayerState(id, field, value ? 1 : 0);
    }

    private static Void setRotation(LiveHost host, int id, float yaw, float pitch, int flags) {
        if (!Float.isFinite(yaw) || !Float.isFinite(pitch)) throw new IllegalArgumentException("Rotation must be finite");
        return host.api.editLiving(RustApiBridge.PLAYER, id, RustApiBridge.PLAYER_ROTATION, 0,
            Location.normalizeYaw(yaw) + " " + Location.normalizePitch(pitch) + " " + flags);
    }

    private static int encodeOverride(TriState value) {
        if (value == null) throw new IllegalArgumentException("TriState cannot be null");
        return value == TriState.NOT_SET ? -1 : value == TriState.TRUE ? 1 : 0;
    }

    private static TriState decodeOverride(int value) {
        return value < 0 ? TriState.NOT_SET : TriState.byBoolean(value == 1);
    }

    private static void bindPhysics(RustApiBridge api, Player player, int id) {
        doAnswer(call -> Float.intBitsToFloat(api.playerState(id, RustApiBridge.PlayerState.FALL_DISTANCE)))
            .when(player).getFallDistance();
        doAnswer(call -> api.editPlayerState(id, RustApiBridge.PlayerState.FALL_DISTANCE,
            Float.floatToRawIntBits(call.getArgument(0)))).when(player).setFallDistance(anyFloat());
        doAnswer(call -> api.playerState(id, RustApiBridge.PlayerState.GRAVITY) == 1).when(player).hasGravity();
        doAnswer(call -> player.hasGravity() ? player.getDefaultGravity() : 0.0).when(player).getGravity();
        doAnswer(call -> api.editPlayerState(id, RustApiBridge.PlayerState.GRAVITY, call.<Boolean>getArgument(0) ? 1 : 0))
            .when(player).setGravity(anyBoolean());
        doAnswer(call -> api.playerState(id, RustApiBridge.PlayerState.SILENT) == 1).when(player).isSilent();
        doAnswer(call -> api.editPlayerState(id, RustApiBridge.PlayerState.SILENT, call.<Boolean>getArgument(0) ? 1 : 0))
            .when(player).setSilent(anyBoolean());
        doAnswer(call -> api.playerState(id, RustApiBridge.PlayerState.NO_PHYSICS) == 1).when(player).hasNoPhysics();
        doAnswer(call -> api.editPlayerState(id, RustApiBridge.PlayerState.NO_PHYSICS, call.<Boolean>getArgument(0) ? 1 : 0))
            .when(player).setNoPhysics(anyBoolean());
        doAnswer(call -> api.playerState(id, RustApiBridge.PlayerState.PORTAL_COOLDOWN)).when(player).getPortalCooldown();
        doAnswer(call -> api.editPlayerState(id, RustApiBridge.PlayerState.PORTAL_COOLDOWN, call.getArgument(0)))
            .when(player).setPortalCooldown(anyInt());
        doAnswer(call -> api.playerState(id, RustApiBridge.PlayerState.FREEZE_LOCK) == 1).when(player).isFreezeTickingLocked();
        doAnswer(call -> api.editPlayerState(id, RustApiBridge.PlayerState.FREEZE_LOCK, call.<Boolean>getArgument(0) ? 1 : 0))
            .when(player).lockFreezeTicks(anyBoolean());
        doAnswer(call -> decodeOverride(api.playerState(id, RustApiBridge.PlayerState.VISUAL_FIRE))).when(player).getVisualFire();
        doAnswer(call -> player.getVisualFire() == TriState.TRUE).when(player).isVisualFire();
        doAnswer(call -> api.editPlayerState(id, RustApiBridge.PlayerState.VISUAL_FIRE, call.<Boolean>getArgument(0) ? 1 : -1))
            .when(player).setVisualFire(anyBoolean());
        doAnswer(call -> api.editPlayerState(id, RustApiBridge.PlayerState.VISUAL_FIRE, encodeOverride(call.getArgument(0))))
            .when(player).setVisualFire(nullable(TriState.class));
        doAnswer(call -> decodeOverride(api.playerState(id, RustApiBridge.PlayerState.FLYING_FALL_DAMAGE)))
            .when(player).hasFlyingFallDamage();
        doAnswer(call -> api.editPlayerState(id, RustApiBridge.PlayerState.FLYING_FALL_DAMAGE, encodeOverride(call.getArgument(0))))
            .when(player).setFlyingFallDamage(nullable(TriState.class));
    }

    private static boolean breakBlock(LiveHost host, Player player, org.bukkit.block.Block block) {
        if (block == null || block.getWorld() != player.getWorld()) {
            throw new IllegalArgumentException("Block must be in the player's world");
        }
        if (!host.ownsEntity(player) || !host.owns(block.getWorld(), block.getX() >> 4, block.getZ() >> 4)) {
            throw new IllegalStateException("Breaking a block requires the player and block owner");
        }
        var before = block.getBlockData();
        var mode = player.getGameMode();
        if (before.getMaterial().isAir() || mode == org.bukkit.GameMode.SPECTATOR) return false;
        var tool = player.getInventory().getItemInMainHand();
        var event = new org.bukkit.event.block.BlockBreakEvent(block, player);
        host.manager.callEvent(event);
        if (event.isCancelled() || !before.equals(block.getBlockData())) return false;
        if (event.isDropItems() && mode != org.bukkit.GameMode.CREATIVE) return block.breakNaturally(tool);
        block.setType(Material.AIR, false);
        return true;
    }

    static void attachLivingMethods(LiveHost host, Player player, PlayPackets packets) {
        org.mockito.stubbing.Answer<Object> shared = call ->
            EntityAdapterDefaults.living(player, call.getMethod().getName(), call.getArguments());
        var nativeArrows = previousAnswer(player, "getArrowsInBody", 0);
        doAnswer(call -> {
            var arrows = EntityAdapterDefaults.arrowsInBody(player);
            return arrows == null ? nativeArrows.answer(call) : arrows;
        }).when(player).getArrowsInBody();
        doAnswer(shared).when(player).setArrowsInBody(anyInt(), anyBoolean());
        doAnswer(call -> player.getArrowsInBody()).when(player).getArrowsStuck();
        doAnswer(call -> { player.setArrowsInBody(call.getArgument(0), false); return null; }).when(player).setArrowsStuck(anyInt());
        doAnswer(shared).when(player).isLeashed();
        doAnswer(shared).when(player).getLeashHolder();
        doAnswer(shared).when(player).setLeashHolder(nullable(Entity.class));
        int login = player.getEntityId();
        int playerTarget = RustApiBridge.PLAYER;
        var api = host.api;
        doAnswer(call -> api.editLiving(playerTarget, login, RustApiBridge.SAVE, 0, null)).when(player).saveData();
        doAnswer(call -> api.editLiving(playerTarget, login, RustApiBridge.LOAD, 0, null)).when(player).loadData();
        doAnswer(call -> api.livingState(playerTarget, login).flag(0)).when(player).isMarkedInvulnerable();
        doAnswer(call -> player.isMarkedInvulnerable()).when(player).isInvulnerable();
        doAnswer(call -> {
            org.bukkit.damage.DamageSource source = call.getArgument(0);
            return EntityAdapterDefaults.invulnerableTo(player, source)
                && !(source.getCausingEntity() instanceof Player attacker
                    && attacker.getGameMode() == org.bukkit.GameMode.CREATIVE);
        }).when(player).isInvulnerableTo(nullable(org.bukkit.damage.DamageSource.class));
        if (player instanceof CraftPlayer craft) CraftHandles.bindLiving(craft);
        doAnswer(call -> api.editLiving(playerTarget, login, RustApiBridge.INVULNERABLE,
            call.<Boolean>getArgument(0) ? 1 : 0, null)).when(player).setInvulnerable(anyBoolean());
        doAnswer(call -> api.livingState(playerTarget, login).ticks()).when(player).getNoDamageTicks();
        doAnswer(call -> api.editLiving(playerTarget, login, RustApiBridge.IMMUNITY, call.getArgument(0), null))
            .when(player).setNoDamageTicks(anyInt());
        doAnswer(call -> api.livingState(playerTarget, login).maximum()).when(player).getMaximumNoDamageTicks();
        doAnswer(call -> api.editLiving(playerTarget, login, RustApiBridge.MAX_IMMUNITY, call.getArgument(0), null))
            .when(player).setMaximumNoDamageTicks(anyInt());
        doAnswer(call -> api.livingState(playerTarget, login).last()).when(player).getLastDamage();
        doAnswer(call -> api.editAmount(playerTarget, login, RustApiBridge.LAST_DAMAGE, call.getArgument(0)))
            .when(player).setLastDamage(anyDouble());
        doAnswer(call -> api.livingState(playerTarget, login).absorption()).when(player).getAbsorptionAmount();
        doAnswer(call -> {
            double amount = call.getArgument(0);
            if (!Double.isFinite(amount) || amount < 0) throw new IllegalArgumentException("Invalid absorption");
            // Clamp before narrowing to float. The native attribute can impose a lower limit.
            return api.editAmount(playerTarget, login, RustApiBridge.ABSORPTION, Math.min(amount, 2048.0));
        }).when(player).setAbsorptionAmount(anyDouble());
        doAnswer(call -> {
            shared.answer(call);
            player.sendHurtAnimation(call.getArgument(0));
            return null;
        }).when(player).playHurtAnimation(anyFloat());
        doCallRealMethod().when(player).playPickupItemAnimation(nullable(Item.class));
        doAnswer(call -> {
            Item item = Objects.requireNonNull(call.getArgument(0), "item");
            return sendIfOnline(packets, player, new ClientboundTakeItemEntityPacket(
                item.getEntityId(), player.getEntityId(), call.getArgument(1)));
        }).when(player).playPickupItemAnimation(nullable(Item.class), anyInt());
        doAnswer(shared).when(player).swingHand(nullable(EquipmentSlot.class));
        // CommandBridge owns both hand bindings, including observer delivery.
        doAnswer(call -> {
            EquipmentSlot slot = call.getArgument(0);
            io.papermc.paper.datacomponent.item.SwingAnimation animation = call.getArgument(1);
            if (slot != EquipmentSlot.HAND && slot != EquipmentSlot.OFF_HAND) {
                throw new IllegalArgumentException("Expected a hand");
            }
            boolean off = slot == EquipmentSlot.OFF_HAND;
            var field = switch (animation.type()) {
                case NONE -> off ? RustApiBridge.PlayerState.OFF_NONE : RustApiBridge.PlayerState.MAIN_NONE;
                case WHACK -> off ? RustApiBridge.PlayerState.OFF_WHACK : RustApiBridge.PlayerState.MAIN_WHACK;
                case STAB -> off ? RustApiBridge.PlayerState.OFF_STAB : RustApiBridge.PlayerState.MAIN_STAB;
            };
            return host.api.editPlayerState(player.getEntityId(), field, animation.duration());
        }).when(player).swingHand(nullable(EquipmentSlot.class), nullable(io.papermc.paper.datacomponent.item.SwingAnimation.class));
        doAnswer(shared).when(player).getTargetEntity(anyInt(), anyBoolean());
        doCallRealMethod().when(player).getTargetEntity(anyInt());
        doAnswer(shared).when(player).getTargetEntityInfo(anyInt(), anyBoolean());
        doCallRealMethod().when(player).getTargetEntityInfo(anyInt());
        doAnswer(shared).when(player).rayTraceEntities(anyInt(), anyBoolean());
        doCallRealMethod().when(player).rayTraceEntities(anyInt());
        doAnswer(shared).when(player).rayTraceBlocks(anyDouble(), nullable(org.bukkit.FluidCollisionMode.class));
        doCallRealMethod().when(player).rayTraceBlocks(anyDouble());
        doAnswer(shared).when(player).getTargetBlockExact(anyInt(), nullable(org.bukkit.FluidCollisionMode.class));
        doCallRealMethod().when(player).getTargetBlockExact(anyInt());
        doAnswer(shared).when(player).getTargetBlockInfo(anyInt(),
            nullable(com.destroystokyo.paper.block.TargetBlockInfo.FluidMode.class));
        doCallRealMethod().when(player).getTargetBlockInfo(anyInt());
        doAnswer(shared).when(player).getTargetBlockFace(anyInt(), nullable(org.bukkit.FluidCollisionMode.class));
        doAnswer(shared).when(player).getTargetBlockFace(anyInt(),
            nullable(com.destroystokyo.paper.block.TargetBlockInfo.FluidMode.class));
        doCallRealMethod().when(player).getTargetBlockFace(anyInt());
        doAnswer(shared).when(player).getLastTwoTargetBlocks(nullable(java.util.Set.class), anyInt());
        doAnswer(shared).when(player).getMemory(any(org.bukkit.entity.memory.MemoryKey.class));
        doAnswer(shared).when(player).setMemory(any(org.bukkit.entity.memory.MemoryKey.class), nullable(Object.class));
        doAnswer(shared).when(player).getForwardsMovement();
        doAnswer(shared).when(player).getSidewaysMovement();
        doAnswer(shared).when(player).getUpwardsMovement();
        doAnswer(shared).when(player).getBodyYaw();
        doAnswer(shared).when(player).setBodyYaw(anyFloat());
        doAnswer(shared).when(player).getHurtDirection();
        doAnswer(shared).when(player).getNoActionTicks();
        doAnswer(shared).when(player).setNoActionTicks(anyInt());
        doAnswer(shared).when(player).getShieldBlockingDelay();
        doAnswer(shared).when(player).setShieldBlockingDelay(anyInt());
        doAnswer(shared).when(player).getArrowCooldown();
        doAnswer(shared).when(player).setArrowCooldown(anyInt());
        doCallRealMethod().when(player).getNextArrowRemoval();
        doAnswer(shared).when(player).getBeeStingerCooldown();
        doAnswer(shared).when(player).setBeeStingerCooldown(anyInt());
        doCallRealMethod().when(player).getNextBeeStingerRemoval();
        doAnswer(shared).when(player).getCombatTracker();
        doAnswer(shared).when(player).getWaypointStyle();
        doAnswer(shared).when(player).setWaypointStyle(nullable(net.kyori.adventure.key.Key.class));
        doAnswer(shared).when(player).getWaypointColor();
        doAnswer(shared).when(player).setWaypointColor(nullable(org.bukkit.Color.class));
        doAnswer(shared).when(player).isClimbing();
        doAnswer(shared).when(player).isJumping();
        doAnswer(shared).when(player).setJumping(anyBoolean());
        doAnswer(shared).when(player).canBreatheUnderwater();
        doAnswer(shared).when(player).canUseEquipmentSlot(any(EquipmentSlot.class));
        doAnswer(shared).when(player).getDeathSound();
        doAnswer(shared).when(player).getHurtSound();
        doAnswer(shared).when(player).getHurtSound(nullable(org.bukkit.damage.DamageSource.class));
        doAnswer(shared).when(player).getEatingSound(any(org.bukkit.inventory.ItemStack.class));
        doAnswer(shared).when(player).getDrinkingSound(any(org.bukkit.inventory.ItemStack.class));
        doAnswer(shared).when(player).getFallDamageSound(anyInt());
        doAnswer(shared).when(player).getFallDamageSoundBig();
        doAnswer(shared).when(player).getFallDamageSoundSmall();
        doAnswer(shared).when(player).getSoundVolume();
        doAnswer(shared).when(player).getSoundPitch();
        doAnswer(shared).when(player).damageItemStack(any(org.bukkit.inventory.ItemStack.class), anyInt());
        doAnswer(shared).when(player).damageItemStack(any(EquipmentSlot.class), anyInt());
        doAnswer(call -> {
            Entity target = call.getArgument(0);
            if (target == null) throw new IllegalArgumentException("target == null");
            if (target == player || target.getWorld() != player.getWorld()) return null;
            return api.editPlayerState(login, RustApiBridge.PlayerState.ATTACK_TARGET, target.getEntityId());
        }).when(player).attack(nullable(Entity.class));
        doAnswer(shared).when(player).knockback(anyDouble(), anyDouble(), anyDouble());
        doAnswer(call -> {
            broadcastSlotBreak(packets, player, call.getArgument(0), player.getWorld().getPlayers());
            return null;
        }).when(player).broadcastSlotBreak(any(EquipmentSlot.class));
        doAnswer(call -> {
            broadcastSlotBreak(packets, player, call.getArgument(0), call.getArgument(1));
            return null;
        }).when(player).broadcastSlotBreak(any(EquipmentSlot.class), anyCollection());
    }

    private static void broadcastSlotBreak(PlayPackets packets, Player player, EquipmentSlot slot, Collection<Player> viewers) {
        if (viewers.isEmpty() || !(player instanceof org.bukkit.craftbukkit.entity.CraftPlayer craft)) return;
        byte type = net.minecraft.world.entity.LivingEntity.entityEventForEquipmentBreak(
            org.bukkit.craftbukkit.CraftEquipmentSlot.getNMS(slot));
        var packet = new net.minecraft.network.protocol.game.ClientboundEntityEventPacket(craft.getHandle(), type);
        for (var viewer : viewers) packets.send(viewer.getEntityId(), packet);
    }

    private static Object sendCompletions(PlayPackets packets, Player player, Action action, Collection<String> entries) {
        if (player.isOnline()) {
            packets.send(player.getEntityId(), new ClientboundCustomChatCompletionsPacket(action, List.copyOf(entries)));
        }
        return null;
    }

    static final class PlayPackets {
        private final MethodHandle send;

        PlayPackets(SymbolLookup symbols) {
            send = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_virtual_packet"),
                FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS, JAVA_INT));
        }

        boolean send(int player, Packet<? super ClientGamePacketListener> packet) {
            return sendEncoded(player, List.of(packet), false);
        }

        boolean sendBundle(int player, List<Packet<? super ClientGamePacketListener>> packets) {
            return sendEncoded(player, packets, true);
        }

        private boolean sendEncoded(int player, List<Packet<? super ClientGamePacketListener>> packets, boolean bundle) {
            var registry = org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry();
            var codec = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(registry)).codec();
            var output = new RegistryFriendlyByteBuf(Unpooled.buffer(), registry);
            var encoded = bundle ? new RegistryFriendlyByteBuf(Unpooled.buffer(), registry) : output;
            try (var arena = Arena.ofConfined()) {
                // The bridge expands this length-delimited delivery between two bundle delimiters.
                if (bundle) output.writeVarInt(0);
                for (var packet : packets) {
                    encoded.clear();
                    codec.encode(encoded, packet);
                    if (bundle) {
                        output.writeVarInt(encoded.readableBytes());
                        output.writeBytes(encoded);
                    }
                }
                int size = output.readableBytes();
                byte[] bytes = new byte[size];
                output.readBytes(bytes);
                return (int) send.invokeExact(player, arena.allocateFrom(JAVA_BYTE, bytes), size) == 1;
            } catch (RuntimeException | Error failure) {
                throw failure;
            } catch (Throwable failure) {
                throw new IllegalStateException("Could not send play packet", failure);
            } finally {
                if (bundle) encoded.release();
                output.release();
            }
        }
    }

    @Override int onEdit(long nameHi, long nameLo, long uuidHi, long uuidLo,
                         int x, int y, int z, int old, int next,
                         int ax, int ay, int az, int hand, int item, int count) {
        if (owns(98, 2)) throw new AssertionError("Unexpected live region owner");
        var name = playerName(nameHi, nameLo);
        var player = actor(name, new UUID(uuidHi, uuidLo));
        var pos = new BlockPos(x, y, z);
        var against = new BlockPos(ax, ay, az);
        boolean breaking = hand == -1;
        if (!(breaking ? LiveClient.TARGET : LiveClient.PLACED).equals(pos)
            || (!breaking && !against.equals(pos.below()))) {
            throw new AssertionError("Unexpected live block coordinates");
        }
        var target = blocks.world.getBlockAt(x, y, z);
        var preview = (CraftBlockData) target.getBlockData();
        if (Block.getId(preview.getState()) != (breaking ? old : next)) {
            throw new AssertionError("Incorrect placement preview");
        }
        boolean leaked = CompletableFuture.supplyAsync(() -> {
            if (owns(x >> 4, z >> 4)) return true;
            try {
                target.getType();
                return true;
            } catch (IllegalStateException expected) {
                return false;
            }
        }).join();
        if (leaked) throw new AssertionError("Live block escaped its owner");
        var held = breaking ? null : new ItemStack(BuiltInRegistries.ITEM.byId(item), count);
        var slot = hand == 1 ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND;
        return BlockEvents.dispatch(manager, blocks.world, player, pos, Block.stateById(old), against, held, slot);
    }

    void exercise(JavaPlugin plugin) throws Throwable {
        this.plugin = plugin;
        permissions = new PermissibleBase(null);
        try {
            runSession();
            runSession();
        } finally {
            permissions.clearPermissions();
        }
        String owner = "owner " + UUIDUtil.createOfflinePlayerUUID(LiveClient.PLAYER) + " true";
        var expected = List.of(
            "break low GRASS_BLOCK false", owner, "break monitor true true 0",
            "place low AIR GRASS_BLOCK GLASS GLASS OFF_HAND false", "held PluginPlayer 3", "place monitor true true",
            "place low AIR GRASS_BLOCK DIRT DIRT HAND true", "held PluginPlayer 4",
            "place high DIRT true", "place monitor false false",
            "place low AIR GRASS_BLOCK STONE STONE HAND true", "held PluginPlayer 5",
            "place high STONE true", "place monitor false true",
            "break low GRASS_BLOCK true", owner, "break high", "break monitor false false 3");
        var trace = plugin.getClass().getMethod("snapshot").invoke(plugin);
        if (!expected.equals(trace)) throw new AssertionError("Live plugin trace " + trace);
        System.out.println("Live plugin trace " + trace);
    }

    void verifyRetired(JavaPlugin plugin) throws Throwable {
        if (plugin.isEnabled() || !HandlerList.getRegisteredListeners(plugin).isEmpty()
            || plugin.getResource("plugin.yml") != null) {
            throw new AssertionError("Live plugin was not disabled");
        }
        blocks.verifyRetired();
    }
}
