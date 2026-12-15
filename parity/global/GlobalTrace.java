import io.papermc.paper.threadedregions.scheduler.FoliaGlobalRegionScheduler;
import io.papermc.paper.threadedregions.scheduler.ScheduledTask;
import java.lang.reflect.Proxy;
import org.bukkit.plugin.Plugin;

/** Trace the compiled global scheduler without starting Bukkit or a world. */
public class GlobalTrace {
    private static int tick;

    private static void record(String event, Object value) {
        System.out.println("TRACE " + tick + " " + event + " " + value);
    }

    public static void main(String[] args) {
        var scheduler = new FoliaGlobalRegionScheduler();
        Plugin plugin = (Plugin) Proxy.newProxyInstance(Plugin.class.getClassLoader(),
            new Class<?>[]{ Plugin.class }, (proxy, method, values) -> {
                if (method.getName().equals("isEnabled")) return true;
                throw new AssertionError("Unexpected plugin call: " + method.getName());
            });

        var repeat = scheduler.runAtFixedRate(plugin, task -> {
            record("repeat", task.getExecutionState());
            if (tick == 1) {
                scheduler.runDelayed(plugin, nested -> record("nested", nested.getExecutionState()), 2);
            } else {
                record("stop", task.cancel());
                record("stopping", task.getExecutionState());
                record("stopAgain", task.cancel());
            }
        }, 1, 2);
        var once = scheduler.run(plugin, task -> record("once", task.cancel()));
        scheduler.runDelayed(plugin, task -> record("later", task.getExecutionState()), 3);
        var cancelled = scheduler.run(plugin, task -> record("unexpected", task.getExecutionState()));
        record("cancel", cancelled.cancel());
        record("cancelAgain", cancelled.cancel());
        while (tick < 5) {
            ++tick;
            scheduler.tick();
            record("repeatState", repeat.getExecutionState());
            record("onceState", once.getExecutionState());
        }
        record("cancelAfter", repeat.cancel());
        record("onceAfter", once.cancel());
    }
}
