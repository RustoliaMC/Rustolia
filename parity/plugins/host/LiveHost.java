import com.destroystokyo.paper.ClientOption;
import com.destroystokyo.paper.profile.CraftPlayerProfile;
import com.destroystokyo.paper.event.player.PlayerJumpEvent;
import io.papermc.paper.event.packet.ClientTickEndEvent;
import io.papermc.paper.event.player.PlayerArmSwingEvent;
import io.papermc.paper.event.player.PlayerClientLoadedWorldEvent;
import io.papermc.paper.event.player.PlayerTrackEntityEvent;
import io.papermc.paper.event.player.PlayerUntrackEntityEvent;
import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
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
import java.nio.file.Path;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicReference;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import org.bukkit.World;
import org.bukkit.entity.Player;
import org.bukkit.event.HandlerList;
import org.bukkit.event.block.BlockFromToEvent;
import org.bukkit.event.block.BlockRedstoneEvent;
import org.bukkit.event.block.FluidLevelChangeEvent;
import org.bukkit.event.block.MoistureChangeEvent;
import org.bukkit.event.entity.EntityAirChangeEvent;
import org.bukkit.event.entity.EntityKnockbackEvent;
import org.bukkit.event.entity.EntityPoseChangeEvent;
import org.bukkit.event.entity.EntityRemoveEvent;
import org.bukkit.event.entity.EntityToggleSwimEvent;
import org.bukkit.event.entity.FoodLevelChangeEvent;
import org.bukkit.event.entity.ItemDespawnEvent;
import org.bukkit.event.entity.ItemMergeEvent;
import org.bukkit.event.entity.ItemSpawnEvent;
import org.bukkit.event.inventory.InventoryMoveItemEvent;
import org.bukkit.event.inventory.InventoryPickupItemEvent;
import org.bukkit.event.player.AsyncPlayerPreLoginEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerLoginEvent;
import org.bukkit.event.player.PlayerQuitEvent;
import org.bukkit.event.player.PlayerMoveEvent;
import org.bukkit.event.player.PlayerStatisticIncrementEvent;
import org.bukkit.event.vehicle.VehicleBlockCollisionEvent;
import org.bukkit.event.world.ChunkLoadEvent;
import org.bukkit.event.world.ChunkUnloadEvent;
import org.bukkit.event.world.EntitiesLoadEvent;
import org.bukkit.event.world.EntitiesUnloadEvent;

import static java.lang.foreign.ValueLayout.*;

/** Shared synchronous FFM session for the fixture and opt-in local host.
 * Joining Rust workers before the arena closes is part of the ABI. */
abstract class LiveHost {
    final java.util.concurrent.atomic.AtomicLong nextRecipePredicate = new java.util.concurrent.atomic.AtomicLong();
    final java.util.concurrent.ConcurrentMap<Long, org.bukkit.inventory.RecipeChoice.PredicateChoice> recipePredicates =
        new java.util.concurrent.ConcurrentHashMap<>();

    // Array indices are the ABI bit positions in parity/jvm/src/live/event_mask.rs.
    // PlayerMoveEvent has its own HandlerList. Transfer callbacks use separate actions.
    @SuppressWarnings("removal") // The bridge also delivers the legacy Bukkit knockback event.
    private static final HandlerList[][] EVENT_HANDLERS = {
        {ClientTickEndEvent.getHandlerList()},             // 0
        {PlayerMoveEvent.getHandlerList()},                // 1
        {PlayerTrackEntityEvent.getHandlerList()},         // 2
        {PlayerUntrackEntityEvent.getHandlerList()},       // 3
        {PlayerStatisticIncrementEvent.getHandlerList()},  // 4
        {EntityPoseChangeEvent.getHandlerList()},          // 5
        {EntityAirChangeEvent.getHandlerList()},           // 6
        {EntityRemoveEvent.getHandlerList(),
            com.destroystokyo.paper.event.entity.EntityRemoveFromWorldEvent.getHandlerList()}, // 7
        {EntityToggleSwimEvent.getHandlerList()},          // 8
        // Both by-entity variants inherit their respective base handler list.
        {EntityKnockbackEvent.getHandlerList(),
            io.papermc.paper.event.entity.EntityKnockbackEvent.getHandlerList()}, // 9
        {BlockFromToEvent.getHandlerList()},               // 10
        {FluidLevelChangeEvent.getHandlerList()},          // 11
        {MoistureChangeEvent.getHandlerList()},            // 12
        {ItemSpawnEvent.getHandlerList()},                 // 13
        {ItemDespawnEvent.getHandlerList()},               // 14
        {ItemMergeEvent.getHandlerList()},                 // 15
        {InventoryMoveItemEvent.getHandlerList()},         // 16
        {InventoryPickupItemEvent.getHandlerList()},       // 17
        {ChunkLoadEvent.getHandlerList(), EntitiesLoadEvent.getHandlerList()},      // 18
        {ChunkUnloadEvent.getHandlerList(), EntitiesUnloadEvent.getHandlerList()},  // 19
        {PlayerJumpEvent.getHandlerList()},                // 20
        {PlayerArmSwingEvent.getHandlerList()},            // 21, shared with PlayerAnimationEvent
        {VehicleBlockCollisionEvent.getHandlerList()},    // 22
        {FoodLevelChangeEvent.getHandlerList()},           // 23
        {org.bukkit.event.world.ChunkPopulateEvent.getHandlerList()}, // 24
        {io.papermc.paper.event.entity.EntityMoveEvent.getHandlerList()}, // 25
        {com.destroystokyo.paper.event.entity.EntityJumpEvent.getHandlerList()}, // 26
        {io.papermc.paper.event.entity.EntityDamageItemEvent.getHandlerList()}, // 27
    };

