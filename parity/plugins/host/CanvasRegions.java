import io.canvasmc.canvas.ServerShutdownHandler;
import io.canvasmc.canvas.region.RegionThreadingTickManager;
import io.canvasmc.canvas.region.RegionTickData;
import io.canvasmc.canvas.region.WorldRegionizer;
import io.canvasmc.canvas.region.WorldRegionizer.ChunkRegion;
import it.unimi.dsi.fastutil.longs.LongArrayList;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.ref.ReferenceQueue;
import java.lang.ref.WeakReference;
import java.util.HashMap;
import java.util.Objects;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.function.Consumer;
import org.bukkit.Server;
import org.bukkit.Location;
import static org.mockito.Mockito.*;
import org.bukkit.Chunk;
import org.bukkit.World;
import static java.lang.foreign.ValueLayout.*;

/** Canvas region API for the mounted worlds of the current live server. */
final class CanvasRegions implements RegionThreadingTickManager, AutoCloseable {
    // Wire order is shared with parity/jvm/src/live/regions.rs.
    private enum Op {
        OWNER, SHIFT, RADIUS, DEAD_FRACTION, STATE, TICK, TPS, MSPT, UTILIZATION,
        RATE, SET_RATE, UPDATE, PAUSE, PLAY, WALK, SPRINT, RUNNING, SPRINTING, LOCAL, REQUEST_SAVE, COMPLETE_SAVE,
        TRACK_DATA
    }

    // Wire order is shared with api_bridge/scheduling.rs.
    private enum TickMetric { TPS, MSPT, HISTORY }

    private static final long GLOBAL = -1;
    private static final long[] NO_MIGRATIONS = {};
    private final Linker linker = Linker.nativeLinker();
    private final MethodHandle query, list, add, ownsArea, shutdownAt, accept;
    private final MethodHandle tickMetrics;
    private final Shutdown shutdown = new Shutdown();
    private volatile Thread disabling;
    private final MountedWorlds worlds;
    private final ExecutorService checkpoints = Executors.newSingleThreadExecutor(
        Thread.ofPlatform().name("Rustolia region saves").daemon().factory());
    private boolean closed;

    @Override public void close() {
        synchronized (checkpoints) {
            closed = true;
        }
        checkpoints.close();
    }

    CanvasRegions(SymbolLookup symbols, MountedWorlds worlds) throws ReflectiveOperationException {
        this.worlds = worlds;
        shutdownAt = linker.downcallHandle(symbols.findOrThrow("rustolia_live_shutdown_region"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_LONG, ADDRESS));
        accept = MethodHandles.lookup().findVirtual(ShutdownTask.class, "run", MethodType.methodType(void.class));
        ownsArea = linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_owns_area"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        query = linker.downcallHandle(symbols.findOrThrow("rustolia_live_region"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_LONG, JAVA_INT, JAVA_LONG));
        tickMetrics = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_tick_metrics"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS));
        list = linker.downcallHandle(symbols.findOrThrow("rustolia_live_region_list"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_LONG, ADDRESS));
        add = MethodHandles.lookup().findVirtual(Collector.class, "add",
            MethodType.methodType(void.class, long.class));
    }

    private long invoke(int dimension, long id, Op op, long argument) {
        long result;
        try {
            result = (long) query.invokeExact(dimension, id, op.ordinal(), argument);
        } catch (Throwable error) {
            throw new IllegalStateException("Region API failed", error);
        }
        if (result == Long.MIN_VALUE) {
            if (op == Op.RUNNING || op == Op.SPRINTING)
                throw new IllegalStateException("Can only inspect state on the owning schedule handle");
            throw new IllegalStateException("Region unavailable for " + op);
        }
        return result;
    }

    // Exceptions cannot cross an FFM upcall. The plugin visitor runs later
    // against the copied ids and may safely enumerate other regions.
    private static final class Collector {
        final LongArrayList values = new LongArrayList();
        Throwable failure;
        void add(long value) {
            if (failure != null) return;
            try {
                values.add(value);
            } catch (Throwable error) {
                failure = error;
            }
        }
    }

