import io.papermc.paper.threadedregions.scheduler.FoliaGlobalRegionScheduler;
import io.papermc.paper.threadedregions.scheduler.EntityScheduler;
import io.papermc.paper.threadedregions.scheduler.RegionScheduler;
import io.papermc.paper.threadedregions.scheduler.ScheduledTask;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.nio.file.Path;
import java.util.IdentityHashMap;
import java.util.Objects;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.locks.ReentrantReadWriteLock;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Consumer;
import java.util.logging.Level;
import java.util.logging.Logger;
import org.bukkit.World;
import org.bukkit.plugin.IllegalPluginAccessException;
import org.bukkit.plugin.Plugin;
import static java.lang.foreign.ValueLayout.*;

/**
 * CraftServer has a covariant getter for the concrete global scheduler.
 * Override every global API and reject any Java tick dispatch on this path.
 * Only numeric task and owner IDs cross the ABI.
 */
final class RustScheduler extends FoliaGlobalRegionScheduler implements RegionScheduler {
    private static final Logger HOST_LOGGER = Logger.getLogger("Rustolia");
    // Shutdown excludes both new tasks and new block event callbacks while
    // letting callbacks that already entered finish on their owning worker.
    private final ReentrantReadWriteLock callbacks = new ReentrantReadWriteLock(true);
    private boolean closed;

    boolean enter() {
        callbacks.readLock().lock();
        if (!closed) return true;
        leave();
        return false;
    }

    void leave() {
        callbacks.readLock().unlock();
    }

    // The Rust workers already exist when the launcher receives its port.
    // A task submitted during STARTUP may only enter Java after server load.
    void startup(Runnable start) {
        callbacks.writeLock().lock();
        try {
            start.run();
        } catch (Throwable error) {
            closed = true;
            throw error;
        } finally {
            callbacks.writeLock().unlock();
        }
    }

    void quiesce() {
        callbacks.writeLock().lock();
        try {
            closed = true;
            // The worker pool has stopped. Retained handles must still answer
            // plugin queries after the native registration is released.
            collectCompleted();
            tasks.values().forEach(Task::retire);
            immediate.clear();
        } finally {
            callbacks.writeLock().unlock();
        }
    }

    Throwable taskFailure() {
        return failure.get();
    }

    private final Linker linker = Linker.nativeLinker();
    private final Arena arena;
    private final MethodHandle run, owns, schedule, state, cancel;
    private final MethodHandle scheduleGlobal, cancelGlobals, isGlobal;
    private final MethodHandle findEntity, ownsEntity, scheduleEntity, collect, collectEntity;
    final RustWorld blocks;
    final MountedWorlds worlds;
    final RustServices services;
    private final IdentityHashMap<Plugin, Long> owners = new IdentityHashMap<>();
    private final AtomicLong next = new AtomicLong();
    private final ConcurrentHashMap<Long, Task> tasks = new ConcurrentHashMap<>();
    private final ConcurrentHashMap<Long, Runnable> immediate = new ConcurrentHashMap<>();
    private final AtomicReference<Throwable> failure = new AtomicReference<>();
    private final ThreadLocal<Boolean> dispatching = ThreadLocal.withInitial(() -> false);

    RustScheduler(Arena arena, Path library, ThreadLocal<Long> clock) {
        this(arena, SymbolLookup.libraryLookup(library, arena), clock, null);
    }

    static RustScheduler live(Arena arena, SymbolLookup symbols, RustApiBridge api) {
        return new RustScheduler(arena, symbols, null, api);
    }