    private final MethodHandle setEventMask;
    private long publishedEventMask = -1L;
    private final Thread host = Thread.currentThread();
    private final ThreadLocal<Boolean> inEvent = new ThreadLocal<>();
    final PaperPluginManagerImpl manager;
    final AtomicReference<Throwable> failure = new AtomicReference<>();
    private final MethodHandle run, callbackWorld, status, healthJson, consoleCommand;
    final MethodHandle breakRewards;
    private final MemorySegment client, edit, tasks, lifecycle, finish, buckets, signals, loginEvents;
    private final MethodHandle installLogin, loginWord;
    private final ComponentWriter loginKick;
    final SymbolLookup symbols;
    final RustApiBridge api;
    final LiveAdvancements advancements;
    final EntityTypeConversion entityTypes;
    final RustScheduler scheduler;
    final RustWorld blocks;
    final MountedWorlds worlds;
    final CommandBridge commands;
    final org.bukkit.plugin.Plugin consoleOwner = org.mockito.Mockito.mock(org.bukkit.plugin.Plugin.class,
        org.mockito.Mockito.withSettings().stubOnly());
    private final MemorySegment commandEvents;
    private final MethodHandle baseCommand, commandRead, commandWrite;
    private final ConcurrentHashMap<Integer, World> respawnOrigins = new ConcurrentHashMap<>();

