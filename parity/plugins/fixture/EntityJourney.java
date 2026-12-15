package fixture;

import io.papermc.paper.threadedregions.scheduler.EntityScheduler;
import io.papermc.paper.threadedregions.scheduler.ScheduledTask;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import org.bukkit.Bukkit;
import org.bukkit.entity.Player;
import org.bukkit.plugin.Plugin;

/** One entity scheduler, retained across a real teleport and disconnect. */
final class EntityJourney {
    private final Plugin plugin;
    private final EntityScheduler queue;
    private final AtomicInteger unexpected = new AtomicInteger();
    private final Runnable never = unexpected::incrementAndGet;
    private final CompletableFuture<String> executed = new CompletableFuture<>();
    private final CompletableFuture<String> next = new CompletableFuture<>();
    private final CompletableFuture<String> origin = new CompletableFuture<>();
    private final CompletableFuture<String> destination = new CompletableFuture<>();
    private final CompletableFuture<String> delayed = new CompletableFuture<>();
    private final CompletableFuture<String> retired = new CompletableFuture<>();
    private final CompletableFuture<String> last = new CompletableFuture<>();
    private final ScheduledTask repeat;
    private final ScheduledTask cancelled;
    private final ScheduledTask pending;

    EntityJourney(Plugin plugin, Player player) {
        this.plugin = plugin;
        queue = player.getScheduler();
        var world = player.getWorld();
        if (!queue.execute(plugin, () -> executed.complete("execute " + Bukkit.isOwnedByCurrentRegion(player)),
            never, -2)) throw new AssertionError("Entity execute rejected");
        queue.run(plugin, task -> next.complete("next " + task.getExecutionState() + " "
            + (task.getOwningPlugin() == plugin)), never);
        repeat = queue.runAtFixedRate(plugin, task -> {
            boolean here = Bukkit.isOwnedByCurrentRegion(player);
            boolean west = Bukkit.isOwnedByCurrentRegion(world, 2, 2);
            boolean east = Bukkit.isOwnedByCurrentRegion(world, 98, 2);
            if (west) {
                origin.complete("origin " + here + " " + east + " " + task.isRepeatingTask());
            } else {
                destination.complete("destination " + here + " " + east + " " + task.cancel());
                queue.runDelayed(plugin, later -> delayed.complete("arrival "
                    + Bukkit.isOwnedByCurrentRegion(player) + " " + Bukkit.isOwnedByCurrentRegion(world, 2, 2)
                    + " " + world.getBlockAt(1578, 63, 40).getType()), never, 2);
            }
        }, never, 1, 1);
        cancelled = queue.runDelayed(plugin, task -> never.run(), never, 12_000);
        if (cancelled.cancel() != ScheduledTask.CancelledState.CANCELLED_BY_CALLER) {
            throw new AssertionError("Entity cancellation failed");
        }
        pending = queue.runDelayed(plugin, task -> never.run(), () ->
            retired.complete("retired " + Bukkit.isOwnedByCurrentRegion(player)
                + " " + Bukkit.isOwnedByCurrentRegion(world, 98, 2)), 12_000);
        if (!queue.execute(plugin, never, () -> last.complete("removed "
            + Bukkit.isOwnedByCurrentRegion(player) + " " + Bukkit.isGlobalTickThread()), 12_000)) {
            throw new AssertionError("Missing retirement callback");
        }
    }

    List<String> origin() {
        CompletableFuture.allOf(executed, next, origin).orTimeout(10, TimeUnit.SECONDS).join();
        return List.of(executed.join(), next.join(), origin.join());
    }

    List<String> destination() {
        CompletableFuture.allOf(destination, delayed).orTimeout(10, TimeUnit.SECONDS).join();
        return List.of(destination.join(), delayed.join(), repeat.getExecutionState().name());
    }

    List<String> disconnected() {
        CompletableFuture.allOf(retired, last).orTimeout(10, TimeUnit.SECONDS).join();
        boolean accepted = queue.execute(plugin, never, never, 1);
        boolean returnedNull = queue.run(plugin, task -> never.run(), never) == null;
        return List.of(retired.join(), last.join(), cancelled.getExecutionState().name(),
            pending.getExecutionState().name(), "after " + accepted + " " + returnedNull + " " + unexpected.get());
    }
}
