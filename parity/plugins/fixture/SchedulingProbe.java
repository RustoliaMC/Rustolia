package fixture;

import io.papermc.paper.threadedregions.scheduler.ScheduledTask;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import org.bukkit.Axis;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.block.data.Orientable;
import org.bukkit.plugin.IllegalPluginAccessException;
import org.bukkit.plugin.java.JavaPlugin;

/** An ordinary API consumer. The same JAR runs on both scheduler pairs. */
public final class SchedulingProbe extends JavaPlugin {
    private final List<String> events = Collections.synchronizedList(new ArrayList<>());
    private final EditRules rules = new EditRules(events);
    private ScheduledTask once, repeating, late, globalOnce, globalRepeat;
    private ScheduledTask east, globalRun, globalDelayed, globalActive;
    private final CompletableFuture<String> remote = new CompletableFuture<>();
    private final AtomicInteger calls = new AtomicInteger();
    private final AtomicInteger globalCalls = new AtomicInteger();

    private static boolean denied(Runnable operation) {
        try {
            operation.run();
            return false;
        } catch (IllegalStateException expected) {
            return true;
        }
    }

    private void checkDisabledRegistration() {
        try {
            getServer().getPluginManager().registerEvents(rules, this);
            events.add("accepted disabled listeners");
        } catch (IllegalPluginAccessException expected) {
            events.add("disabled listeners rejected");
        }
    }

    @Override
    public void onLoad() {
        events.add("load " + isEnabled() + " " + (getPlugin(getClass()) == this));
        checkDisabledRegistration();
        try {
            Bukkit.getGlobalRegionScheduler().run(this, unused -> events.add("before enable"));
            events.add("accepted before enable");
        } catch (IllegalPluginAccessException expected) {
            events.add("global before enable rejected");
        }
    }