    private long[] snapshot(int dimension, long id) {
        try (var arena = Arena.ofConfined()) {
            var out = new Collector();
            var callback = linker.upcallStub(add.bindTo(out), FunctionDescriptor.ofVoid(JAVA_LONG), arena);
            if ((int) list.invokeExact(dimension, id, callback) != 1 || out.failure != null)
                throw new IllegalStateException("Region snapshot unavailable", out.failure);
            return out.values.toLongArray();
        } catch (Throwable error) {
            throw new IllegalStateException("Could not enumerate regions", error);
        }
    }

    boolean disabling() {
        return Thread.currentThread() == disabling;
    }

    void disablePlugins(Runnable disable) {
        disabling = Thread.currentThread();
        try {
            disable.run();
        } finally {
            disabling = null;
        }
    }

    private static final class ShutdownTask {
        final Consumer<ChunkRegion> operation;
        final ChunkRegion region;
        Throwable failure;

        ShutdownTask(Consumer<ChunkRegion> operation, ChunkRegion region) {
            this.operation = operation;
            this.region = region;
        }

        public void run() {
            // Preserve the exception until the native region guard has been
            // released. Throwing directly through an upcall is fatal.
            try {
                operation.accept(region);
            } catch (Throwable error) {
                failure = error;
            }
        }
    }

    private final class Shutdown implements ServerShutdownHandler {
        private boolean running;

        @Override public void runShutdownAt(org.bukkit.plugin.Plugin plugin, World world,
                int x, int z, Consumer<ChunkRegion> task) {
            if (!disabling()) throw new IllegalStateException("Not running on the shutdown thread");
            if (running) throw new IllegalStateException("The shutdown thread already has a region");
            int dimension = worlds.index(world);
            var region = world.getRegionizer().getRegionAtUnsynchronised(x, z);
            if (region == null) throw new IllegalArgumentException("No region exists at [" + x + ", " + z + "]");
            var visit = new ShutdownTask(Objects.requireNonNull(task), region);
            running = true;
            try (var arena = Arena.ofConfined()) {
                var callback = linker.upcallStub(accept.bindTo(visit), FunctionDescriptor.ofVoid(), arena);
                if ((int) shutdownAt.invokeExact(dimension, region.getId(), callback) != 1)
                    throw new IllegalStateException("Shutdown region is unavailable");
                if (visit.failure != null) throw visit.failure;
            } catch (RuntimeException | Error failure) {
                throw failure;
            } catch (Throwable failure) {
                throw new IllegalStateException("Could not enter the shutdown region", failure);
            } finally {
                running = false;
            }
        }