    LiveHost(Arena arena, Path library, PaperPluginManagerImpl manager, org.bukkit.command.SimpleCommandMap map)
            throws ReflectiveOperationException {
        this.manager = manager;
        org.mockito.Mockito.doReturn(true).when(consoleOwner).isEnabled();
        org.mockito.Mockito.doReturn("Rustolia").when(consoleOwner).getName();
        org.mockito.Mockito.doReturn(java.util.logging.Logger.getLogger("Rustolia")).when(consoleOwner).getLogger();
        var linker = Linker.nativeLinker();
        symbols = SymbolLookup.libraryLookup(library, arena);
        setEventMask = symbols.find("rustolia_live_set_event_mask")
            .map(symbol -> linker.downcallHandle(symbol, FunctionDescriptor.of(JAVA_INT, JAVA_LONG)))
            .orElse(null);
        api = new RustApiBridge(symbols);
        advancements = new LiveAdvancements(api);
        entityTypes = new EntityTypeConversion(api);
        status = linker.downcallHandle(symbols.findOrThrow("rustolia_live_status"),
            FunctionDescriptor.of(JAVA_INT, ADDRESS, JAVA_INT));
        healthJson = symbols.find("rustolia_live_health_json")
            .map(symbol -> linker.downcallHandle(symbol, FunctionDescriptor.of(JAVA_INT, ADDRESS, JAVA_INT)))
            .orElse(null);
        consoleCommand = linker.downcallHandle(symbols.findOrThrow("rustolia_live_console_command"),
            FunctionDescriptor.of(JAVA_INT, ADDRESS, JAVA_INT, ADDRESS, JAVA_INT));
        callbackWorld = linker.downcallHandle(symbols.findOrThrow("rustolia_live_callback_dimension"),
            FunctionDescriptor.of(JAVA_INT));
        breakRewards = linker.downcallHandle(symbols.findOrThrow("rustolia_live_break_rewards"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
        scheduler = RustScheduler.live(arena, symbols, api);
        blocks = scheduler.blocks;
        worlds = scheduler.worlds;
        if (map != null) worlds.bindRules(new RuleBridge(this, symbols, arena));
        commands = map == null ? null : new CommandBridge(this, map, symbols, arena);
        if (commands != null) commands.bind(org.bukkit.Bukkit.getServer());
        tasks = scheduler.liveTasks();
        run = linker.downcallHandle(symbols.findOrThrow("rustolia_live_run_debug"),
            FunctionDescriptor.of(JAVA_INT, ADDRESS, ADDRESS, ADDRESS, ADDRESS, ADDRESS, ADDRESS, ADDRESS, ADDRESS,
                ADDRESS, ADDRESS, JAVA_INT));
        var play = FunctionDescriptor.of(JAVA_INT, JAVA_INT);
        var event = FunctionDescriptor.of(JAVA_INT,
            JAVA_LONG, JAVA_LONG, JAVA_LONG, JAVA_LONG, // ASCII profile name, UUID
            JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, // position, old and new block IDs
            JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT); // support, hand, item ID and count
        var player = FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_LONG, JAVA_LONG, JAVA_LONG,
            JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT);
        var bucket = FunctionDescriptor.of(JAVA_LONG, JAVA_INT, // player
            JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, // changed and clicked blocks
            JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT); // face, hand, held and result item IDs
        var stopped = FunctionDescriptor.of(JAVA_INT);
        var lookup = MethodHandles.lookup();
        var commandType = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT);
        baseCommand = commands == null ? null : linker.downcallHandle(commands.callback, commandType);
        commandRead = commands == null ? null : linker.downcallHandle(symbols.findOrThrow("rustolia_command_read"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT));
        commandWrite = commands == null ? null : linker.downcallHandle(symbols.findOrThrow("rustolia_command_write"),
            FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_INT));
        commandEvents = commands == null ? MemorySegment.NULL : linker.upcallStub(
            lookup.findVirtual(LiveHost.class, "commandEvent", commandType.toMethodType()).bindTo(this), commandType, arena);
        finish = linker.upcallStub(lookup.findVirtual(LiveHost.class, "finishSession", stopped.toMethodType()).bindTo(this),
            stopped, arena);
        lifecycle = linker.upcallStub(lookup.findVirtual(LiveHost.class, "player", player.toMethodType()).bindTo(this),
            player, arena);
        var login = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT);
        loginEvents = linker.upcallStub(lookup.findVirtual(LiveHost.class, "login", login.toMethodType()).bindTo(this),
            login, arena);
        installLogin = linker.downcallHandle(symbols.findOrThrow("rustolia_live_login_events"),
            FunctionDescriptor.of(JAVA_INT, ADDRESS));
        loginWord = linker.downcallHandle(symbols.findOrThrow("rustolia_live_login_word"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT));
        loginKick = new ComponentWriter(symbols, "rustolia_live_login_kick", 256 * 1024);
        client = linker.upcallStub(lookup.findVirtual(LiveHost.class, "visit", play.toMethodType()).bindTo(this),
            play, arena);
        edit = linker.upcallStub(lookup.findVirtual(LiveHost.class, "dispatch", event.toMethodType()).bindTo(this),
            event, arena);
        buckets = map == null ? MemorySegment.NULL : linker.upcallStub(
            lookup.findVirtual(LiveHost.class, "bucket", bucket.toMethodType()).bindTo(this), bucket, arena);
        var signal = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT);
        signals = map == null ? MemorySegment.NULL : linker.upcallStub(
            lookup.findVirtual(LiveHost.class, "signal", signal.toMethodType()).bindTo(this), signal, arena);
    }

    final String runNativeConsoleCommand(String line) {
        try (var arena = Arena.ofConfined()) {
            var bytes = line.getBytes(StandardCharsets.UTF_8);
            var input = arena.allocateFrom(JAVA_BYTE, bytes);
            int capacity = 1024 * 1024;
            var output = arena.allocate(capacity);
            int length = (int) consoleCommand.invokeExact(input, bytes.length, output, capacity);
            if (length == -2) return null;
            if (length < 0 || length > capacity) return "Rustolia console unavailable";
            return new String(output.asSlice(0, length).toArray(JAVA_BYTE), StandardCharsets.UTF_8);
        } catch (Throwable error) {
            throw new IllegalStateException("Could not execute Rustolia console command", error);
        }
    }

    final String liveStatus() {
        try (var arena = Arena.ofConfined()) {
            int capacity = 64 * 1024;
            var buffer = arena.allocate(capacity);
            int length = (int) status.invokeExact(buffer, capacity);
            if (length < 0 || length > capacity) return "Rustolia status unavailable";
            return new String(buffer.asSlice(0, length).toArray(JAVA_BYTE), StandardCharsets.UTF_8);
        } catch (Throwable error) {
            throw new IllegalStateException("Could not read Rustolia status", error);
        }
    }

    final String liveHealthJson() {
        if (healthJson == null) return null;
        try (var arena = Arena.ofConfined()) {
            int capacity = 256 * 1024;
            var buffer = arena.allocate(capacity);
            int length = (int) healthJson.invokeExact(buffer, capacity);
            if (length <= 0 || length > capacity) return null;
            return new String(buffer.asSlice(0, length).toArray(JAVA_BYTE), StandardCharsets.UTF_8);
        } catch (Throwable error) {
            throw new IllegalStateException("Could not read Rustolia health snapshot", error);
        }
    }

    /** Collect a native byte response consisting of aligned, big-endian words. */
    static long[] readWords(MethodHandle operation, int selector) throws Throwable {
        try (var scope = Arena.ofConfined()) {
            var result = new WordResponse();
            var signature = FunctionDescriptor.ofVoid(JAVA_INT, JAVA_INT, JAVA_LONG);
            var receive = MethodHandles.lookup().findVirtual(WordResponse.class, "receive", signature.toMethodType());
            var callback = Linker.nativeLinker().upcallStub(receive.bindTo(result), signature, scope);
            int length = (int) operation.invokeExact(selector, callback);
            if (result.failure != null) throw result.failure;
            if (length < 0 || length != result.words.length * Long.BYTES) {
                throw new IllegalStateException("Invalid Rust byte response");
            }
            return result.words;
        }
    }

    private static final class WordResponse {
        long[] words = {};
        Throwable failure;

        void receive(int length, int offset, long word) {
            if (failure != null) return;
            try {
                if (offset == 0) words = new long[length / Long.BYTES];
                words[offset / Long.BYTES] = word;
            } catch (Throwable error) {
                failure = error;
            }
        }
    }

    // Save the enclosing callback state for reentrant calls. An explicit false
    // keeps a connection callback asynchronous even inside another scope.
    final Boolean enterEvent(boolean synchronous) {
        var previous = inEvent.get();
        inEvent.set(synchronous);
        return previous;
    }

    final void leaveEvent(Boolean previous) {
        if (previous == null) inEvent.remove();
        else inEvent.set(previous);
    }

    boolean isPrimaryThread() {
        var synchronous = inEvent.get();
        if (synchronous != null) return synchronous;
        return Thread.currentThread() == host || GrowthEvents.active() || FireEvents.active() || PortalCreation.active()
            || AnimalEvents.current.get() != null || LaunchEvents.current.get() != null || CloudEvents.current.get() != null
            || scheduler.isDispatching() || scheduler.isGlobal() || PlayerTeleports.completing() || MobDeathEvents.isDispatching();
    }

    // The native frame binds this callback to its scheduler. Use that
    // world even when the same coordinates are active on several levels.
    static RustWorld captured(LiveHost host) {
        if (host.callbackWorld == null) return host.blocks;
        try {
            var level = host.worlds.level((int) host.callbackWorld.invokeExact());
            if (level == null) throw new IllegalStateException("No mounted block callback");
            return level;
        } catch (Throwable error) {
            throw new IllegalStateException(error);
        }
    }

    boolean owns(int x, int z) {
        return scheduler.owns(x, z);
    }

    boolean owns(org.bukkit.World world, int x, int z) {
        return world == blocks.world ? owns(x, z) : worlds.owns(world, x, z);
    }

    abstract boolean ownsEntity(org.bukkit.entity.Entity entity);
    enum Lifecycle { QUIT, JOIN, LOADED, LOAD_TIMEOUT }

    abstract void onPlayer(String name, UUID uuid, int id, int x, int z, Lifecycle event);
    void onPlayerSave(int id, boolean quit) {}
    abstract List<Player> onlinePlayers();
    abstract void onServer(int port) throws Exception;
    void onStopped() {}

    void onResourcesReloaded(io.papermc.paper.event.server.ServerResourcesReloadedEvent.Cause cause) {
        WorldLifecycleEvents.resourcesReloaded(manager, cause);
    }

    void refreshCommands(int player) {
        try {
            int status = (int) commandWrite.invokeExact((long) player, -11);
            if (status != 1 && player == -1) throw new IllegalStateException("Could not synchronize commands");
        } catch (RuntimeException | Error error) {
            throw error;
        } catch (Throwable error) {
            throw new IllegalStateException("Could not synchronize commands", error);
        }
    }
    abstract int onEdit(long nameHi, long nameLo, long uuidHi, long uuidLo,
                        int x, int y, int z, int old, int next,
                        int ax, int ay, int az, int hand, int item, int count) throws Throwable;

    static String playerName(long hi, long lo) {
        var bytes = ByteBuffer.allocate(16).putLong(hi).putLong(lo).array();
        return new String(bytes, StandardCharsets.US_ASCII).replace("\0", "");
    }

    final void notifyPlayer(Player player, Lifecycle event) {
        switch (event) {
            case JOIN -> {
                var oldName = commands == null ? "" : commands.admission.lastKnownName(player.getUniqueId());
                var message = (oldName.isEmpty() || oldName.equalsIgnoreCase(player.getName())
                    ? Component.translatable("multiplayer.player.joined", player.displayName())
                    : Component.translatable("multiplayer.player.joined.renamed", player.displayName(), Component.text(oldName)))
                    .color(NamedTextColor.YELLOW);
                var join = new PlayerJoinEvent(player, message);
                manager.callEvent(join);
                var result = join.joinMessage();
                if (result != null && !result.equals(Component.empty())) {
                    for (var recipient : onlinePlayers()) {
                        try {
                            if (recipient.getClientOption(ClientOption.CHAT_VISIBILITY)
                                    != ClientOption.ChatVisibility.HIDDEN) {
                                recipient.sendMessage(result);
                            }
                        } catch (IllegalStateException failure) {
                            // A roster snapshot can outlive a recipient's connection.
                            if (recipient.isOnline()) throw failure;
                        }
                    }
                }
            }
            case QUIT -> {
                try {
                    if (commands != null) commands.disconnects.quit(player);
                    else manager.callEvent(new PlayerQuitEvent(player, (Component) null, PlayerQuitEvent.QuitReason.DISCONNECTED));
                } finally {
                    if (player instanceof org.bukkit.craftbukkit.entity.CraftPlayer craft && craft.isConversing()) {
                        CraftHandles.conversations(craft).abandonAllConversations();
                    }
                }
            }
            case LOADED, LOAD_TIMEOUT -> manager.callEvent(new PlayerClientLoadedWorldEvent(player, event == Lifecycle.LOAD_TIMEOUT));
        }
    }

    private int player(long nameHi, long nameLo, long uuidHi, long uuidLo, int id, int x, int z, int kind) {
        if (!scheduler.enter()) return 0;
        var previousEvent = enterEvent(true);
        try {
            // UUID lookup binds this login to its native entity handle before
            // the first ownership check, including during the join callback.
            var uuid = new UUID(uuidHi, uuidLo);
            if (Thread.currentThread() == host || !owns(worlds.player(id), x, z)
                || scheduler.findEntity(uuid) != id || !scheduler.ownsEntity(id)) {
                throw new IllegalStateException("Unexpected player lifecycle owner");
            }
            if (kind == 4 || kind == 5) {
                onPlayerSave(id, kind == 5);
                return 0;
            }
            var event = switch (kind) {
                case 0 -> Lifecycle.QUIT;
                case 1 -> Lifecycle.JOIN;
                case 2 -> Lifecycle.LOADED;
                case 3 -> Lifecycle.LOAD_TIMEOUT;
                default -> throw new IllegalArgumentException("Unknown player lifecycle event " + kind);
            };
            if (event == Lifecycle.QUIT) respawnOrigins.remove(id);
            onPlayer(playerName(nameHi, nameLo), uuid, id, x, z, event);
            return 0;
        } catch (Throwable ex) {
            failure.compareAndSet(null, ex);
            return -1;
        } finally {
            leaveEvent(previousEvent);
            scheduler.leave();
        }
    }

    private static String loginText(ByteBuffer input, int length) {
        var bytes = new byte[length];
        input.get(bytes);
        return new String(bytes, StandardCharsets.UTF_8);
    }

    // Negative selectors use the same bounded transfer as the login events.
    private static final int HANDSHAKE = -1, VERIFY = -2, UPDATE = -3, SIGN_COMMAND = -4;
    private static final int HANDLED = 5, REJECT = 6, EDIT = 7, PROFILE_EDIT = 8, LIVE_PROFILE = 9;

    private static InetSocketAddress loginAddress(ByteBuffer input) throws java.net.UnknownHostException {
        var ip = new byte[Byte.toUnsignedInt(input.get())];
        input.get(ip);
        return new InetSocketAddress(InetAddress.getByAddress(ip), Short.toUnsignedInt(input.getShort()));
    }

    private static CraftPlayerProfile loginProfile(ByteBuffer input, UUID uuid) {
        String name = loginText(input, input.getInt());
        var values = com.google.common.collect.ArrayListMultimap.<String, com.mojang.authlib.properties.Property>create();
        int properties = input.getInt();
        for (int i = 0; i < properties; i++) {
            String key = loginText(input, input.getInt());
            String value = loginText(input, input.getInt());
            int size = input.getInt();
            values.put(key, new com.mojang.authlib.properties.Property(
                key, value, size < 0 ? null : loginText(input, size)));
        }
        return new CraftPlayerProfile(new com.mojang.authlib.GameProfile(uuid, name,
            new com.mojang.authlib.properties.PropertyMap(values)));
    }

    private static Component loginMessage(ByteBuffer input) {
        int size = input.getInt();
        if (size >= 0) return Component.text(loginText(input, size));
        var bytes = new net.minecraft.network.RegistryFriendlyByteBuf(
            io.netty.buffer.Unpooled.wrappedBuffer(input), org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            return io.papermc.paper.adventure.PaperAdventure.asAdventure(
                net.minecraft.network.chat.ComponentSerialization.TRUSTED_STREAM_CODEC.decode(bytes));
        } finally {
            bytes.release();
        }
    }

    private int loginReply(int id, int code, String value) {
        var bytes = value.getBytes(StandardCharsets.UTF_8);
        return loginKick.sendBytes(id, code, ByteBuffer.wrap(bytes).position(bytes.length)) ? code : -1;
    }

    boolean replacePlayerProfile(int id, com.mojang.authlib.GameProfile profile) throws java.io.IOException {
        return loginKick.sendBytes(id, LIVE_PROFILE, profileBytes(profile));
    }

    private static ByteBuffer profileBytes(com.mojang.authlib.GameProfile profile) throws java.io.IOException {
        var buffer = new java.io.ByteArrayOutputStream();
        var output = new java.io.DataOutputStream(buffer);
        output.writeLong(profile.id().getMostSignificantBits());
        output.writeLong(profile.id().getLeastSignificantBits());
        writeProfileText(output, profile.name());
        var properties = profile.properties().values();
        output.writeInt(properties.size());
        for (var property : properties) {
            writeProfileText(output, property.name());
            writeProfileText(output, property.value());
            if (property.signature() == null) output.writeInt(-1);
            else writeProfileText(output, property.signature());
        }
        byte[] bytes = buffer.toByteArray();
        return ByteBuffer.wrap(bytes).position(bytes.length);
    }

    private static void writeProfileText(java.io.DataOutputStream output, String value) throws java.io.IOException {
        byte[] bytes = value.getBytes(StandardCharsets.UTF_8);
        output.writeInt(bytes.length);
        output.write(bytes);
    }

    private int handshake(ByteBuffer input) throws java.net.UnknownHostException {
        boolean cancelled = input.get() != 0;
        String host = loginText(input, input.getInt());
        String remote = loginText(input, input.getInt());
        var event = PaperExtraEvents.playerHandshake(manager, host, remote, cancelled);
        if (event == null || event.isCancelled()) return 0;
        if (event.isFailed()) {
            return loginReply(0, REJECT, net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson()
                .serialize(event.failMessage()));
        }
        var result = new com.google.gson.JsonObject();
        result.addProperty("hostname", event.getServerHostname());
        if (event.getSocketAddressHostname() != null) {
            var address = InetAddress.getByName(event.getSocketAddressHostname());
            result.addProperty("address", address.getHostAddress());
        }
        if (event.getUniqueId() != null) {
            var id = event.getUniqueId();
            var bytes = ByteBuffer.allocate(16).putLong(id.getMostSignificantBits()).putLong(id.getLeastSignificantBits());
            var uuid = new com.google.gson.JsonArray();
            for (byte b : bytes.array()) uuid.add(Byte.toUnsignedInt(b));
            result.add("uuid", uuid);
        }
        if (event.getPropertiesJson() != null) {
            result.add("properties", com.google.gson.JsonParser.parseString(event.getPropertiesJson()));
        }
        return loginReply(0, HANDLED, result.toString());
    }

    @SuppressWarnings("deprecation")
    private int verifyWhitelist(ByteBuffer input, UUID uuid) {
        var profile = loginProfile(input, uuid);
        boolean enabled = input.get() != 0, allowed = input.get() != 0, op = input.get() != 0;
        var configured = net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection()
            .deserialize(org.bukkit.ChatColor.translateAlternateColorCodes('&', loginText(input, input.getInt())));
        var event = PaperExtraEvents.profileWhitelistVerify(manager, profile, enabled, allowed, op, configured);
        if (event == null ? allowed : event.isWhitelisted()) return 0;
        var reason = event == null || event.kickMessage() == null ? configured : event.kickMessage();
        int denied = PlayerLoginEvent.Result.KICK_WHITELIST.ordinal();
        return loginKick.send(0, denied, null, reason) ? denied : -1;
    }

    private int updateWhitelist(ByteBuffer input, UUID uuid) {
        String name = loginText(input, input.getInt());
        var status = input.get() != 0
            ? io.papermc.paper.event.server.WhitelistStateUpdateEvent.WhitelistStatus.ADDED
            : io.papermc.paper.event.server.WhitelistStateUpdateEvent.WhitelistStatus.REMOVED;
        var event = PaperExtraEvents.whitelistStateUpdate(manager, new CraftPlayerProfile(uuid, name), status);
        return event != null && event.isCancelled() ? 0 : 1;
    }

    @SuppressWarnings("removal")
    private int login(int id, int x, int z, int initial, int length) {
        boolean entered = false;
        var previousEvent = enterEvent(id != 0 || initial == VERIFY || initial == UPDATE);
        try {
            var input = ByteBuffer.allocate(Math.ceilDiv(length, Long.BYTES) * Long.BYTES);
            for (int offset = 0; offset < length; offset += Long.BYTES) {
                input.putLong((long) loginWord.invokeExact(offset));
            }
            input.flip().limit(length);
            if (initial == HANDSHAKE) {
                try {
                    return handshake(input);
                } catch (java.net.UnknownHostException | com.google.gson.JsonParseException invalidForwarding) {
                    // Bad forwarding data belongs to this connection only.
                    return loginReply(0, REJECT, "{\"text\":\"Unable to verify player details\"}");
                }
            }
            if (initial == SIGN_COMMAND) {
                if (!scheduler.enter()) return 0;
                entered = true;
                var player = onlinePlayers().stream().filter(p -> p.getEntityId() == id).findFirst().orElse(null);
                if (player == null || !ownsEntity(player)) return 0;
                int y = input.getInt();
                boolean front = input.get() != 0;
                String command = SignEvents.command(this, player, x, y, z, front, loginText(input, input.getInt()));
                return command == null ? 0 : loginReply(id, EDIT, command);
            }
            var uuid = new UUID(input.getLong(), input.getLong());
            if (initial == VERIFY) return verifyWhitelist(input, uuid);
            if (initial == UPDATE) return updateWhitelist(input, uuid);
            var remote = loginAddress(input);
            var address = remote.getAddress();
            var rawRemote = loginAddress(input);
            String loginHostname = loginText(input, input.getInt());
            int port = Short.toUnsignedInt(input.getShort());
            boolean transferred = input.get() != 0;
            String hostname = loginText(input, input.getInt());
            var profile = loginProfile(input, uuid);
            String name = profile.getName();
            Component message = loginMessage(input);
            var virtualHost = InetSocketAddress.createUnresolved(hostname, port);
            var original = PlayerLoginEvent.Result.values()[initial];
            int result;
            Component kick;
            if (id == 0) {
                var connection = PluginAdmission.loginConnection(profile, remote, rawRemote, virtualHost, transferred);
                var event = new AsyncPlayerPreLoginEvent(name, address, rawRemote, uuid, transferred, profile,
                    loginHostname, connection);
                var originalProfile = profile.buildGameProfile();
                event.disallow(AsyncPlayerPreLoginEvent.Result.valueOf(original.name()), message);
                manager.callEvent(event);
                result = PlayerLoginEvent.Result.valueOf(event.getLoginResult().name()).ordinal();
                kick = event.kickMessage();
                if (result == 0) {
                    var edited = event.getPlayerProfile();
                    if (!edited.isComplete()) edited.complete(true);
                    var replacement = CraftPlayerProfile.asAuthlibCopy(edited);
                    if (!originalProfile.equals(replacement)) {
                        return loginKick.sendBytes(0, PROFILE_EDIT, profileBytes(replacement)) ? PROFILE_EDIT : -1;
                    }
                }
            } else {
                if (!scheduler.enter()) return initial == 0 ? 0 : -1;
                entered = true;
                var world = worlds.player(id);
                if (Thread.currentThread() == host || !owns(world, x, z)
                    || scheduler.findEntity(uuid) != id || !scheduler.ownsEntity(id)) {
                    throw new IllegalStateException("Unexpected login owner");
                }
                var player = commands.admission.loginPlayer(id, profile, remote, virtualHost, world);
                LiveGame.attachProfile(this, player);
                if (PaperExtraEvents.listening(io.papermc.paper.event.connection.PlayerConnectionValidateLoginEvent.getHandlerList())) {
                    var validation = new io.papermc.paper.event.connection.PlayerConnectionValidateLoginEvent(
                        PluginAdmission.loginConnection(profile, remote, rawRemote, virtualHost, transferred),
                        original == PlayerLoginEvent.Result.ALLOWED ? null : message);
                    manager.callEvent(validation);
                    if (validation.isAllowed()) {
                        original = PlayerLoginEvent.Result.ALLOWED;
                    } else {
                        if (original == PlayerLoginEvent.Result.ALLOWED) original = PlayerLoginEvent.Result.KICK_OTHER;
                        message = validation.getKickMessage();
                    }
                }
                var event = new PlayerLoginEvent(player, loginHostname, address, rawRemote);
                event.disallow(original, message);
                manager.callEvent(event);
                result = event.getResult().ordinal();
                kick = event.kickMessage();
                if (result != 0) {
                    commands.admission.discardLoginPlayer(id);
                    commands.operators.detach(id);
                }
            }
            if (result != 0 && !loginKick.send(id, result, null, kick)) {
                throw new IllegalStateException("Could not encode login kick message");
            }
            return result;
        } catch (Throwable error) {
            failure.compareAndSet(null, error);
            return -1;
        } finally {
            leaveEvent(previousEvent);
            if (entered) {
                scheduler.leave();
            }
        }
    }

    // Extend the existing command exchange without changing any native callback slot.
    private int commandEvent(int id, int action, int length) {
        try {
            if (action == 79 && length == 3 && WorldLifecycleEvents.listeningForPortalReady()) {
                return preparePortal(id);
            }
            if (action == 267 || action == 280) {
                var previous = enterEvent(false);
                try {
                    var input = ByteBuffer.wrap(commandBytes(length));
                    commandLine(action == 267 ? PaperExtraEvents.structureSpawn(this, input)
                        : PaperExtraEvents.structurePlacement(this, input));
                    return 1;
                } finally {
                    leaveEvent(previous);
                }
            }
            if (action >= 258 && action <= 265) return extraEvent(id, action, length);
            if (action == 274) return paperDataEvent(id, length);
            if (action == 279) return recipePredicate(length);
            int result = (int) baseCommand.invokeExact(id, action, length);
            if (result == 1 && action == 29 && WorldLifecycleEvents.listeningForWorldChange()) {
                var player = eventPlayer(id);
                if (player != null) respawnOrigins.put(id, player.getWorld());
            }
            var respawnOrigin = action == 30 ? respawnOrigins.remove(id) : null;
            if (result == 1 && (action == 30 && WorldLifecycleEvents.listeningForRespawn()
                    || respawnOrigin != null && WorldLifecycleEvents.listeningForWorldChange()
                    || (action == 80 || action == 200) && WorldLifecycleEvents.listeningForWorldChange())) {
                if (!scheduler.enter()) return result;
                var previous = enterEvent(true);
                try {
                    var player = eventPlayer(id);
                    if (player != null && ownsEntity(player)) {
                        WorldLifecycleEvents.afterTransfer(this, player, action, commandBytes(length), respawnOrigin);
                    }
                } finally {
                    leaveEvent(previous);
                    scheduler.leave();
                }
            }
            return result;
        } catch (Throwable error) {
            failure.compareAndSet(null, error);
            return -1;
        }
    }

    private int preparePortal(int id) throws Throwable {
        if (!scheduler.enter()) return 0;
        var previous = enterEvent(true);
        try {
            var player = eventPlayer(id);
            if (player == null || !ownsEntity(player)) return 0;
            var data = commandBytes(3);
            commandLine(WorldLifecycleEvents.preparePortal(this, player, data));
            return 1;
        } finally {
            leaveEvent(previous);
            scheduler.leave();
        }
    }

    private Player eventPlayer(int id) {
        for (var player : onlinePlayers()) {
            if (player.getEntityId() == id) return player;
        }
        return null;
    }

    private byte[] commandBytes(int length) throws Throwable {
        var payload = ByteBuffer.allocate(Math.ceilDiv(length, Long.BYTES) * Long.BYTES);
        for (int offset = 0; offset < length; offset += Long.BYTES) {
            payload.putLong((long) commandRead.invokeExact(offset));
        }
        return java.util.Arrays.copyOf(payload.array(), length);
    }

    int structureBlock(int x, int y, int z) throws Throwable {
        return (int) (long) commandRead.invokeExact(Integer.MIN_VALUE | y << 12 | z << 6 | x);
    }

    private void commandLine(String reply) throws Throwable {
        commandReply(reply.getBytes(StandardCharsets.UTF_8));
        if ((int) commandWrite.invokeExact(0L, 0) != 0) throw new IllegalStateException("Event response rejected");
    }

    private void commandReply(byte[] bytes) throws Throwable {
        for (int offset = 0; offset < bytes.length; offset += Long.BYTES) {
            int count = Math.min(Long.BYTES, bytes.length - offset);
            long word = 0;
            for (int i = 0; i < count; i++) word |= Byte.toUnsignedLong(bytes[offset + i]) << (56 - i * 8);
            if ((int) commandWrite.invokeExact(word, count) != 0) throw new IllegalStateException("Event response too large");
        }
    }

    private int recipePredicate(int length) throws Throwable {
        if (length <= Long.BYTES || length > PluginMenus.LIMIT || !scheduler.enter()) return 0;
        try {
            var input = new net.minecraft.network.RegistryFriendlyByteBuf(
                io.netty.buffer.Unpooled.wrappedBuffer(commandBytes(length)),
                org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
            try {
                var predicate = recipePredicates.get(input.readLong());
                if (predicate == null) return 0;
                var stack = net.minecraft.world.item.ItemStack.STREAM_CODEC.decode(input);
                if (input.isReadable()) return 0;
                return predicate.test(org.bukkit.craftbukkit.inventory.CraftItemStack.asBukkitCopy(stack)) ? 1 : 0;
            } finally {
                input.release();
            }
        } catch (RuntimeException error) {
            org.bukkit.Bukkit.getLogger().log(java.util.logging.Level.WARNING, "Recipe predicate failed", error);
            return 0;
        } finally {
            scheduler.leave();
        }
    }

    private int paperDataEvent(int id, int length) throws Throwable {
        if (length < 2 || length > PluginMenus.LIMIT || !scheduler.enter()) return 0;
        var previous = enterEvent(true);
        try {
            int subtype = (int) ((long) commandRead.invokeExact(0) >>> 56);
            if (!PaperExtraEvents.listeningForData(subtype)) {
                commandReply(new byte[]{0});
                return 1;
            }
            byte[] reply = PaperExtraEvents.dispatchData(this, id, subtype, commandBytes(length));
            if (reply == null || reply.length > PluginMenus.LIMIT) return 0;
            commandReply(reply);
            return 1;
        } catch (java.nio.BufferUnderflowException invalid) {
            return 0;
        } finally {
            leaveEvent(previous);
            scheduler.leave();
        }
    }

    private int extraEvent(int id, int action, int length) throws Throwable {
        if (length < 2 || length > PluginMenus.LIMIT || !scheduler.enter()) return 0;
        var previous = enterEvent(true);
        try {
            long header = (long) commandRead.invokeExact(0);
            int subtype = (int) (header >>> 56);
            int dimension = (int) (header >>> 48) & 255;
            if (!PaperExtraEvents.listening(action, subtype)) {
                commandLine("allow");
                return 1;
            }
            var level = worlds.level(dimension);
            if (level == null) return 0;
            String reply = PaperExtraEvents.dispatch(this, level, id, action, subtype,
                ByteBuffer.wrap(commandBytes(length)).position(2));
            if (reply == null) return 0;
            commandLine(reply);
            return 1;
        } catch (java.nio.BufferUnderflowException invalid) {
            return 0;
        } finally {
            leaveEvent(previous);
            scheduler.leave();
        }
    }

    private int finishSession() {
        var previousEvent = enterEvent(true);
        try {
            onStopped();
            return 0;
        } catch (Throwable ex) {
            failure.compareAndSet(null, ex);
            return -1;
        } finally {
            leaveEvent(previousEvent);
        }
    }

    private int visit(int port) {
        var previousEvent = enterEvent(true);
        try {
            if (commands != null && (int) installLogin.invokeExact(loginEvents) != 1) {
                throw new IllegalStateException("Could not register login events");
            }
            onServer(port);
            return 0;
        } catch (Throwable ex) {
            failure.compareAndSet(null, ex);
            return -1;
        } finally {
            leaveEvent(previousEvent);
        }
    }

    private int dispatch(long nameHi, long nameLo, long uuidHi, long uuidLo,
                         int x, int y, int z, int old, int next,
                         int ax, int ay, int az, int hand, int item, int count) {
        if (!scheduler.enter()) return 1;
        var previousEvent = enterEvent(true);
        try {
            int id = scheduler.findEntity(new UUID(uuidHi, uuidLo));
            if (Thread.currentThread() == host || id < 0 || !scheduler.ownsEntity(id)
                || !owns(worlds.player(id), x >> 4, z >> 4)) {
                throw new IllegalStateException("Unexpected live region owner");
            }
            return onEdit(nameHi, nameLo, uuidHi, uuidLo, x, y, z, old, next, ax, ay, az, hand, item, count);
        } catch (Throwable ex) {
            failure.compareAndSet(null, ex);
            return -1;
        } finally {
            leaveEvent(previousEvent);
            scheduler.leave();
        }
    }

    private long bucket(int id, int x, int y, int z, int ax, int ay, int az,
                        int face, int hand, int held, int result) {
        if (!scheduler.enter()) return -1;
        var previousEvent = enterEvent(true);
        try {
            var player = onlinePlayers().stream().filter(p -> p.getEntityId() == id).findFirst().orElse(null);
            if (player == null || !ownsEntity(player)) return -1;
            var world = player.getWorld();
            if (!owns(world, x >> 4, z >> 4) || !owns(world, ax >> 4, az >> 4)) return -1;
            var target = world.getBlockAt(x, y, z);
            var clicked = x == ax && y == ay && z == az ? target : world.getBlockAt(ax, ay, az);
            return BucketEvents.dispatch(manager, player, target, clicked, face, hand, held, result);
        } catch (Throwable ex) {
            failure.compareAndSet(null, ex);
            return -1;
        } finally {
            leaveEvent(previousEvent);
            scheduler.leave();
        }
    }

    // The command exchange carries these owner callbacks without a sender.
    String environment(int action, byte[] data, int length) {
        var previousEvent = enterEvent(true);
        try {
            return switch (action) {
                case 117 -> StructureEvents.locate(this, data, length);
                case 112, 113, 114, 115, 231 -> FireballEvents.dispatch(this, null, action, data, length);
                case 72, 73 -> ConversionEvents.dispatch(this, data, length, action == 73);
                case 180 -> FishEvents.dispatch(this, null, data, length);
                case 182 -> BeaconEvents.dispatch(this, null, data, length);
                case 183 -> GardenEvents.dispatch(this, null, action, data, length);
                case 185 -> PortalEvents.mob(this, data, length);
                case 186 -> CrafterEvents.dispatch(this, data, length);
                case 188 -> RepairEvents.grindstone(this, data, length);
                case 189 -> HopperEvents.prepare(this, data, length);
                case 190 -> HopperEvents.search(this, data, length);
                case 191 -> EnvironmentEvents.note(this, data);
                case 251 -> EnvironmentEvents.destroy(this, data, length);
                case 193 -> TargetEvents.dispatch(this, data, length);
                case 194 -> CushionEvents.dispatch(this, null, data, length);
                case 196 -> AnimalEvents.turtle(this, data, length);
                case 203 -> AnimalEvents.bat(this, data, length);
                case 269 -> PaperExtraEvents.striderTemperature(this, data, length);
                case 275 -> PaperExtraEvents.pathfind(this, data, length);
                case 197 -> PortalActors.dispatch(this, data, length);
                case 173 -> WardenEvents.anger(this, data, length);
                case 119 -> MobSnapshot.anger(this, data, length);
                case 111 -> MobSnapshot.enderman(this, null, data, length);
                case 109 -> ConversionEvents.spawn(this, data, length);
                case 168 -> FangEvents.spawn(this, data, length);
                case 166 -> ConversionEvents.spell(this, data, length);
                case 161 -> TrialEvents.spawn(this, data, length);
                case 162 -> TrialEvents.vault(this, null, data, length);
                case 151 -> BoatEvents.movement(this, null, data, length);
                case 215 -> BoatEvents.blast(this, data, length);
                case 152 -> PistonEvents.dispatch(this, data, length);
                case 230 -> PistonEvents.breaking(this, data, length);
                case 239 -> LightningEvents.trap(this, data, length);
                case 250 -> HopperEvents.copperSort(this, data, length);
                case 171 -> PlateEvents.game(this, null, data, length);
                case 172 -> PlateEvents.bloom(this, data, length);
                case 145 -> PlateEvents.dispatch(this, null, data, length);
                case 169 -> RaidEvents.dispatch(this, null, data, length);
                case 159 -> PlateEvents.bell(this, null, data, length);
                case 141 -> MobSnapshot.regain(this, data, length);
                case 160 -> ConversionEvents.defense(this, data, length);
                case 155 -> MobSnapshot.construct(this, data, length);
                case 156 -> EffectEvents.cure(this, data, length);
                case 147 -> KnotEvents.dispatch(this, null, data, length);
                case 142 -> AnimalEvents.leash(this, null, data, length);
                case 143 -> AnimalEvents.wolf(this, null, data, length);
                case 157 -> VillagerEvents.item(this, data, length);
                case 153 -> VillagerEvents.career(this, data, length);
                case 154 -> VillagerEvents.trade(this, null, data, length);
                case 148 -> AnimalEvents.enterHive(this, data, length);
                case 146 -> BreedEvents.dispatch(this, null, data, length);
                case 108 -> ConversionEvents.duplicate(this, data, length);
                case 104 -> MobSnapshot.teleport(this, data, length);
                case 68, 71 -> SlimeEvents.dispatch(this, data, length, action == 68);
                case 31 -> CauldronEvents.dispatch(this, null, data, length);
                case 32, 33 -> EnvironmentEvents.dispatch(this, null, data, length, action == 33);
                case 34 -> GrowthEvents.dispatch(this, null, data, length);
                case 78 -> PortalCreation.dispatch(this, null, data, length);
                case 87, 214 -> CrystalEvents.dispatch(this, null, action, data, length);
                case 95 -> CrystalEvents.dispatch(this, null, action, data, length);
                case 89 -> EnvironmentEvents.egg(this, ByteBuffer.wrap(data, 0, length));
                case 84 -> ExplosionEvents.dispatch(this, data, length);
                case 130, 131, 132 -> ArrowEvents.dispatch(this, null, action, data, length);
                case 124, 125, 126, 127, 128, 134, 240 -> LightningEvents.dispatch(this, null, action, data, length);
                case 120, 121, 122, 123 -> CreeperEvents.dispatch(this, action, data, length);
                case 99 -> ExplosionEvents.dragon(this, data, length);
                case 35 -> FireEvents.dispatch(this, data, length);
                case 39 -> HopperEvents.dispatch(this, data, length);
                case 139 -> HopperEvents.dispense(this, data, length);
                case 211 -> GroundItemView.contact(this, data, length);
                case 43 -> HopperEvents.pickup(this, data, length);
                case 64 -> length == FallingEvents.LENGTH ? FallingEvents.change(this, data, length)
                    : EnvironmentEvents.change(this, data, length);
                default -> throw new IllegalArgumentException("Unknown environment event " + action);
            };
        } finally {
            leaveEvent(previousEvent);
        }
    }

    private int signal(int x, int y, int z, int old, int proposed) {
        if (!scheduler.enter()) return old;
        var previousEvent = enterEvent(true);
        try {
            var world = captured(this).world;
            if (Thread.currentThread() == host || !owns(world, x >> 4, z >> 4)) {
                throw new IllegalStateException("Unexpected redstone owner");
            }
            var event = new BlockRedstoneEvent(world.getBlockAt(x, y, z), old, proposed);
            manager.callEvent(event);
            return event.getNewCurrent();
        } catch (Throwable ex) {
            failure.compareAndSet(null, ex);
            return old;
        } finally {
            leaveEvent(previousEvent);
            scheduler.leave();
        }
    }

    final synchronized long syncEventMask() {
        if (setEventMask == null) return publishedEventMask;
        long mask = 0;
        for (int bit = 0; bit < EVENT_HANDLERS.length; bit++) {
            for (var handlers : EVENT_HANDLERS[bit]) {
                if (handlers.getRegisteredListeners().length > 0) {
                    mask |= 1L << bit;
                    break;
                }
            }
        }
        if (mask != publishedEventMask) {
            try {
                int status = (int) setEventMask.invokeExact(mask);
                if (status != 1) throw new IllegalStateException("Native event mask update failed");
                publishedEventMask = mask;
            } catch (RuntimeException | Error failure) {
                throw failure;
            } catch (Throwable failure) {
                throw new IllegalStateException("Native event mask update failed", failure);
            }
        }
        return publishedEventMask;
    }

    final void runSession() throws Throwable {
        MemorySegment command = commandEvents;
        MemorySegment rules = blocks.rules == null ? MemorySegment.NULL : blocks.rules.callback;
        MemorySegment difficulty = blocks.rules == null ? MemorySegment.NULL : blocks.rules.difficultyCallback;
        int status = (int) run.invokeExact(client, edit, tasks, lifecycle, finish, command, rules, buckets, signals,
            difficulty, (net.minecraft.SharedConstants.DEBUG_DEV_COMMANDS
                || net.minecraft.SharedConstants.IS_RUNNING_IN_IDE) ? 1 : 0);
        try {
            scheduler.release();
        } catch (Throwable error) {
            if (failure.get() == null) throw error;
            if (failure.get() != error) failure.get().addSuppressed(error);
        }
        if (failure.get() != null) throw failure.get();
        if (status != 0) throw new IllegalStateException("Native live session failed with status " + status);
        if (owns(2, 2)) throw new IllegalStateException("Live world ownership survived shutdown");
    }
}
