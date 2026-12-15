import ca.spottedleaf.concurrentutil.util.Priority;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.ChunkHolderManager;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.ChunkTaskScheduler;
import io.papermc.paper.threadedregions.RegionizedServer;
import io.papermc.paper.threadedregions.RegionizedTaskQueue;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.ThreadedRegionizer;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import io.papermc.paper.threadedregions.TickRegions.TickRegionData;
import io.papermc.paper.threadedregions.TickRegions.TickRegionSectionData;
import io.papermc.paper.threadedregions.scheduler.FoliaRegionScheduler;
import io.papermc.paper.threadedregions.scheduler.ScheduledTask;
import it.unimi.dsi.fastutil.objects.Reference2ReferenceOpenHashMap;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.FutureTask;
import java.util.logging.Logger;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.TicketType;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.plugin.Plugin;
import static org.mockito.Mockito.*;

/** The region worker is driven explicitly. The task queue, scheduler, deadline
 * storage and task handles are the compiled implementations from Canvas. */
public class LocationTrace {
    private static final int X = -1, Z = -18;
    private final Plugin plugin = mock(Plugin.class);
    private final CraftWorld world = mock(CraftWorld.class);
    private final ServerLevel level = mock(ServerLevel.class);
    private final FoliaRegionScheduler scheduler = new FoliaRegionScheduler();
    private final RegionizedTaskQueue queue = RegionizedServer.getInstance().taskQueue;
    private final ThreadedRegionizer<TickRegionData, TickRegionSectionData> grid;
    private int tick;
    private ScheduledTask repeat;

    private static void set(Object owner, String field, Object value) throws Exception {
        var member = owner.getClass().getDeclaredField(field);
        member.setAccessible(true);
        member.set(owner, value);
    }

    @SuppressWarnings("unchecked")
    LocationTrace() throws Exception {
        var server = mock(CraftServer.class);
        when(server.getLogger()).thenReturn(Logger.getLogger("Rustolia"));
        when(server.isOwnedByCurrentRegion(world, X, Z)).thenCallRealMethod();
        Bukkit.setServer(server);
        when(plugin.isEnabled()).thenReturn(true);
        when(world.getHandle()).thenReturn(level);
        when(level.moonrise$getRegionChunkShift()).thenReturn(4);
        var chunks = mock(ChunkTaskScheduler.class);
        set(chunks, "chunkHolderManager", mock(ChunkHolderManager.class));
        when(level.moonrise$getChunkTaskScheduler()).thenReturn(chunks);
        var queues = new RegionizedTaskQueue.WorldRegionTaskData(level);
        set(level, "taskQueueRegionData", queues);
        var handle = mock(TickRegionData.class, call -> switch (call.getMethod().getName()) {
            case "getOrCreateRegionizedData" -> call.callRealMethod();
            default -> RETURNS_DEFAULTS.answer(call);
        });
        set(handle, "regionizedData", new Reference2ReferenceOpenHashMap<>());
        var data = new RegionizedTaskQueue.RegionTaskQueueData(queues, handle);
        when(handle.getTaskQueueData()).thenReturn(data);
        ThreadedRegionizer.RegionCallbacks<TickRegionData, TickRegionSectionData> callbacks =
            mock(ThreadedRegionizer.RegionCallbacks.class);
        when(callbacks.createNewData(any())).thenReturn(handle);
        grid = new ThreadedRegionizer<>(8, 1.0 / 6.0, 1, 1, 4, level, callbacks);
        set(level, "regioniser", grid);
        grid.addChunk(X, Z);
    }

    private void record(String event) {
        Bootstrap.realStdoutPrintln("TRACE " + tick + " " + event);
    }

    private void submit() {
        if (Bukkit.isOwnedByCurrentRegion(world, X, Z)) throw new AssertionError();
        scheduler.run(plugin, world, X, Z, task -> record("external"));
        var cancelled = scheduler.runDelayed(plugin, world, X, Z, task -> record("unexpected"), 99);
        record("cancel " + cancelled.cancel());
        queue.queueTickTaskQueue(level, X, Z, () -> {
            record("tick-work");
            repeat = scheduler.runAtFixedRate(plugin, world, X, Z, task -> {
                record("repeat");
                if (tick == 2) {
                    scheduler.runDelayed(plugin, world, X, Z, nested -> record("nested"), 2);
                } else {
                    record("stop " + task.cancel());
                }
            }, 1, 2);
            scheduler.run(plugin, world, X, Z, task -> {
                record("once");
                scheduler.runDelayed(plugin, world, X, Z, nested -> record("peer"), 2);
            });
            // Another producer submits after drainTasks snapshots its budget.
            CompletableFuture.runAsync(() ->
                scheduler.run(plugin, world, X, Z, task -> record("late"))).join();
        }, Priority.HIGH);
        queue.queueChunkTask(level, X, Z, () -> {
            record("chunk-work");
            scheduler.runDelayed(plugin, world, X, Z, task -> record("chunk-delay"), 3);
        });
    }

    private void run() throws Exception {
        var region = grid.getRegionAtSynchronised(X, Z);
        var data = mock(RegionizedWorldData.class);
        set(data, "world", level);
        var job = new FutureTask<Void>(() -> {
            if (!region.tryMarkTicking(() -> false)) throw new AssertionError("Region busy");
            try {
                if (!Bukkit.isOwnedByCurrentRegion(world, X, Z)) throw new AssertionError();
                // MinecraftServer.tickServer drains work before ticking FoliaRegionScheduler.
                for (tick = 1; tick <= 5; ++tick) {
                    region.getData().getTaskQueueData().drainTasks();
                    scheduler.tick();
                    record("visit");
                    if (tick == 1) CompletableFuture.runAsync(this::submit).join();
                    if (repeat != null) record("state " + repeat.getExecutionState());
                }
                return null;
            } finally {
                region.markNotTicking();
            }
        });
        var owner = new TickRegionScheduler.TickThreadRunner(
            Thread.currentThread().getThreadGroup(), job, "Canvas location trace");
        owner.currentTickingRegion = region;
        owner.currentTickingWorldRegionizedData = data;
        owner.start();
        job.get();
        owner.join();

        // One shared section ticket. A cancelled off-owner submission must
        // not keep it until the original 99-tick deadline.
        var tickets = level.moonrise$getChunkTaskScheduler().chunkHolderManager;
        verify(tickets).addTicketAtLevel(TicketType.REGION_SCHEDULER_API_HOLD, -16, -32,
            ChunkHolderManager.MAX_TICKET_LEVEL, null);
        verify(tickets).removeTicketAtLevel(TicketType.REGION_SCHEDULER_API_HOLD, -16, -32,
            ChunkHolderManager.MAX_TICKET_LEVEL, null);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        new LocationTrace().run();
    }
}