        @Override public java.util.List<World> getWorlds() {
            return org.bukkit.Bukkit.getWorlds();
        }
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    void bind(Server server) {
        when(server.getTPS()).thenAnswer(c -> {
            var values = LiveHost.readWords(tickMetrics, TickMetric.TPS.ordinal());
            return new double[] { Double.longBitsToDouble(values[0]), Double.longBitsToDouble(values[1]),
                Double.longBitsToDouble(values[2]) };
        });
        when(server.getAverageTickTime()).thenAnswer(c -> getMSPT());
        when(server.getTickTimes()).thenAnswer(c -> LiveHost.readWords(tickMetrics, TickMetric.HISTORY.ordinal()));
        when(server.getServerShutdownHandler()).thenAnswer(c -> disabling() ? shutdown : null);
        when(server.getRegionThreadingTickRateManager()).thenReturn(this);
        when(server.getCurrentTick()).thenAnswer(c -> disabling() && !shutdown.running
            ? 0 : (int) local().getCurrentTick());
        when(server.isOwnedByCurrentRegion(any(World.class), any(io.papermc.paper.math.Position.class)))
            .thenAnswer(c -> {
                var pos = c.getArgument(1, io.papermc.paper.math.Position.class);
                return worlds.owns(c.getArgument(0), pos.blockX() >> 4, pos.blockZ() >> 4);
            });
        when(server.isOwnedByCurrentRegion(any(World.class), any(io.papermc.paper.math.Position.class), anyInt()))
            .thenAnswer(c -> {
                var pos = c.getArgument(1, io.papermc.paper.math.Position.class);
                return owns(c.getArgument(0), pos.blockX() >> 4, pos.blockZ() >> 4, c.getArgument(2));
            });
        when(server.isOwnedByCurrentRegion(any(Location.class), anyInt())).thenAnswer(c -> {
            var at = c.getArgument(0, Location.class);
            return owns(at.getWorld(), at.getBlockX() >> 4, at.getBlockZ() >> 4, c.getArgument(1));
        });
        when(server.isOwnedByCurrentRegion(any(World.class), anyInt(), anyInt(), anyInt()))
            .thenAnswer(c -> owns(c.getArgument(0), c.getArgument(1), c.getArgument(2), c.getArgument(3)));
        when(server.isOwnedByCurrentRegion(any(World.class), anyInt(), anyInt(), anyInt(), anyInt()))
            .thenAnswer(c -> owns(c.getArgument(0), c.getArgument(1), c.getArgument(2), c.getArgument(3), c.getArgument(4)));
        when(server.isOwnedByCurrentRegion(any(World.class), any(org.bukkit.util.BoundingBox.class)))
            .thenAnswer(c -> {
                var box = c.getArgument(1, org.bukkit.util.BoundingBox.class);
                return owns(c.getArgument(0), chunk(box.getMinX()), chunk(box.getMinZ()),
                    chunk(box.getMaxX()), chunk(box.getMaxZ()));
            });
        when(server.isOwnedByCurrentRegion(any(Location.class), any(org.bukkit.util.Vector.class), anyInt()))
            .thenAnswer(c -> {
                var at = c.getArgument(0, Location.class);
                var vector = c.getArgument(1, org.bukkit.util.Vector.class);
                int x = chunk(at.getX()), z = chunk(at.getZ()), buffer = c.getArgument(2);
                int endX = chunk(at.getX() + vector.getX()), endZ = chunk(at.getZ() + vector.getZ());
                return owns(at.getWorld(), Math.min(x, endX) - buffer, Math.min(z, endZ) - buffer,
                    Math.max(x, endX) + buffer, Math.max(z, endZ) + buffer);
            });
        when(server.createRegionizedData(any(java.util.function.BiFunction.class),
            any(RegionTickData.IRegionizedData.IRegionizedCallback.class)))
            .thenAnswer(c -> CanvasData.key(c.getArgument(0), c.getArgument(1)));
        when(server.getLocalRegionizedData(any(RegionTickData.IRegionizedData.class)))
            .thenAnswer(c -> local().getOrCreateFromIRegionizedData(c.getArgument(0)));
        when(server.getRegionTPS(any(World.class), anyInt(), anyInt()))
            .thenAnswer(c -> averages(c.getArgument(0), c.getArgument(1), c.getArgument(2), true));
        when(server.getRegionAverageTickTimes(any(World.class), anyInt(), anyInt()))
            .thenAnswer(c -> averages(c.getArgument(0), c.getArgument(1), c.getArgument(2), false));
        when(server.getRegionTPS(any(Chunk.class))).thenAnswer(c -> averages(c.getArgument(0, Chunk.class), true));
        when(server.getRegionTPS(any(Location.class))).thenAnswer(c -> averages(c.getArgument(0, Location.class), true));
        when(server.getRegionAverageTickTimes(any(Chunk.class)))
            .thenAnswer(c -> averages(c.getArgument(0, Chunk.class), false));
        when(server.getRegionAverageTickTimes(any(Location.class)))
            .thenAnswer(c -> averages(c.getArgument(0, Location.class), false));
    }

    private double getMSPT() throws Throwable {
        return Double.longBitsToDouble(LiveHost.readWords(tickMetrics, TickMetric.MSPT.ordinal())[0]);
    }

    private static int chunk(double value) {
        return net.minecraft.util.Mth.floor(value) >> 4;
    }

    private boolean owns(World world, int x, int z, int radius) throws Throwable {
        return owns(world, x - radius, z - radius, x + radius, z + radius);
    }

    private boolean owns(World world, int minX, int minZ, int maxX, int maxZ) throws Throwable {
        int index;
        try {
            index = worlds.index(world);
        } catch (IllegalArgumentException unmounted) {
            return false;
        }
        return (int) ownsArea.invokeExact(index, minX, minZ, maxX, maxZ) == 1;
    }

