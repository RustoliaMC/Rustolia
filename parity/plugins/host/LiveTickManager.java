import io.canvasmc.canvas.region.RegionThreadingTickManager;
import io.papermc.paper.threadedregions.scheduler.ScheduledTask;
import java.util.Objects;
import java.util.HashSet;
import java.util.Set;
import java.util.concurrent.TimeUnit;
import org.bukkit.Server;
import org.bukkit.ServerTickManager;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.plugin.Plugin;

final class LiveTickManager implements ServerTickManager {
    private final Server server;
    private final Plugin owner;
    private final Set<Plugin> pauseBlockers = new HashSet<>();
    private boolean observedFrozen;
    private boolean observedSprinting;
    private boolean emptyPaused;
    private long emptySince;
    private long observedTick;
    private float rate = 20.0F;
    private boolean frozen;
    private boolean sprinting;
    private int ticks;
    private long startedAt = -1;
    private ScheduledTask finish;
    private long generation;

    LiveTickManager(Server server, Plugin owner) {
        this.server = server;
        this.owner = owner;
    }

    private RegionThreadingTickManager manager() {
        return server.getRegionThreadingTickRateManager();
    }

    void startObserving() {
        server.getGlobalRegionScheduler().runAtFixedRate(owner, task -> observe(), 1, 1);
    }

    private synchronized void observe() {
        var global = manager().getGlobalRegionHandle();
        observedTick++;
        observedFrozen = !global.doesRunGameElements();
        observedSprinting = global.isSprinting();
        pauseBlockers.removeIf(plugin -> !plugin.isEnabled());
        int timeout = server.getPauseWhenEmptyTime();
        boolean canPause = timeout > 0 && server.getOnlinePlayers().isEmpty() && pauseBlockers.isEmpty();
        long now = System.nanoTime();
        if (!canPause) emptySince = 0;
        else if (emptySince == 0) emptySince = now;
        boolean pause = canPause && now - emptySince >= TimeUnit.SECONDS.toNanos(timeout);
        if (pause != emptyPaused) {
            emptyPaused = pause;
            if (ticks == 0) {
                if (frozen || emptyPaused) global.pause();
                else global.play();
            }
        }
    }

    synchronized boolean isPaused() { return emptyPaused; }

    synchronized void allowPausing(Plugin plugin, boolean allow) {
        Objects.requireNonNull(plugin, "plugin");
        if (allow) pauseBlockers.remove(plugin);
        else pauseBlockers.add(plugin);
    }

    @Override public synchronized float getTickRate() {
        var manager = manager();
        return manager == null ? rate : manager.getTickRate();
    }

    @Override public synchronized void setTickRate(float value) {
        if (!(value >= 1 && value <= 10000)) throw new IllegalArgumentException("Tick rate must be between 1 and 10000");
        var manager = manager();
        if (manager != null) manager.setTickRate(value);
        rate = value;
    }

    @Override public synchronized boolean isFrozen() {
        return !sprinting && (frozen || ticks == 0 && observedFrozen);
    }

    @Override public synchronized boolean isRunningNormally() {
        return !isFrozen() || isStepping();
    }

    @Override public synchronized void setFrozen(boolean value) {
        cancel();
        var manager = manager();
        if (manager != null) {
            var global = manager.getGlobalRegionHandle();
            if (value || emptyPaused) global.pause();
            else global.play();
        }
        frozen = value;
        observedFrozen = value || emptyPaused;
    }

    @Override public synchronized boolean isStepping() { return ticks > 0 && !sprinting; }

    @Override public synchronized int getFrozenTicksToRun() {
        if (!isStepping()) return 0;
        return startedAt < 0 ? ticks : (int) Math.max(0, ticks - (observedTick - startedAt));
    }

    @Override public synchronized boolean isSprinting() {
        return sprinting || observedSprinting;
    }

    @Override public synchronized boolean stepGameIfFrozen(int count) {
        if (count <= 0 || !isFrozen() || isSprinting()) return false;
        start(count, false);
        return true;
    }

    @Override public synchronized boolean requestGameToSprint(int count) {
        if (count <= 0) return false;
        boolean wasSprinting = isSprinting();
        start(count, true);
        return wasSprinting;
    }

    private void start(int count, boolean sprint) {
        cancel();
        ticks = count;
        sprinting = sprint;
        if (manager() == null) return;
        long request = generation;
        server.getGlobalRegionScheduler().run(owner, task -> begin(request, count, sprint));
    }

    private synchronized void begin(long request, int count, boolean sprint) {
        if (request != generation) return;
        var global = manager().getGlobalRegionHandle();
        global.play();
        if (sprint) global.sprint(count);
        startedAt = observedTick;
        finish = server.getGlobalRegionScheduler().runDelayed(owner, task -> complete(request), count);
    }

    private synchronized void complete(long request) {
        if (request != generation) return;
        finish = null;
        cancel();
    }

    @Override public synchronized boolean stopStepping() {
        if (!isStepping()) return false;
        cancel();
        return true;
    }

    @Override public synchronized boolean stopSprinting() {
        if (!isSprinting()) return false;
        if (ticks == 0 && manager() != null) manager().getGlobalRegionHandle().walk();
        observedSprinting = false;
        cancel();
        return true;
    }

    private void cancel() {
        generation++;
        if (finish != null) {
            finish.cancel();
            finish = null;
        }
        var manager = manager();
        if (ticks != 0 && manager != null) {
            var global = manager.getGlobalRegionHandle();
            if (sprinting) global.walk();
            if (frozen || emptyPaused) global.pause();
        }
        ticks = 0;
        sprinting = false;
        startedAt = -1;
    }

    @Override public boolean isFrozen(Entity entity) {
        Objects.requireNonNull(entity, "entity");
        if (entity instanceof Player || entity.getPassengers().stream().anyMatch(Player.class::isInstance)) return false;
        var manager = manager();
        if (manager != null && server.isOwnedByCurrentRegion(entity)) {
            try {
                return !manager.getHandleAt(entity.getChunk()).doesRunGameElements();
            } catch (IllegalStateException | NullPointerException unavailable) {
                // A callback may expose an entity before its region is mounted.
            }
        }
        return isFrozen() && !isStepping() && !isSprinting();
    }
}
