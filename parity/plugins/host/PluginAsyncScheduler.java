import io.papermc.paper.threadedregions.scheduler.AsyncScheduler;
import io.papermc.paper.threadedregions.scheduler.ScheduledTask;
import java.lang.ref.WeakReference;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Objects;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.ScheduledFuture;
import java.util.concurrent.ScheduledThreadPoolExecutor;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;
import java.util.logging.Level;
import java.util.logging.Logger;
import org.bukkit.plugin.IllegalPluginAccessException;
import org.bukkit.plugin.Plugin;

/** Wall-clock tasks have no tick or world ownership. The timer only dispatches to workers. */
final class PluginAsyncScheduler implements AsyncScheduler, AutoCloseable {
    private static final int MAX_WORKERS = Math.clamp(
        Runtime.getRuntime().availableProcessors() * 4L, 16, 64);
    private static final long SHUTDOWN_NANOS = TimeUnit.SECONDS.toNanos(2);
    private final int capacity, perPlugin;
    private final HashSet<Task> tasks = new HashSet<>();
    private final IdentityHashMap<Plugin, Integer> counts = new IdentityHashMap<>();
    private final ScheduledThreadPoolExecutor timer = new ScheduledThreadPoolExecutor(1,
        Thread.ofPlatform().name("Folia Async Scheduler Thread Timer").daemon().priority(Thread.NORM_PRIORITY + 1).factory());
    private final ThreadPoolExecutor workers;
    private boolean closed;

    PluginAsyncScheduler() {
        this(MAX_WORKERS, 32768, 8192);
    }

    PluginAsyncScheduler(int threads, int capacity, int perPlugin) {
        this.capacity = capacity;
        this.perPlugin = perPlugin;
        workers = new ThreadPoolExecutor(threads, threads, 30, TimeUnit.SECONDS,
            new LinkedBlockingQueue<>(capacity), Thread.ofPlatform().name("Folia Async Scheduler Thread #", 1)
                .daemon().priority(Thread.NORM_PRIORITY - 1).factory());
        timer.setRemoveOnCancelPolicy(true);
        workers.allowCoreThreadTimeOut(true);
    }

    @Override public ScheduledTask runNow(Plugin plugin, Consumer<ScheduledTask> task) {
        return submit(plugin, task, -1, -1);
    }

    @Override public ScheduledTask runDelayed(Plugin plugin, Consumer<ScheduledTask> task, long delay, TimeUnit unit) {
        Objects.requireNonNull(unit, "Time unit may not be null");
        if (delay < 0) throw new IllegalArgumentException("Delay may not be < 0");
        return submit(plugin, task, unit.toNanos(delay), -1);
    }

    @Override public ScheduledTask runAtFixedRate(Plugin plugin, Consumer<ScheduledTask> task,
                                                  long initialDelay, long period, TimeUnit unit) {
        Objects.requireNonNull(unit, "Time unit may not be null");
        if (initialDelay < 0) throw new IllegalArgumentException("Initial delay may not be < 0");
        if (period <= 0) throw new IllegalArgumentException("Period may not be <= 0");
        return submit(plugin, task, unit.toNanos(initialDelay), unit.toNanos(period));
    }

    private synchronized Task submit(Plugin plugin, Consumer<ScheduledTask> callback, long delay, long period) {
        Objects.requireNonNull(plugin, "Plugin may not be null");
        Objects.requireNonNull(callback, "Task may not be null");
        if (closed || !plugin.isEnabled())
            throw new IllegalPluginAccessException("Async scheduler closed or plugin disabled");
        int count = counts.getOrDefault(plugin, 0);
        if (tasks.size() >= capacity || count >= perPlugin) {
            throw new RejectedExecutionException("Async task capacity reached for " + plugin.getName()
                + " (server limit " + capacity + ", plugin limit " + perPlugin + ")");
        }
        var task = new Task(plugin, callback, period);
        tasks.add(task);
        counts.put(plugin, count + 1);
        try {
            if (delay < 0) workers.execute(task);
            else task.arm(delay, System.nanoTime());
        } catch (RuntimeException | Error failure) {
            task.cancel();
            throw failure;
        }
        if (!plugin.isEnabled()) task.cancel();
        return task;
    }