    private double[] averages(Chunk at, boolean tps) {
        return averages(at.getWorld(), at.getX(), at.getZ(), tps);
    }

    private double[] averages(Location at, boolean tps) {
        return averages(at.getWorld(), at.getBlockX() >> 4, at.getBlockZ() >> 4, tps);
    }

    private double[] averages(World world, int x, int z, boolean tps) {
        var level = worlds.level(worlds.index(world));
        var region = level.regionizer.getRegionAtSynchronised(x, z);
        if (region == null) return null;
        var data = region.getTickData();
        var frames = RegionTickData.Frame.values();
        var values = new double[frames.length];
        for (int i = 0; i < frames.length; ++i) {
            values[i] = tps ? data.getTPS(frames[i]) : data.getMSPT(frames[i]);
        }
        return values;
    }

    private Region local() {
        for (World world : worlds.list()) {
            Regions regions = (Regions) world.getRegionizer();
            long id = invoke(regions.dimension, GLOBAL, Op.LOCAL, 0);
            if (id != GLOBAL) return regions.region(id);
        }
        throw new IllegalStateException("Must be on a tick thread runner that currently owns a region");
    }

    void drainMigrations() {
        for (World world : worlds.list()) {
            Regions regions = (Regions) world.getRegionizer();
            if (regions.data.inUse()) regions.data.apply();
        }
    }

    @Override public float getTickRate() {
        return Float.intBitsToFloat((int) invoke(0, GLOBAL, Op.RATE, 0));
    }

    @Override public void setTickRate(float rate) {
        if (!(rate >= 0.01F && rate <= 10_000F))
            throw new IllegalStateException("Tick rate must be between 0.01 and 10000");
        invoke(0, GLOBAL, Op.SET_RATE, Float.floatToRawIntBits(rate));
    }

    @Override public void sendUpdateToAllPlayers() {
        invoke(0, GLOBAL, Op.UPDATE, 0);
    }

    @Override public RegionHandle getGlobalRegionHandle() {
        return new Handle(0, GLOBAL);
    }

    @Override public RegionHandle getHandleAt(Chunk chunk) {
        var world = worlds.level(worlds.index(chunk.getWorld()));
        var region = world.regionizer.getRegionAtUnsynchronised(chunk.getX(), chunk.getZ());
        return Objects.requireNonNull(region, "Region not present at location").getTickData().getTickManager();
    }

    private final class Handle implements RegionHandle {
        final int dimension;
        final long id;
        Handle(int dimension, long id) {
            this.dimension = dimension;
            this.id = id;
        }
        @Override public void pause() { invoke(dimension, id, Op.PAUSE, 0); }
        @Override public void play() { invoke(dimension, id, Op.PLAY, 0); }
        @Override public void walk() { invoke(dimension, id, Op.WALK, 0); }
        @Override public void sprint(int ticks) { invoke(dimension, id, Op.SPRINT, ticks); }
        @Override public boolean doesRunGameElements() { return invoke(dimension, id, Op.RUNNING, 0) != 0; }
        @Override public boolean isSprinting() { return invoke(dimension, id, Op.SPRINTING, 0) != 0; }
    }

    WorldRegionizer world(World world, int dimension) {
        return new Regions(world, dimension);
    }

    private final class Regions implements WorldRegionizer {
        private final World world;
        private final int dimension;
        // Retained plugin references keep their identity through repeated
        // lookups. A retired region cannot keep the whole cache alive.
        private final ReferenceQueue<Region> retired = new ReferenceQueue<>();
        private final HashMap<Long, Entry> handles = new HashMap<>();
        final CanvasData data;

        Regions(World world, int dimension) {
            this.world = world;
            this.dimension = dimension;
            this.data = new CanvasData(this::region, id ->
                invoke(dimension, id, Op.TRACK_DATA, 0) == 0 ? NO_MIGRATIONS : snapshot(dimension, -2));
        }

        private final class Entry extends WeakReference<Region> {
            final long id;
            Entry(Region region) {
                super(region, retired);
                id = region.id;
            }
        }

