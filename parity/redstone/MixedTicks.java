import ca.spottedleaf.moonrise.common.util.TickThread;
import io.canvasmc.canvas.WorldConfig;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import java.io.BufferedWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LeavesBlock;
import net.minecraft.world.level.block.ObserverBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.redstone.CollectingNeighborUpdater;
import net.minecraft.world.level.redstone.NeighborUpdater;
import net.minecraft.world.ticks.LevelChunkTicks;
import net.minecraft.world.ticks.LevelTicks;
import net.minecraft.world.ticks.ScheduledTick;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockRedstoneEvent;
import static org.mockito.Mockito.*;

/** One sparse loaded chunk. Two powered observers face isolated leaves.
 * Run actual block ticks, shape callbacks and the collecting neighbor updater. */
public final class MixedTicks {
    private final Map<BlockPos, BlockState> cells = new HashMap<>();
    private final StringBuilder writes = new StringBuilder(), edges = new StringBuilder();
    private final WorldConfig config = mock(WorldConfig.class);
    private final RegionizedWorldData region = mock(RegionizedWorldData.class);
    private final LevelChunk loaded = mock(LevelChunk.class);
    private final RandomSource random = RandomSource.create(0);
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(this::answer));
    private final CollectingNeighborUpdater neighbors = new CollectingNeighborUpdater(level, 1_000_000);
    private final LevelTicks<Block> ticks = new LevelTicks<>(key -> true, level, true);
    private final LevelChunkTicks<Block> queue = new LevelChunkTicks<>();
    private long now, order;

    private MixedTicks() {
        config.farming = new WorldConfig.Farming();
        when(region.getBlockLevelTicks()).thenReturn(ticks);
        ticks.addContainer(new ChunkPos(2, 2), queue);
        for (int x : new int[]{36, 41}) {
            var pos = new BlockPos(x, 65, 39);
            cells.put(pos, Blocks.OBSERVER.defaultBlockState().setValue(ObserverBlock.FACING, Direction.EAST)
                .setValue(ObserverBlock.POWERED, true));
            cells.put(pos.east(), Blocks.OAK_LEAVES.defaultBlockState().setValue(LeavesBlock.DISTANCE, 1));
        }
    }

    private BlockState get(BlockPos p) {
        return cells.getOrDefault(p, Blocks.AIR.defaultBlockState());
    }

    private Object answer(org.mockito.invocation.InvocationOnMock c) throws Throwable {
        return switch (c.getMethod().getName()) {
            case "getBlockState", "getBlockStateIfLoaded" -> get(c.getArgument(0));
            case "getChunkIfLoaded" -> loaded;
            case "getCurrentWorldData" -> region;
            case "getRandom" -> random;
            case "canvasConfig" -> config;
            case "getBlockTicks" -> ticks;
            case "enabledFeatures" -> FeatureFlags.DEFAULT_FLAGS;
            case "scheduleTick" -> {
                Block type = c.getArgument(1);
                ticks.schedule(new ScheduledTick<>(type, c.getArgument(0), now + (int)c.getArgument(2), order++));
                yield null;
            }
            case "neighborShapeChanged" -> {
                neighbors.shapeUpdate(c.getArgument(0), c.getArgument(3), c.getArgument(1),
                    c.getArgument(2), c.getArgument(4), c.getArgument(5));
                yield null;
            }
            case "neighborChanged" -> {
                neighbors.neighborChanged(c.getArgument(0), c.getArgument(1), c.getArgument(2));
                yield null;
            }
            case "updateNeighborsAtExceptFromFacing" -> {
                neighbors.updateNeighborsAtExceptFromFacing(c.getArgument(0), c.getArgument(1),
                    c.getArgument(2), c.getArgument(3));
                yield null;
            }
            case "setBlockAndUpdate" -> c.callRealMethod();
            case "setBlock" -> {
                BlockPos pos = c.getArgument(0);
                BlockState next = c.getArgument(1);
                int flags = c.getArgument(2);
                var old = cells.put(pos.immutable(), next);
                if (old == next) yield false;
                if (old == null || !old.is(next.getBlock())) throw new AssertionError(pos);
                writes.append("write ").append(pos.getX()).append(' ').append(Block.getId(next)).append('\n');
                if ((flags & Block.UPDATE_NEIGHBORS) != 0)
                    neighbors.updateNeighborsAtExceptFromFacing(pos, old.getBlock(), null, null);
                if ((flags & Block.UPDATE_KNOWN_SHAPE) == 0)
                    next.updateNeighbourShapes(level, pos, flags & ~Block.UPDATE_NEIGHBORS);
                yield true;
            }
            default -> RETURNS_DEFAULTS.answer(c);
        };
    }

    private BlockRedstoneEvent vote(BlockPos p, int old, int next) {
        edges.append("edge ").append(p.getX()).append(' ').append(old).append(' ').append(next)
            .append(' ').append(Block.getId(get(p.east()))).append('\n');
        return new BlockRedstoneEvent(null, old, next);
    }

    private void run(BufferedWriter out, int mask) throws Exception {
        // All requests share one deadline and normal priority. Each bit
        // swaps the two insertions for one observer and its watched leaf.
        out.write("case " + mask + "\n");
        for (int i = 0; i < 4; ++i) {
            int x = 36 + (i / 2) * 5 + ((i & 1) ^ ((mask >> (i / 2)) & 1));
            var pos = new BlockPos(x, 65, 39);
            ticks.schedule(new ScheduledTick<>(get(pos).getBlock(), pos, 1, order++));
        }
        try (var factory = mockStatic(CraftEventFactory.class, c -> switch (c.getMethod().getName()) {
            case "callBinaryRedstoneChange" -> c.callRealMethod();
            case "callRedstoneChange" -> vote(c.getArgument(1), c.getArgument(2), c.getArgument(3));
            default -> RETURNS_DEFAULTS.answer(c);
        })) {
            ticks.tick(++now, 65_536, (p, block) -> {
                if (get(p).is(block)) get(p).tick(level, p, random);
            });
        }
        out.write(writes.toString());
        out.write(edges.toString());
        for (var t : queue.pack(now)) {
            out.write("pending " + t.pos().getX() + " " + BuiltInRegistries.BLOCK.getKey(t.type())
                + " " + t.delay() + " " + t.priority().getValue() + "\n");
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        try (var out = Files.newBufferedWriter(Path.of(args[0]));
             var threads = mockStatic(TickThread.class, c ->
                 c.getMethod().getName().equals("isTickThreadFor") ? true : RETURNS_DEFAULTS.answer(c));
             var physics = mockStatic(NeighborUpdater.class, c -> {
                 if (!c.getMethod().getName().equals("executeUpdate")) return c.callRealMethod();
                 BlockState state = c.getArgument(1);
                 state.handleNeighborChanged(c.getArgument(0), c.getArgument(2), c.getArgument(3),
                     c.getArgument(4), c.getArgument(5));
                 return null;
             })) {
            for (int mask = 0; mask < 4; ++mask) new MixedTicks().run(out, mask);
        }
    }
}
