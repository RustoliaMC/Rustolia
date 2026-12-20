import com.google.common.base.Preconditions;
import io.canvasmc.canvas.WorldUnloadResult;
import io.canvasmc.canvas.event.world.WorldUnloadAsyncEvent;
import java.lang.foreign.Arena;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import java.util.IdentityHashMap;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicLong;
import java.util.function.Consumer;
import java.util.logging.Level;
import org.bukkit.Bukkit;
import org.bukkit.plugin.Plugin;
import org.bukkit.World;
import static java.lang.foreign.ValueLayout.JAVA_INT;
import static java.lang.foreign.ValueLayout.JAVA_LONG;

/** One stable Bukkit identity per mounted dimension for this host session. */
final class MountedWorlds {
    private final RustWorld[] levels;
    final ViewDistances distances;
    final WorldMetadata metadata;
    private final MethodHandle mask, player, owns;

    private final RustApiBridge api;
    private final MemorySegment completeUnload, completeChunk;
    private final AtomicLong nextChunk = new AtomicLong();
    private final ConcurrentHashMap<Long, Consumer<Boolean>> pendingChunks = new ConcurrentHashMap<>();

    private final AtomicLong nextUnload = new AtomicLong();
    private final ConcurrentHashMap<Long, Consumer<WorldUnloadResult>> unloading = new ConcurrentHashMap<>();
    private final IdentityHashMap<Plugin, Integer> ticketIds = new IdentityHashMap<>();
    private final List<Plugin> ticketOwners = new ArrayList<>();

    MountedWorlds(Arena arena, SymbolLookup symbols, RustApiBridge api, RustWorld primary) {
        this.api = api;
        levels = new RustWorld[]{primary, RustWorld.live(symbols, api, 1), RustWorld.live(symbols, api, 2)};
        distances = new ViewDistances(symbols);
        metadata = new WorldMetadata(symbols);
        for (int i = 0; i < levels.length; i++) {
            var level = levels[i];
            level.border = new LiveWorldBorder(symbols, level.world, i);
            level.distances = distances;
            level.mounted = this;
        }
        var linker = Linker.nativeLinker();
        mask = linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_mask"), FunctionDescriptor.of(JAVA_INT));
        player = linker.downcallHandle(symbols.findOrThrow("rustolia_live_player_dimension"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT));
        owns = linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_owns"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        var descriptor = FunctionDescriptor.ofVoid(JAVA_LONG, JAVA_INT);
        try {
            var method = MethodHandles.lookup().findVirtual(MountedWorlds.class, "completeUnload", descriptor.toMethodType());
            completeUnload = linker.upcallStub(method.bindTo(this), descriptor, arena);
            var chunk = MethodHandles.lookup().findVirtual(MountedWorlds.class, "completeChunk", descriptor.toMethodType());
            completeChunk = linker.upcallStub(chunk.bindTo(this), descriptor, arena);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException(error);
        }
    }

    synchronized int ticketId(Plugin plugin, boolean create) {
        var id = ticketIds.get(plugin);
        if (id != null) return id;
        if (!create) return 0;
        ticketOwners.add(plugin);
        int assigned = ticketOwners.size();
        ticketIds.put(plugin, assigned);
        return assigned;
    }

    synchronized Plugin ticketOwner(int id) {
        return ticketOwners.get(id - 1);
    }

    static void requireGlobal(String message) {
        if (!Bukkit.isGlobalTickThread()) throw new IllegalStateException(message);
    }

    private static WorldUnloadResult unloadResult(int code) {
        var results = WorldUnloadResult.values();
        return code >= 0 && code < results.length ? results[code] : WorldUnloadResult.FAIL_UNKNOWN;
    }

    void chunkAsync(int dimension, int x, int z, boolean gen, boolean urgent, Consumer<Boolean> complete) {
        long token = nextChunk.incrementAndGet();
        pendingChunks.put(token, complete);
        boolean accepted = false;
        try {
            accepted = api.worldChunkAsync(dimension, x, z, gen, urgent, token, completeChunk);
        } finally {
            if (!accepted) completeChunk(token, 0);
        }
    }

    private void completeChunk(long token, int loaded) {
        var callback = pendingChunks.remove(token);
        if (callback != null) {
            // Exceptions must never cross an FFM upcall boundary.
            try {
                callback.accept(loaded == 1);
            } catch (Throwable error) {
                org.bukkit.Bukkit.getLogger().log(java.util.logging.Level.SEVERE, "Async chunk callback failed", error);
            }
        }
    }

