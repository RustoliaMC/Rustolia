import ca.spottedleaf.concurrentutil.executor.PrioritisedExecutor.PrioritisedTask;
import ca.spottedleaf.concurrentutil.util.Priority;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.ChunkHolderManager;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.ChunkTaskScheduler;
import io.papermc.paper.threadedregions.RegionizedTaskQueue;
import io.papermc.paper.threadedregions.RegionizedTaskQueue.RegionTaskQueueData;
import io.papermc.paper.threadedregions.ThreadedRegionizer;
import io.papermc.paper.threadedregions.ThreadedRegionizer.RegionCallbacks;
import io.papermc.paper.threadedregions.ThreadedRegionizer.ThreadedRegion;
import io.papermc.paper.threadedregions.TickRegions.TickRegionData;
import io.papermc.paper.threadedregions.TickRegions.TickRegionSectionData;
import it.unimi.dsi.fastutil.longs.Long2ReferenceOpenHashMap;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import static org.mockito.Mockito.*;

/** Run the compiled Canvas regionizer and both task queues with no live world. */
public class QueueTrace {
    private static final int WEST = -1, EAST = 95, BRIDGE = 47, Z = -1;
    private final ServerLevel world = mock(ServerLevel.class);
    private final RegionizedTaskQueue queue = new RegionizedTaskQueue();
    private final ThreadedRegionizer<TickRegionData, TickRegionSectionData> grid;

    private static void assign(Object owner, String name, Object value) throws Exception {
        var field = owner.getClass().getField(name);
        field.setAccessible(true);
        field.set(owner, value);
    }

    @SuppressWarnings("unchecked")
    QueueTrace() throws Exception {
        var scheduler = mock(ChunkTaskScheduler.class);
        assign(scheduler, "chunkHolderManager", mock(ChunkHolderManager.class));
        when(world.moonrise$getChunkTaskScheduler()).thenReturn(scheduler);
        var worldData = new RegionizedTaskQueue.WorldRegionTaskData(world);
        assign(world, "taskQueueRegionData", worldData);

        // TickRegionData normally also migrates live world state. Forward only
        // its queue calls to the package-private methods of the actual queues.
        var merge = RegionTaskQueueData.class.getDeclaredMethod("mergeInto", RegionTaskQueueData.class);
        var split = RegionTaskQueueData.class.getDeclaredMethod("split", ThreadedRegionizer.class, Long2ReferenceOpenHashMap.class);
        merge.setAccessible(true);
        split.setAccessible(true);
        RegionCallbacks<TickRegionData, TickRegionSectionData> callbacks = mock(RegionCallbacks.class);
        when(callbacks.createNewData(any())).thenAnswer(ignored -> {
            var handle = mock(TickRegionData.class);
            var tasks = new RegionTaskQueueData(worldData, handle);
            when(handle.getTaskQueueData()).thenReturn(tasks);
            doAnswer(call -> {
                ThreadedRegion<TickRegionData, TickRegionSectionData> target = call.getArgument(0);
                return merge.invoke(tasks, target.getData().getTaskQueueData());
            }).when(handle).mergeInto(any());
            doAnswer(call -> split.invoke(tasks, call.getArgument(0), call.getArgument(1)))
                .when(handle).split(any(), any(), any());
            return handle;
        });
        grid = new ThreadedRegionizer<>(8, 1.0 / 6.0, 1, 1, 4, world, callbacks);
        assign(world, "regioniser", grid);
        grid.addChunk(WEST, Z);
        grid.addChunk(EAST, Z);
    }

    private static void record(String action, Object value) {
        Bootstrap.realStdoutPrintln("TRACE " + action + " " + value);
    }

    private RegionTaskQueueData tasks(int x) {
        return grid.getRegionAtSynchronised(x, Z).getData().getTaskQueueData();
    }

    private PrioritisedTask tick(int x, String name, Priority priority) {
        return queue.queueTickTaskQueue(world, x, Z, () -> record("tick", name), priority);
    }

    private PrioritisedTask chunk(int x, String name, Priority priority) {
        return queue.queueChunkTask(world, x, Z, () -> record("chunk", name), priority);
    }

    private void run() {
        for (var priority : java.util.List.of(Priority.values()).reversed()) {
            if (priority != Priority.COMPLETING) tick(WEST, priority.name(), priority);
        }
        var changed = tick(WEST, "changed", Priority.NORMAL);
        tick(WEST, "peer", Priority.NORMAL);
        var cancelled = chunk(WEST, "cancelled", Priority.HIGHEST);
        record("lower", changed.lowerPriority(Priority.IDLE));
        record("lowerAgain", changed.lowerPriority(Priority.HIGH));
        record("raise", changed.raisePriority(Priority.HIGHER));
        record("raiseAgain", changed.raisePriority(Priority.LOW));
        record("set", changed.setPriority(Priority.NORMAL));
        record("same", changed.setPriority(Priority.NORMAL));
        record("cancel", cancelled.cancel());
        record("cancelAgain", cancelled.cancel());
        record("cancelled", cancelled.getPriority());
        record("chunkPoll", tasks(WEST).executeChunkTask());
        chunk(WEST, "first", Priority.NORMAL);
        chunk(WEST, "second", Priority.NORMAL);
        chunk(EAST, "target", Priority.NORMAL);
        tick(EAST, "target", Priority.NORMAL);

        // Holding the eastern region guarantees it survives the bridge merge.
        var east = grid.getRegionAtSynchronised(EAST, Z);
        if (!east.tryMarkTicking(() -> false)) throw new AssertionError();
        grid.addChunk(BRIDGE, Z);
        east.markNotTicking();
        record("ready", tasks(EAST).hasTasks());
        tasks(EAST).drainTasks();
        record("after", changed.getPriority());
        record("cancelAfter", changed.cancel());
        record("changeAfter", changed.setPriority(Priority.HIGH));
        record("empty", tasks(EAST).hasTasks());

        var moved = tick(WEST, "moved", Priority.IDLE);
        tick(WEST, "west", Priority.HIGH);
        tick(EAST, "east", Priority.NORMAL);
        chunk(EAST, "east", Priority.HIGH);
        chunk(WEST, "west", Priority.LOW);
        grid.removeChunk(BRIDGE, Z);
        if (!east.tryMarkTicking(() -> false)) throw new AssertionError();
        east.markNotTicking();
        record("reroute", moved.raisePriority(Priority.BLOCKING));
        tasks(EAST).drainTasks();
        tasks(WEST).drainTasks();

        queue.queueTickTaskQueue(world, WEST, Z, () -> {
            record("tick", "outer");
            tick(WEST, "inner", Priority.BLOCKING);
        });
        tasks(WEST).drainTasks();
        record("pending", tasks(WEST).hasTasks());
        record("executed", tasks(WEST).executeTickTask());
        record("exhausted", tasks(WEST).executeTickTask());
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        new QueueTrace().run();
    }
}
