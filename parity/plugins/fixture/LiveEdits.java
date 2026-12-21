package fixture;

import io.papermc.paper.event.player.PlayerClientLoadedWorldEvent;
import io.papermc.paper.threadedregions.scheduler.ScheduledTask;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.event.EventHandler;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.block.BlockPlaceEvent;
import org.bukkit.plugin.java.JavaPlugin;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerQuitEvent;

/** Ordinary API-only listener, with no native helpers or protocol code. */
public final class LiveEdits extends JavaPlugin implements Listener {
    private final List<String> sessions = Collections.synchronizedList(new ArrayList<>());
    private volatile Player login;
    private final List<String> events = Collections.synchronizedList(new ArrayList<>());
    private final CompletableFuture<String> global = new CompletableFuture<>();
    private final CompletableFuture<String> immediate = new CompletableFuture<>();
    private final CompletableFuture<String> published = new CompletableFuture<>();
    private final CompletableFuture<String> nested = new CompletableFuture<>();
    private final CompletableFuture<String> delayed = new CompletableFuture<>();
    private ScheduledTask lateGlobal;
    private volatile ScheduledTask lateRegion;
    private String regionCancellation;
    private volatile EntityJourney journey;

    @Override public void onEnable() {
        var manager = getServer().getPluginManager();
        manager.registerEvents(new EditRules(events), this);
        manager.registerEvents(this, this);
        var scheduler = Bukkit.getGlobalRegionScheduler();
        var calls = new AtomicInteger();
        scheduler.runAtFixedRate(this, task -> {
            if (calls.incrementAndGet() == 2) {
                global.complete("global " + Bukkit.isPrimaryThread() + " " + Bukkit.isGlobalTickThread()
                    + " " + task.isRepeatingTask() + " " + task.cancel());
            }
        }, 1, 1);
        lateGlobal = scheduler.runDelayed(this, ignored -> events.add("late global"), 12_000);
    }

    private void record(String kind, Player player, int x) {
        sessions.add(kind + " " + player.getName() + " " + Bukkit.isOwnedByCurrentRegion(player)
            + " " + Bukkit.isOwnedByCurrentRegion(player.getWorld(), x, 2)
            + " " + (login == player && player.isOnline() && Bukkit.getPlayer(player.getUniqueId()) == player)
            + " " + (Bukkit.isPrimaryThread() && Bukkit.getOnlinePlayers().contains(player)));
    }

    @EventHandler public void onJoin(PlayerJoinEvent event) {
        login = event.getPlayer();
        record("join", login, 2);
    }

    @EventHandler public void onLoaded(PlayerClientLoadedWorldEvent event) {
        record("loaded " + event.isTimeout(), event.getPlayer(), 2);
    }

    @EventHandler public void onQuit(PlayerQuitEvent event) {
        record("quit", event.getPlayer(), 98);
    }

    public List<String> lifecycle() {
        return List.copyOf(sessions);
    }

    @EventHandler(priority = EventPriority.NORMAL)
    public void place(BlockPlaceEvent event) {
        var before = event.getBlockReplacedState();
        var placed = event.getBlockPlaced();
        if (!before.isPlaced()) {
            throw new AssertionError("Replaced state must be placed");
        }
        if (!before.getWorld().equals(placed.getWorld()) || !before.getBlock().equals(placed)) {
            throw new AssertionError("Replaced state must refer to the placement block and world");
        }
        events.add("held " + event.getPlayer().getName() + " " + event.getItemInHand().getAmount());
    }

    @EventHandler(priority = EventPriority.NORMAL)
    public void destroy(BlockBreakEvent event) {
        var block = event.getBlock();
        var chunk = block.getChunk();
        events.add("owner " + event.getPlayer().getUniqueId() + " "
            + Bukkit.isOwnedByCurrentRegion(block.getWorld(), chunk.getX(), chunk.getZ()));
        if (!event.isCancelled()) {
            followBreak(block);
            journey = new EntityJourney(this, event.getPlayer());
        }
    }

    private static boolean denied(Block block) {
        try {
            block.getType();
            return false;
        } catch (IllegalStateException expected) {
            return true;
        }
    }

    private void followBreak(Block broken) {
        var world = broken.getWorld();
        int cx = broken.getX() >> 4, cz = broken.getZ() >> 4;
        var region = Bukkit.getRegionScheduler();
        lateRegion = region.runDelayed(this, world, cx, cz, ignored -> events.add("late region"), 12_000);
        region.execute(this, world, cx, cz, () ->
            immediate.complete("immediate " + Bukkit.isOwnedByCurrentRegion(world, cx, cz) + " "
                + world.getChunkAt(cx + 1, cz).getBlock(0, 63, 0).getType()));
        // Event dispatch precedes the write. Publication is a later owner
        // operation, so inspect each tick until the committed state appears.
        region.runAtFixedRate(this, world, cx, cz, task -> {
            if (broken.getType() != Material.AIR) return;
            var stone = world.getBlockAt(broken.getX(), broken.getY() + 1, broken.getZ() + 1);
            var distant = world.getBlockAt(broken.getX() + 1536, broken.getY(), broken.getZ());
            // The server retains a neighboring column beyond the client's two-chunk send radius.
            int outsideViewX = cx + 3;
            var outsideView = world.getBlockAt(outsideViewX << 4, broken.getY(), broken.getZ());
            published.complete("published " + Bukkit.isPrimaryThread() + " " + Bukkit.isGlobalTickThread()
                + " " + broken.getType() + " " + stone.getType()
                + " distant-owned=" + Bukkit.isOwnedByCurrentRegion(distant)
                + " distant-denied=" + denied(distant)
                + " outside-view-loaded=" + world.isChunkLoaded(outsideViewX, cz)
                + " outside-view-owned=" + Bukkit.isOwnedByCurrentRegion(world, outsideViewX, cz)
                + " outside-view-visible=" + !world.getPlayersSeeingChunk(outsideViewX, cz).isEmpty()
                + " outside-view-type=" + outsideView.getType()
                + " " + task.cancel());
            Bukkit.getGlobalRegionScheduler().run(this, inner -> {
                nested.complete("nested " + Bukkit.isGlobalTickThread() + " "
                    + Bukkit.isOwnedByCurrentRegion(world, cx, cz) + " " + denied(stone));
                region.runDelayed(this, world, cx, cz, last ->
                    delayed.complete("delayed " + last.getExecutionState() + " "
                        + Bukkit.isOwnedByCurrentRegion(world, cx, cz) + " " + stone.getType()), 2);
            });
        }, 1, 1);
    }

    // Called by the test host on the TCP client thread, never on a tick worker.
    public List<String> awaitTasks() {
        CompletableFuture.allOf(global, immediate, published, nested, delayed)
            .orTimeout(10, TimeUnit.SECONDS).join();
        return List.of(global.join(), immediate.join(), published.join(), nested.join(), delayed.join());
    }

    public List<String> awaitOrigin() {
        return journey.origin();
    }

    public List<String> awaitDestination() {
        return journey.destination();
    }

    public List<String> awaitDisconnect() {
        return journey.disconnected();
    }

    @Override public void onDisable() {
        if (lateRegion != null) regionCancellation = lateRegion.cancel().name();
    }

    public List<String> cancellations() {
        return List.of(regionCancellation, lateRegion.getExecutionState().name(), lateGlobal.getExecutionState().name());
    }

    public List<String> snapshot() {
        return List.copyOf(events);
    }
}