    @Override public synchronized void cancelTasks(Plugin plugin) {
        Objects.requireNonNull(plugin, "Plugin may not be null");
        for (var task : List.copyOf(tasks)) if (task.plugin == plugin) task.cancel();
    }

    @Override public void close() {
        synchronized (this) {
            if (closed) return;
            closed = true;
            for (Task task : List.copyOf(tasks)) task.cancel();
            timer.shutdownNow();
            workers.shutdownNow();
        }
        long deadline = System.nanoTime() + SHUTDOWN_NANOS;
        try {
            timer.awaitTermination(SHUTDOWN_NANOS, TimeUnit.NANOSECONDS);
            if (!workers.awaitTermination(Math.max(0L, deadline - System.nanoTime()), TimeUnit.NANOSECONDS)) {
                Logger.getLogger("Rustolia").warning("Async plugin callbacks exceeded the shutdown timeout");
            }
        } catch (InterruptedException interrupted) {
            Thread.currentThread().interrupt();
        }
    }

    // Task state and executor submission share the scheduler lock. Plugin
    // callbacks run outside it, and a repeater owns one slot throughout its life.
    private final class Task implements ScheduledTask, Runnable {
        private final WeakReference<Plugin> owner;
        private final long period;
        private Plugin plugin;
        private Consumer<ScheduledTask> callback;
        private ScheduledFuture<?> wakeup;
        private long target;
        private ExecutionState state = ExecutionState.IDLE;

        Task(Plugin plugin, Consumer<ScheduledTask> callback, long period) {
            this.owner = new WeakReference<>(plugin);
            this.plugin = plugin;
            this.callback = callback;
            this.period = period;
        }

        @Override public Plugin getOwningPlugin() { return owner.get(); }
        @Override public boolean isRepeatingTask() { return period > 0; }
        @Override public ExecutionState getExecutionState() {
            synchronized (PluginAsyncScheduler.this) { return state; }
        }

        private void arm(long delay, long now) {
            state = ExecutionState.IDLE;
            target = now + delay;
            wakeup = timer.schedule(this::dispatch, delay, TimeUnit.NANOSECONDS);
        }

        private void dispatch() {
            synchronized (PluginAsyncScheduler.this) {
                if (state != ExecutionState.IDLE) return;
                wakeup = null;
                workers.execute(this);
            }
        }

        private void release() {
            counts.compute(plugin, (key, count) -> count == 1 ? null : count - 1);
            plugin = null;
            callback = null;
            tasks.remove(this);
        }

        @Override public CancelledState cancel() {
            synchronized (PluginAsyncScheduler.this) {
                return switch (state) {
                    case IDLE -> {
                        if (wakeup != null) wakeup.cancel(false);
                        wakeup = null;
                        workers.remove(this);
                        state = ExecutionState.CANCELLED;
                        release();
                        yield CancelledState.CANCELLED_BY_CALLER;
                    }
                    case RUNNING -> {
                        if (!isRepeatingTask()) yield CancelledState.RUNNING;
                        state = ExecutionState.CANCELLED_RUNNING;
                        release();
                        yield CancelledState.NEXT_RUNS_CANCELLED;
                    }
                    case CANCELLED_RUNNING -> CancelledState.NEXT_RUNS_CANCELLED_ALREADY;
                    case CANCELLED -> CancelledState.CANCELLED_ALREADY;
                    case FINISHED -> CancelledState.ALREADY_EXECUTED;
                };
            }
        }

        @Override public void run() {
            Plugin runningPlugin;
            Consumer<ScheduledTask> action;
            synchronized (PluginAsyncScheduler.this) {
                if (state != ExecutionState.IDLE) return;
                state = ExecutionState.RUNNING;
                runningPlugin = plugin;
                action = callback;
            }
            try {
                action.accept(this);
            } catch (Throwable failure) {
                runningPlugin.getLogger().log(Level.WARNING, "Async task generated an exception", failure);
            } finally {
                synchronized (PluginAsyncScheduler.this) {
                    if (!isRepeatingTask()) {
                        state = ExecutionState.FINISHED;
                        release();
                    } else if (state == ExecutionState.CANCELLED_RUNNING) {
                        state = ExecutionState.CANCELLED;
                    } else {
                        long now = System.nanoTime();
                        arm(Math.max(0L, target + period - now), now);
                    }
                }
            }
        }
    }
}