    @Override
    public void onEnable() {
        events.add("enable " + isEnabled() + " " + getPluginMeta().isFoliaSupported());
        getServer().getPluginManager().registerEvents(rules, this);
        var world = Bukkit.getWorld("fixture");
        var region = Bukkit.getRegionScheduler();
        var west = world.getBlockAt(4, 64, 5);
        var previous = west.getType();
        west.setType(Material.STONE, false);
        events.add("west " + previous + " " + west.getType() + " " + (west.getWorld() == world));
        try {
            region.runDelayed(this, world, 0, 0, unused -> {}, 0);
            events.add("accepted zero delay");
        } catch (IllegalArgumentException expected) {
            events.add("invalid delay rejected");
        }
        try {
            region.runAtFixedRate(this, world, 0, 0, unused -> {}, 1, 0);
            events.add("accepted zero period");
        } catch (IllegalArgumentException expected) {
            events.add("invalid period rejected");
        }
        region.execute(this, world, 0, 0,
            () -> events.add("immediate " + Bukkit.isOwnedByCurrentRegion(world, 0, 0)));
        east = region.run(this, world, 96, 0, task -> {
            try {
                var block = world.getChunkAt(96, 0).getBlock(4, 64, 5);
                var initial = block.getType();
                block.setType(Material.GOLD_BLOCK, false);
                remote.complete("east " + Bukkit.isOwnedByCurrentRegion(world, 96, 0)
                    + " " + Bukkit.isOwnedByCurrentRegion(world, 0, 0)
                    + " " + Bukkit.isGlobalTickThread() + " " + world.getChunkAt(96, 0).getX()
                    + " " + task.getExecutionState() + " " + initial + " "
                    + world.getBlockAt(1540, 64, 5).getType() + " " + denied(west::getType));
            } catch (Throwable failure) {
                remote.completeExceptionally(failure);
            }
        });
        once = region.run(this, world, 0, 0, task -> {
            events.add(remote.orTimeout(10, TimeUnit.SECONDS).join());
            events.add("once " + world.getTime() + " " + task.getExecutionState() + " " + (task.getOwningPlugin() == this));
            events.add("owned " + Bukkit.isOwnedByCurrentRegion(world, 0, 0) + " "
                + Bukkit.isOwnedByCurrentRegion(world, 96, 0));
            events.add("read " + world.getChunkAt(7, 0).getX());
            var bottom = world.getChunkAt(7, 0).getBlock(15, -64, 15);
            bottom.setType(Material.DIAMOND_BLOCK, false);
            events.add("bottom " + bottom.getX() + " " + bottom.getY() + " " + bottom.getZ()
                + " " + world.getBlockAt(127, -64, 15).getType());
            events.add("west next " + world.getChunkAt(0, 0).getBlock(4, 64, 5).getType());
            west.setType(Material.OAK_LOG, false);
            var data = (Orientable) west.getBlockData();
            data.setAxis(Axis.X);
            events.add("copy " + ((Orientable) west.getBlockData()).getAxis());
            west.setBlockData(data, false);
            boolean denied = CompletableFuture.supplyAsync(() -> {
                if (Bukkit.isOwnedByCurrentRegion(world, 0, 0)) return false;
                try {
                    world.getChunkAt(7, 0);
                    return false;
                } catch (IllegalStateException expected) {
                    return true;
                }
            }).join();
            events.add("wrong thread rejected " + denied);
            events.add("async write rejected " + CompletableFuture.supplyAsync(() ->
                denied(() -> west.setType(Material.AIR, false))).join());
        });
        repeating = region.runAtFixedRate(this, world, 0, 0, task -> {
            int run = calls.incrementAndGet();
            events.add("repeat " + run + " " + world.getTime() + " " + task.isRepeatingTask());
            events.add("log " + west.getType() + " " + ((Orientable) west.getBlockData()).getAxis());
            if (run == 2) events.add("cancel " + task.cancel() + " " + task.cancel());
        }, 1, 1);
        late = region.runDelayed(this, world, 0, 0, task -> events.add("late"), 5);
        var global = Bukkit.getGlobalRegionScheduler();
        try {
            global.runDelayed(this, unused -> {}, 0);
            events.add("accepted global zero delay");
        } catch (IllegalArgumentException expected) {
            events.add("global delay rejected");
        }
        try {
            global.runAtFixedRate(this, unused -> {}, 1, 0);
            events.add("accepted global zero period");
        } catch (IllegalArgumentException expected) {
            events.add("global period rejected");
        }
        global.execute(this, () -> events.add("global execute " + Bukkit.isGlobalTickThread()
            + " " + Bukkit.isOwnedByCurrentRegion(world, 0, 0)));
        globalRun = global.run(this, task -> {
            events.add("global run " + task.getExecutionState() + " " + (task.getOwningPlugin() == this)
                + " " + task.cancel());
            events.add("global write rejected " + denied(() -> west.setType(Material.AIR, false)));
            global.run(this, nested -> events.add("global nested " + nested.getExecutionState()));
        });
        globalDelayed = global.runDelayed(this, task -> events.add("global delayed " + isEnabled()), 2);
        globalActive = global.runAtFixedRate(this, task -> {
            int run = globalCalls.incrementAndGet();
            events.add("global repeat " + run + " " + task.isRepeatingTask());
            if (run == 2) events.add("global cancel " + task.cancel() + " " + task.cancel());
        }, 1, 1);
        globalOnce = global.runDelayed(this, task -> events.add("late global once"), 4);
        globalRepeat = global.runAtFixedRate(this, task -> events.add("late global repeat"), 3, 1);
        region.runDelayed(this, world, 0, 0, task -> {
            events.add("disable requested " + world.getTime());
            getServer().getPluginManager().disablePlugin(this);
            checkDisabledRegistration();
            try {
                region.run(this, world, 0, 0, ignored -> events.add("after disable"));
                events.add("accepted after disable");
            } catch (IllegalPluginAccessException expected) {
                events.add("disabled registration rejected");
            }
            events.add("manager cancelled " + globalOnce.isCancelled() + " " + globalRepeat.isCancelled());
            try {
                global.execute(this, () -> events.add("global after disable"));
                events.add("accepted global after disable");
            } catch (IllegalPluginAccessException expected) {
                events.add("global after disable rejected");
            }
        }, 3);
    }

    @Override
    public void onDisable() {
        events.add("disable " + isEnabled() + " " + late.cancel());
    }

    public List<String> snapshot() {
        var trace = new ArrayList<>(events);
        for (var task : List.of(once, repeating, late, globalOnce, globalRepeat, east, globalRun, globalDelayed, globalActive)) {
            trace.add(task.getExecutionState().name());
        }
        return trace;
    }
}