        private synchronized Region region(long id) {
            for (Entry e; (e = (Entry) retired.poll()) != null;) handles.remove(e.id, e);
            var entry = handles.get(id);
            var region = entry == null ? null : entry.get();
            if (region == null) {
                region = new Region(this, id);
                handles.put(id, new Entry(region));
            }
            return region;
        }

        @Override public World getWorld() { return world; }
        @Override public int getSectionShift() { return (int) invoke(dimension, GLOBAL, Op.SHIFT, 0); }
        @Override public int getEmptySectionCreateRadius() { return (int) invoke(dimension, GLOBAL, Op.RADIUS, 0); }
        @Override public int getRegionSectionMergeRadius() { return 1; }
        @Override public double getMaxDeadRegionPercent() { return 1.0 / 6.0; }

        @Override public ChunkRegion getRegionAtSynchronised(int x, int z) {
            long key = ((long) z << 32) | Integer.toUnsignedLong(x);
            long owner = invoke(dimension, GLOBAL, Op.OWNER, key);
            return owner == GLOBAL ? null : region(owner);
        }

        @Override public ChunkRegion getRegionAtUnsynchronised(int x, int z) {
            return getRegionAtSynchronised(x, z);
        }

        @Override public void computeForAllChunkRegions(Consumer<ChunkRegion> forEach) {
            Objects.requireNonNull(forEach);
            for (long id : snapshot(dimension, GLOBAL)) forEach.accept(region(id));
        }

        @Override public void computeForAllChunkRegionsUnsynchronized(Consumer<ChunkRegion> forEach) {
            computeForAllChunkRegions(forEach);
        }
    }

    private final class Region implements ChunkRegion, RegionTickData {
        private final Regions regions;
        private final long id;

        Region(Regions regions, long id) {
            this.regions = regions;
            this.id = id;
        }

        @Override public long getId() { return id; }
        @Override public World getWorld() { return regions.world; }
        @Override public WorldRegionizer getRegionizer() { return regions; }
        @Override public ChunkRegion getRegion() { return this; }
        @Override public RegionTickData getTickData() { return this; }
        @Override public long getCurrentTick() { return invoke(regions.dimension, id, Op.TICK, 0); }
        @Override public RegionHandle getTickManager() { return new Handle(regions.dimension, id); }
        @Override public long[] getOwnedPackedChunkPositions() { return snapshot(regions.dimension, id); }
        @Override public State getState() { return State.values()[(int) invoke(regions.dimension, id, Op.STATE, 0)]; }
        @Override public double getDeadSectionPercent() {
            return Double.longBitsToDouble(invoke(regions.dimension, id, Op.DEAD_FRACTION, 0));
        }
        @Override public boolean hasNoAliveSections() {
            double fraction = getDeadSectionPercent();
            return fraction == 1.0 || Double.isNaN(fraction);
        }

        private double metric(Op op, Frame frame) {
            int seconds = switch (frame) {
                case _5_SECONDS -> 5;
                case _15_SECONDS -> 15;
                case _1_MINUTE -> 60;
                case _5_MINUTES -> 300;
                case _15_MINUTES -> 900;
            };
            return Double.longBitsToDouble(invoke(regions.dimension, id, op, seconds));
        }

        @Override public double getMSPT(Frame frame) { return metric(Op.MSPT, frame); }
        @Override public double getTPS(Frame frame) { return metric(Op.TPS, frame); }
        @Override public double getUtilization(Frame frame) { return metric(Op.UTILIZATION, frame); }

        @Override public <T> T getOrCreateFromIRegionizedData(IRegionizedData<T> data) {
            return regions.data.value(this, data);
        }

        @Override public CompletableFuture<Void> propagateSaveAllTicket(boolean flush) {
            synchronized (checkpoints) {
                if (closed) throw new IllegalStateException("Region saves closed");
                invoke(regions.dimension, id, Op.REQUEST_SAVE, flush ? 1 : 0);
                // Cancellation of the observer cannot abandon the native ticket.
                var result = new CompletableFuture<Void>();
                checkpoints.execute(() -> {
                    try {
                        invoke(regions.dimension, id, Op.COMPLETE_SAVE, 0);
                        result.complete(null);
                    } catch (Throwable failure) {
                        result.completeExceptionally(failure);
                    }
                });
                return result;
            }
        }
    }
}
