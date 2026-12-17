import io.papermc.paper.threadedregions.scheduler.ScheduledTask;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import org.bukkit.plugin.Plugin;

import static org.mockito.Mockito.*;

final class PluginAsyncSchedulerTest {
    private static Plugin plugin(String name) {
        var plugin = mock(Plugin.class, withSettings().stubOnly());
        when(plugin.getName()).thenReturn(name);
        when(plugin.isEnabled()).thenReturn(true);
        return plugin;
    }

    private static void await(CountDownLatch latch) {
        try {
            if (!latch.await(5, TimeUnit.SECONDS)) throw new AssertionError("Async scheduler probe timed out");
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
            throw new AssertionError(error);
        }
    }

    private static void rejected(Runnable submit) {
        try {
            submit.run();
            throw new AssertionError("Async scheduler admitted excess work");
        } catch (RejectedExecutionException expected) {
            if (!expected.getMessage().contains("capacity")) throw expected;
        }
    }

    private static void released(ScheduledTask task) throws ReflectiveOperationException {
        for (var member : new String[] { "plugin", "callback", "wakeup" }) {
            var field = task.getClass().getDeclaredField(member);
            field.setAccessible(true);
            if (field.get(task) != null) throw new AssertionError("Cancelled async task retained " + member);
        }
    }

    static void verify() throws ReflectiveOperationException {
        var a = plugin("Capacity A");
        var b = plugin("Capacity B");
        var c = plugin("Capacity C");
        var running = new CountDownLatch(1);
        var release = new CountDownLatch(1);
        var unexpected = new AtomicInteger();
        var scheduler = new PluginAsyncScheduler(1, 3, 2);
        try {
            scheduler.runNow(a, task -> {
                running.countDown();
                while (release.getCount() != 0) {
                    try {
                        release.await();
                    } catch (InterruptedException ignored) {
                        // Represent a callback that ignores shutdown interruption.
                    }
                }
            });
            await(running);
            var delayed = scheduler.runDelayed(a, task -> unexpected.incrementAndGet(), 1, TimeUnit.DAYS);
            rejected(() -> scheduler.runNow(a, task -> unexpected.incrementAndGet()));
            var queued = scheduler.runNow(b, task -> unexpected.incrementAndGet());
            rejected(() -> scheduler.runNow(c, task -> unexpected.incrementAndGet()));
            delayed.cancel();
            released(delayed);
            queued.cancel();
            released(queued);
            var shutdownQueued = scheduler.runNow(c, task -> unexpected.incrementAndGet());
            long start = System.nanoTime();
            scheduler.close();
            if (System.nanoTime() - start > TimeUnit.SECONDS.toNanos(4)
                || shutdownQueued.getExecutionState() != ScheduledTask.ExecutionState.CANCELLED) {
                throw new AssertionError("Shutdown stalled or left queued async work");
            }
            released(shutdownQueued);
        } finally {
            release.countDown();
            scheduler.close();
        }
        try (var repeater = new PluginAsyncScheduler(2, 4, 4)) {
            var entered = new CountDownLatch(1);
            var finish = new CountDownLatch(1);
            var invocations = new AtomicInteger();
            var task = repeater.runAtFixedRate(a, current -> {
                invocations.incrementAndGet();
                entered.countDown();
                await(finish);
            }, 0, 1, TimeUnit.MILLISECONDS);
            try {
                await(entered);
                var freeWorker = new CountDownLatch(1);
                repeater.runDelayed(b, ignored -> freeWorker.countDown(), 30, TimeUnit.MILLISECONDS);
                await(freeWorker);
                if (invocations.get() != 1 || task.cancel() != ScheduledTask.CancelledState.NEXT_RUNS_CANCELLED) {
                    throw new AssertionError("Repeating task overlapped or failed to cancel");
                }
                released(task);
            } finally {
                finish.countDown();
            }
        }
        if (unexpected.get() != 0) throw new AssertionError("Cancelled async work ran");
    }
}
