import io.papermc.paper.threadedregions.scheduler.AsyncScheduler;
import io.papermc.paper.threadedregions.scheduler.ScheduledTask;
import java.util.Objects;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.ScheduledFuture;
import java.util.concurrent.ScheduledThreadPoolExecutor;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;
import java.util.logging.Level;
import org.bukkit.plugin.IllegalPluginAccessException;
import org.bukkit.plugin.Plugin;

/**
 * Wall-clock tasks have no tick or world ownership. Like FoliaAsyncScheduler
 * the timer only dispatches to workers. The host explicitly closes both
 * executors before releasing the native server handles.
 */
final class PluginAsyncScheduler implements AsyncScheduler, AutoCloseable {
    private static final int MAX_WORKERS = Math.clamp(
        Runtime.getRuntime().availableProcessors() * 4L, 16, 64);
    private final Set<Task> tasks = ConcurrentHashMap.newKeySet();
    private final ScheduledThreadPoolExecutor timer = new ScheduledThreadPoolExecutor(1,
        Thread.ofPlatform().name("Folia Async Scheduler Thread Timer").daemon().priority(Thread.NORM_PRIORITY + 1).factory());
    private final ThreadPoolExecutor workers = new ThreadPoolExecutor(
        MAX_WORKERS, MAX_WORKERS, 30, TimeUnit.SECONDS,
        new LinkedBlockingQueue<>(), Thread.ofPlatform().name("Folia Async Scheduler Thread #", 1)
            .daemon().priority(Thread.NORM_PRIORITY - 1).factory());
    private boolean closed;

    PluginAsyncScheduler() {
        timer.setRemoveOnCancelPolicy(true);
        workers.allowCoreThreadTimeOut(true);
    }

    @Override public ScheduledTask runNow(Plugin plugin, Consumer<ScheduledTask> task) {
        return submit(plugin, task, -1, -1);
    }

    @Override public ScheduledTask runDelayed(Plugin plugin, Consumer<ScheduledTask> task, long delay, TimeUnit unit) {
        Objects.requireNonNull(plugin, "Plugin may not be null");
        Objects.requireNonNull(task, "Task may not be null");
        Objects.requireNonNull(unit, "Time unit may not be null");
        if (delay < 0) throw new IllegalArgumentException("Delay may not be < 0");
        return submit(plugin, task, unit.toNanos(delay), -1);
    }

    @Override public ScheduledTask runAtFixedRate(Plugin plugin, Consumer<ScheduledTask> task,
                                                  long initialDelay, long period, TimeUnit unit) {
        Objects.requireNonNull(plugin, "Plugin may not be null");
        Objects.requireNonNull(task, "Task may not be null");
        Objects.requireNonNull(unit, "Time unit may not be null");
        if (initialDelay < 0) throw new IllegalArgumentException("Initial delay may not be < 0");
        if (period <= 0) throw new IllegalArgumentException("Period may not be <= 0");
        return submit(plugin, task, unit.toNanos(initialDelay), unit.toNanos(period));
    }

    private Task submit(Plugin plugin, Consumer<ScheduledTask> callback, long delay, long period) {
        Objects.requireNonNull(plugin, "Plugin may not be null");
        Objects.requireNonNull(callback, "Task may not be null");
        if (!plugin.isEnabled())
            throw new IllegalPluginAccessException("Plugin attempted to register task while disabled");
        var task = new Task(plugin, callback, period);
        synchronized (this) {
            if (closed) throw new IllegalPluginAccessException("Async scheduler is closed");
            synchronized (task) {
                tasks.add(task);
                try {
                    if (delay < 0) workers.execute(task);
                    else task.arm(delay, System.nanoTime());
                } catch (RuntimeException | Error failure) {
                    task.cancel();
                    throw failure;
                }
            }
        }
        if (!plugin.isEnabled()) task.cancel();
        return task;
    }

    @Override public void cancelTasks(Plugin plugin) {
        Objects.requireNonNull(plugin, "Plugin may not be null");
        for (var task : tasks) if (task.plugin == plugin) task.cancel();
    }

    @Override public void close() {
        synchronized (this) {
            if (closed) return;
            closed = true;
        }
        // Cancelling a running repeater suppresses its next execution. The
        // current invocation, including any FFM calls, must finish normally.
        for (Task task : tasks) task.cancel();
        timer.close();
        workers.close();
    }

    private final class Task implements ScheduledTask, Runnable {
        final Plugin plugin;
        final long period;
        private Consumer<ScheduledTask> callback;
        private ScheduledFuture<?> wakeup;
        private long target;
        private ExecutionState state = ExecutionState.IDLE;

        Task(Plugin plugin, Consumer<ScheduledTask> callback, long period) {
            this.plugin = plugin;
            this.callback = callback;
            this.period = period;
        }

        @Override public Plugin getOwningPlugin() { return plugin; }
        @Override public boolean isRepeatingTask() { return period > 0; }
        @Override public synchronized ExecutionState getExecutionState() { return state; }

        private void arm(long delay, long now) {
            state = ExecutionState.IDLE;
            target = now + delay;
            wakeup = timer.schedule(this::dispatch, delay, TimeUnit.NANOSECONDS);
        }

        private synchronized void dispatch() {
            if (state != ExecutionState.IDLE) return;
            wakeup = null;
            workers.execute(this);
        }

        private void finish(ExecutionState terminal) {
            state = terminal;
            callback = null;
            tasks.remove(this);
        }

        @Override public synchronized CancelledState cancel() {
            return switch (state) {
                case IDLE -> {
                    if (wakeup != null) wakeup.cancel(false);
                    wakeup = null;
                    finish(ExecutionState.CANCELLED);
                    yield CancelledState.CANCELLED_BY_CALLER;
                }
                case RUNNING -> {
                    if (!isRepeatingTask()) yield CancelledState.RUNNING;
                    state = ExecutionState.CANCELLED_RUNNING;
                    yield CancelledState.NEXT_RUNS_CANCELLED;
                }
                case CANCELLED_RUNNING -> CancelledState.NEXT_RUNS_CANCELLED_ALREADY;
                case CANCELLED -> CancelledState.CANCELLED_ALREADY;
                case FINISHED -> CancelledState.ALREADY_EXECUTED;
            };
        }

        @Override public void run() {
            synchronized (this) {
                if (state != ExecutionState.IDLE) return;
                state = ExecutionState.RUNNING;
            }
            try {
                callback.accept(this);
            } catch (Throwable failure) {
                plugin.getLogger().log(Level.WARNING,
                    "Async task for " + plugin.getDescription().getFullName() + " generated an exception", failure);
            } finally {
                synchronized (this) {
                    if (!isRepeatingTask()) finish(ExecutionState.FINISHED);
                    else if (state == ExecutionState.CANCELLED_RUNNING) finish(ExecutionState.CANCELLED);
                    else {
                        // Retain cadence without overlapping executions or
                        // building up a backlog when a callback overruns.
                        long now = System.nanoTime();
                        arm(Math.max(0L, target + period - now), now);
                    }
                }
            }
        }
    }
}