    private RustScheduler(Arena arena, SymbolLookup symbols, ThreadLocal<Long> clock, RustApiBridge api) {
        this.arena = arena;
        services = new RustServices(symbols);
        run = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_run"), FunctionDescriptor.of(JAVA_INT, ADDRESS));
        owns = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_owns"), FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
        schedule = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_schedule_world"),
            FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_LONG));
        scheduleGlobal = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_schedule_global"),
            FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_LONG, JAVA_LONG, JAVA_LONG));
        cancelGlobals = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_cancel_globals"),
            FunctionDescriptor.of(JAVA_INT, JAVA_LONG));
        isGlobal = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_is_global"), FunctionDescriptor.of(JAVA_INT));
        state = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_state"), FunctionDescriptor.of(JAVA_INT, JAVA_LONG));
        cancel = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_cancel"), FunctionDescriptor.of(JAVA_INT, JAVA_LONG));
        collect = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_collect"),
            FunctionDescriptor.of(JAVA_INT, JAVA_LONG));
        collectEntity = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_collect_entity"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT));
        findEntity = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_entity"),
            FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_LONG));
        ownsEntity = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_owns_entity"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT));
        scheduleEntity = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_schedule_entity"),
            FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_INT, JAVA_LONG, JAVA_LONG));
        blocks = clock == null ? RustWorld.live(symbols, api, 0) : new RustWorld(symbols, clock);
        worlds = clock == null ? new MountedWorlds(arena, symbols, api, blocks) : null;
    }

    private static int call(MethodHandle method, Object... args) {
        try {
            return (int) method.invokeWithArguments(args);
        } catch (Throwable ex) {
            throw new AssertionError("Native downcall failed", ex);
        }
    }

    boolean owns(int x, int z) {
        return call(owns, x, z) == 1;
    }

    boolean isGlobal() {
        return call(isGlobal) == 1;
    }

    boolean isDispatching() {
        return dispatching.get();
    }

    int findEntity(UUID uuid) {
        return call(findEntity, uuid.getMostSignificantBits(), uuid.getLeastSignificantBits());
    }

    boolean ownsEntity(int id) {
        return call(ownsEntity, id) == 1;
    }

    void collectCompleted() {
        tasks.values().forEach(Task::collectTerminal);
    }

    boolean collectRetired(int id) {
        return call(collectEntity, id) == 1;
    }

    private final class Task implements ScheduledTask {
        private ExecutionState terminal;
        final long id = next.incrementAndGet();
        final Plugin plugin;
        private Consumer<ScheduledTask> callback;
        final boolean repeating;
        final boolean global;
        private Runnable retired;
        private String kind;

        Task(Plugin plugin, Consumer<ScheduledTask> callback, boolean repeating, boolean global) {
            this(plugin, callback, repeating, global, null);
            this.kind = global ? "Global" : "Location";
        }

        Task(Plugin plugin, Consumer<ScheduledTask> callback, boolean repeating, boolean global, Runnable retired) {
            this.plugin = plugin;
            this.callback = callback;
            this.repeating = repeating;
            this.global = global;
            this.retired = retired;
            this.kind = "Entity";
        }

        @Override public Plugin getOwningPlugin() { return plugin; }
        @Override public boolean isRepeatingTask() { return repeating; }
        @Override public synchronized ExecutionState getExecutionState() {
            if (terminal != null) return terminal;
            return ExecutionState.values()[call(state, id)];
        }
        @Override public synchronized CancelledState cancel() {
            if (terminal == ExecutionState.FINISHED) return CancelledState.ALREADY_EXECUTED;
            if (terminal == ExecutionState.CANCELLED) return CancelledState.CANCELLED_ALREADY;
            if (terminal == ExecutionState.CANCELLED_RUNNING) return CancelledState.NEXT_RUNS_CANCELLED_ALREADY;
            return CancelledState.values()[call(cancel, id)];
        }

        // After native completion the launcher can release both registration
        // maps. A plugin may still retain its public ScheduledTask object.
        synchronized void collectTerminal() {
            int status = call(collect, id);
            if (status > 0) {
                terminal = ExecutionState.values()[status];
                retire();
            }
        }

        synchronized void retire() {
            if (terminal == null) terminal = ExecutionState.CANCELLED;
            callback = null;
            retired = null;
            tasks.remove(id, this);
        }
    }

    EntityScheduler entity(int id) {
        return new EntityTasks(id);
    }

    private final class EntityTasks implements EntityScheduler {
        private final int id;

        EntityTasks(int id) {
            this.id = id;
        }

        @Override public boolean execute(Plugin plugin, Runnable callback, Runnable retired, long delay) {
            Objects.requireNonNull(callback);
            return add(plugin, ignored -> callback.run(), retired, Math.max(1, delay), 0, true) != null;
        }

        @Override public ScheduledTask run(Plugin plugin, Consumer<ScheduledTask> callback, Runnable retired) {
            return runDelayed(plugin, callback, retired, 1);
        }

        @Override public ScheduledTask runDelayed(Plugin plugin, Consumer<ScheduledTask> callback,
                                                   Runnable retired, long delay) {
            return add(plugin, callback, retired, delay, 0, false);
        }

        @Override public ScheduledTask runAtFixedRate(Plugin plugin, Consumer<ScheduledTask> callback,
                                                       Runnable retired, long delay, long period) {
            if (period <= 0) throw new IllegalArgumentException("Period must be positive");
            return add(plugin, callback, retired, delay, period, false);
        }

        private ScheduledTask add(Plugin plugin, Consumer<ScheduledTask> callback,
                                  Runnable retired, long delay, long period, boolean execute) {
            Objects.requireNonNull(plugin);
            Objects.requireNonNull(callback);
            if (delay <= 0) throw new IllegalArgumentException("Delay must be positive");
            // Folia's boolean execute wraps enabled checks around the
            // callback. The handle-returning methods also check at submit.
            if (!execute && !plugin.isEnabled()) throw new IllegalPluginAccessException("Plugin disabled");
            var task = new Task(plugin, callback, period > 0, false, retired);
            tasks.put(task.id, task);
            int status = call(scheduleEntity, task.id, id, delay, period);
            if (status != 0) {
                tasks.remove(task.id);
                if (status == 1) return null;
                throw new IllegalStateException("Entity scheduler rejected task");
            }
            if (!execute && !plugin.isEnabled()) task.cancel();
            return task;
        }
    }

    private int dimension(World world) {
        Objects.requireNonNull(world);
        if (worlds != null) return worlds.index(world);
        if (world != blocks.world) throw new IllegalArgumentException("Unknown fixture world");
        return 0;
    }

    private Task submit(Plugin plugin, World world, int x, int z, Consumer<ScheduledTask> callback, long delay, long period) {
        Objects.requireNonNull(plugin);
        int level = dimension(world);
        Objects.requireNonNull(callback);
        if (delay <= 0) throw new IllegalArgumentException("Delay must be positive");
        if (!plugin.isEnabled()) throw new IllegalPluginAccessException("Plugin disabled");
        var task = new Task(plugin, callback, period > 0, false);
        tasks.put(task.id, task);
        if (call(schedule, task.id, level, x, z, delay, period) != 0) {
            tasks.remove(task.id);
            throw new IllegalStateException("Region scheduler rejected task");
        }
        if (!plugin.isEnabled()) task.cancel();
        return task;
    }

    @Override public ScheduledTask run(Plugin plugin, World world, int x, int z, Consumer<ScheduledTask> callback) {
        return submit(plugin, world, x, z, callback, 1, 0);
    }

    @Override public ScheduledTask runDelayed(Plugin plugin, World world, int x, int z,
                                              Consumer<ScheduledTask> callback, long delay) {
        return submit(plugin, world, x, z, callback, delay, 0);
    }

    @Override public ScheduledTask runAtFixedRate(Plugin plugin, World world, int x, int z,
                                                  Consumer<ScheduledTask> callback, long delay, long period) {
        if (period <= 0) throw new IllegalArgumentException("Period must be positive");
        return submit(plugin, world, x, z, callback, delay, period);
    }

    @Override public void execute(Plugin plugin, World world, int x, int z, Runnable run) {
        Objects.requireNonNull(plugin);
        int level = dimension(world);
        long id = next.incrementAndGet();
        Objects.requireNonNull(run);
        immediate.put(id, () -> invokePlugin(plugin, "Location", run));
        if (call(schedule, id, level, x, z, 0L, 0L) != 0) {
            immediate.remove(id);
            throw new IllegalStateException("Region queue rejected task");
        }
    }

    @Override public void tick() {
        throw new AssertionError("Rust global callbacks must run on the native global queue");
    }

    private synchronized long owner(Plugin plugin) {
        return owners.computeIfAbsent(Objects.requireNonNull(plugin), ignored -> owners.size() + 1L);
    }

    @Override public void execute(Plugin plugin, Runnable callback) {
        Objects.requireNonNull(plugin);
        Objects.requireNonNull(callback);
        run(plugin, task -> callback.run());
    }

    @Override public ScheduledTask run(Plugin plugin, Consumer<ScheduledTask> callback) {
        return runDelayed(plugin, callback, 1);
    }

    @Override public ScheduledTask runDelayed(Plugin plugin, Consumer<ScheduledTask> callback, long delay) {
        return submitGlobal(plugin, callback, delay, 0);
    }

    @Override public ScheduledTask runAtFixedRate(Plugin plugin, Consumer<ScheduledTask> callback,
                                                   long delay, long period) {
        Objects.requireNonNull(plugin);
        Objects.requireNonNull(callback);
        if (delay <= 0 || period <= 0) throw new IllegalArgumentException("Invalid repeating task timing");
        return submitGlobal(plugin, callback, delay, period);
    }

    private Task submitGlobal(Plugin plugin, Consumer<ScheduledTask> callback, long delay, long period) {
        Objects.requireNonNull(plugin);
        Objects.requireNonNull(callback);
        if (delay <= 0) throw new IllegalArgumentException("Delay must be positive");
        if (!plugin.isEnabled()) throw new IllegalPluginAccessException("Plugin disabled");
        var task = new Task(plugin, callback, period > 0, true);
        tasks.put(task.id, task);
        if (call(scheduleGlobal, task.id, owner(plugin), delay, period) != 0) {
            tasks.remove(task.id);
            throw new IllegalStateException("Global scheduler rejected task");
        }
        if (!plugin.isEnabled()) task.cancel();
        return task;
    }

    @Override public void cancelTasks(Plugin plugin) {
        if (call(cancelGlobals, owner(plugin)) != 0) throw new IllegalStateException("Global cancellation failed");
    }

    // Folia isolates plugin exceptions from scheduler failures. Keep the
    // standalone driver strict so callers can observe dispatch failures.
    private void invokePlugin(Plugin plugin, String kind, Runnable body) {
        if (worlds == null) {
            body.run();
            return;
        }
        try {
            body.run();
        } catch (Throwable thrown) {
            String owner = "Rustolia";
            try {
                if (plugin != null) {
                    var description = plugin.getDescription();
                    String name = description == null ? plugin.getName() : description.getFullName();
                    if (name != null) owner = name;
                    var logger = plugin.getLogger();
                    if (logger != null) {
                        logger.log(Level.WARNING, kind + " task for " + owner + " generated an exception", thrown);
                        return;
                    }
                }
            } catch (Throwable reportingFailure) {
                // A plugin's metadata or logger can also fail during shutdown.
            }
            HOST_LOGGER.log(Level.WARNING, kind + " task for " + owner + " generated an exception", thrown);
        }
    }

    private MemorySegment callback(ThreadLocal<Long> clock, Runnable enable, Runnable finish)
            throws ReflectiveOperationException {
        class Callback {
            void visit(long id, long tick) {
                // Never allow a Java exception to escape an upcall.
                if (!enter()) return;
                try {
                    dispatching.set(true);
                    if (tick == 0) {
                        immediate.remove(id).run();
                        return;
                    }
                    if (clock != null) clock.set(tick);
                    if (id == 0) enable.run();
                    else if (id == -1) finish.run();
                    else {
                        Task task = tasks.get(id);
                        // Global callbacks rely on the manager's cancelTasks
                        // call, never on a Java-side enabled filter.
                        if (task.global != isGlobal()) throw new AssertionError("Incorrect task owner");
                        if (task.global || task.plugin.isEnabled()) {
                            if (tick == -1) {
                                if (task.retired != null) invokePlugin(task.plugin, task.kind, task.retired);
                            } else {
                                invokePlugin(task.plugin, task.kind, () -> task.callback.accept(task));
                            }
                        }
                        if (!task.global && task.repeating && !task.plugin.isEnabled()) task.cancel();
                    }
                } catch (Throwable ex) {
                    failure.compareAndSet(null, ex);
                } finally {
                    dispatching.remove();
                    leave();
                }
            }
        }
        var signature = FunctionDescriptor.ofVoid(JAVA_LONG, JAVA_LONG);
        var method = MethodHandles.lookup().findVirtual(Callback.class, "visit", signature.toMethodType());
        return linker.upcallStub(method.bindTo(new Callback()), signature, arena);
    }

    MemorySegment liveTasks() throws ReflectiveOperationException {
        Runnable unexpected = () -> { throw new AssertionError("Unexpected lifecycle upcall"); };
        return callback(null, unexpected, unexpected);
    }

    void release() throws Throwable {
        services.release();
        tasks.clear();
        immediate.clear();
        owners.clear();
        if (failure.get() != null) throw failure.get();
        if (owns(0, 0) || call(state, next.get()) != -1) throw new AssertionError("Retained a retired registration");
    }

    void drive(ThreadLocal<Long> clock, Runnable enable, Runnable finish, int plugins) throws Throwable {
        int status = call(run, callback(clock, enable, finish));
        release();
        if (status != 0) throw new AssertionError("Rust dispatch failed");
        blocks.verifyRetired(plugins);
    }
}