    private void completeUnload(long token, int code) {
        var callback = unloading.remove(token);
        if (callback == null) return;
        try {
            callback.accept(unloadResult(code));
        } catch (Throwable error) {
            Bukkit.getLogger().log(Level.SEVERE, "World unload callback failed", error);
        }
    }

    void unload(World world, boolean save, Consumer<WorldUnloadResult> callback) {
        Preconditions.checkNotNull(world, "world");
        Preconditions.checkNotNull(callback, "callback");
        requireGlobal("Can only unload worlds on global tick");
        int dimension = identityIndex(world);
        var result = unloadResult(api.unloadCheck(dimension));
        if (Bukkit.getServer().isStopping() && (result == WorldUnloadResult.SUCCESS
                || result == WorldUnloadResult.FAIL_PLAYERS_JOINING || result == WorldUnloadResult.FAIL_PLAYERS_PRESENT)) {
            result = WorldUnloadResult.FAIL_IS_SHUTDOWN;
        }
        if (result.isFailure()) {
            callback.accept(result);
            return;
        }

        boolean allowed;
        try {
            allowed = new WorldUnloadAsyncEvent(world).callEvent();
        } catch (Throwable error) {
            Bukkit.getLogger().log(Level.SEVERE, "Failed to prepare unload for world " + world.getName(), error);
            callback.accept(WorldUnloadResult.FAIL_UNKNOWN);
            return;
        }
        if (!allowed) {
            callback.accept(WorldUnloadResult.FAIL_UNLOAD_EVENT);
            return;
        }

        long token = nextUnload.incrementAndGet();
        unloading.put(token, callback);
        var started = unloadResult(api.unloadWorld(dimension, save, token, completeUnload));
        if (started.isFailure()) unloading.remove(token).accept(started);
    }

    void bindLimits(ServerLimits limits) {
        for (var level : levels) level.limits = limits;
    }

    void bindRegions(CanvasRegions regions) {
        for (int i = 0; i < levels.length; i++) {
            levels[i].regionizer = regions.world(levels[i].world, i);
        }
    }

    void bindRules(RuleBridge rules) {
        for (var level : levels) level.rules = rules;
    }

    int mounted() {
        try {
            int result = (int) mask.invokeExact();
            return result < 0 ? 0 : result;
        } catch (Throwable error) {
            throw new IllegalStateException(error);
        }
    }

    RustWorld level(int index) {
        return index < 0 || index >= levels.length || (mounted() & (1 << index)) == 0 ? null : levels[index];
    }

    RustWorld level(World world) {
        return level(identityIndex(world));
    }

    World world(int index) {
        var level = level(index);
        if (level == null) throw new IllegalStateException("Unloaded world");
        return level.world;
    }

    boolean contains(int dimension, org.bukkit.entity.Player subject) {
        try {
            return (int) player.invokeExact(subject.getEntityId()) == dimension;
        } catch (Throwable error) {
            throw new IllegalStateException(error);
        }
    }

    World player(int id) {
        try {
            return world((int) player.invokeExact(id));
        } catch (Throwable error) {
            throw new IllegalStateException("No world for player " + id, error);
        }
    }

    List<World> list() {
        int enabled = mounted();
        var worlds = new ArrayList<World>(3);
        for (int i = 0; i < levels.length; i++) if ((enabled & (1 << i)) != 0) worlds.add(levels[i].world);
        return List.copyOf(worlds);
    }

    World byUid(UUID uid, List<World> visible) throws Throwable {
        for (var world : visible) {
            int dimension = identityIndex(world);
            try {
                if (uid.equals(metadata.uid(world, dimension))) return world;
            } catch (IllegalStateException error) {
                if (level(dimension) != null) throw error;
            }
        }
        return null;
    }

    private int identityIndex(World world) {
        for (int i = 0; i < levels.length; i++) {
            if (levels[i].world == world) return i;
        }
        return -1;
    }

    int index(World world) {
        int dimension = identityIndex(world);
        if (level(dimension) == null) throw new IllegalArgumentException("World is not mounted");
        return dimension;
    }

    boolean owns(World world, int x, int z) {
        for (int i = 0; i < levels.length; i++) {
            if (levels[i].world != world) continue;
            try {
                return (int) owns.invokeExact(i, x, z) == 1;
            } catch (Throwable error) {
                throw new IllegalStateException(error);
            }
        }
        return false;
    }
}
