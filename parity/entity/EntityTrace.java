import io.papermc.paper.threadedregions.EntityScheduler.EntitySchedulerTickList;
import io.papermc.paper.threadedregions.scheduler.FoliaEntityScheduler;
import java.lang.reflect.Proxy;
import org.bukkit.craftbukkit.entity.CraftEntity;
import org.bukkit.plugin.Plugin;

/** Exercise the two compiled schedulers across an ownership change and removal. */
public class EntityTrace {
    private static int tick;
    private static int region = 1;

    private static void record(String event, Object value) {
        System.out.println("TRACE " + tick + " " + event + " " + value);
    }

    public static void main(String[] args) {
        var craft = new CraftEntity();
        var entity = craft.getHandleRaw();
        var queue = craft.taskScheduler;
        var api = new FoliaEntityScheduler(craft);
        var source = new EntitySchedulerTickList();
        var destination = new EntitySchedulerTickList();
        Plugin plugin = (Plugin) Proxy.newProxyInstance(Plugin.class.getClassLoader(),
            new Class<?>[]{ Plugin.class }, (proxy, method, values) -> {
                if (method.getName().equals("isEnabled")) return true;
                throw new AssertionError("Unexpected plugin call: " + method.getName());
            });

        entity.owned = false;
        record("queued", queue.scheduleOrExecute(e -> record("first", region)));
        entity.owned = true;
        queue.registerTo(source);
        api.execute(plugin, () -> {
            record("clamped", region);
            var result = queue.scheduleOrExecute(e -> record("nested", region));
            record("immediate", result == null);
        }, null, -4);
        var repeat = api.runAtFixedRate(plugin, task -> {
            record("repeat", region);
            if (tick == 1) {
                entity.owned = false;
            } else {
                record("stop", task.cancel());
                record("stopping", task.getExecutionState());
            }
        }, null, 1, 2);
        var peer = api.run(plugin, task -> record("interrupted", region), null);
        api.runDelayed(plugin, task -> record("destination", region), null, 2);
        var remove = api.runAtFixedRate(plugin, task -> {
            record("removing", task.getExecutionState());
            entity.removed = true;
            queue.retire();
            record("removed", queue.isRetiredOffThread());
        }, () -> record("unexpected", "self"), 4, 1);
        var due = api.runDelayed(plugin, task -> record("unexpected", "due"),
            () -> record("retireDue", region), 4);
        var future = api.runDelayed(plugin, task -> record("unexpected", "future"),
            () -> record("retireFuture", region), 7);
        var cancelled = api.runDelayed(plugin, task -> record("unexpected", "cancelled"),
            () -> record("unexpected", "cancelledRetire"), 7);
        record("cancel", cancelled.cancel());

        while (tick < 4) {
            ++tick;
            var list = region == 1 ? source : destination;
            for (var scheduled : list.getAllSchedulers()) scheduled.executeTick();
            if (!entity.owned) {
                queue.registerTo(destination);
                entity.owned = true;
                region = 2;
                if (source.getAllSchedulers().length != 0) throw new AssertionError("stale owner");
            }
            record("repeatState", repeat.getExecutionState());
            record("peerState", peer.getExecutionState());
        }
        record("removeState", remove.getExecutionState());
        record("dueState", due.getExecutionState());
        record("futureState", future.getExecutionState());
        record("after", api.execute(plugin, () -> {}, null, 1));
        if (destination.getAllSchedulers().length != 0) throw new AssertionError("still registered");
    }
}
