import com.google.gson.Gson;
import java.io.PrintWriter;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.minecraft.core.BlockPos;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.level.ChunkMap;
import net.minecraft.server.level.ServerChunkCache;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.dimension.end.EnderDragonFight;
import net.minecraft.world.level.levelgen.Heightmap;
import static org.mockito.Mockito.*;

/** The real fight method looks up its registered active/inactive feature.
 * Record writes in call order, including repeated pillar and torch positions. */
final class PodiumTrace {
    private record Cell(int[] pos, String block) {}
    private record Edit(int[] pos, int state, boolean destroy) {}
    private record Row(int floor, Integer saved, boolean active, List<Cell> cells, int[] anchor, List<Edit> edits) {}

    private final Map<BlockPos, BlockState> cells = new LinkedHashMap<>();
    private final List<Edit> edits = new ArrayList<>();
    private final Set<BlockPos> destroyed = new HashSet<>();
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private int floor;

    private PodiumTrace(RegistryAccess.Frozen access) throws ReflectiveOperationException {
        var cache = mock(ServerChunkCache.class);
        var field = ServerChunkCache.class.getDeclaredField("chunkMap");
        field.setAccessible(true);
        field.set(cache, mock(ChunkMap.class));
        when(level.getChunkSource()).thenReturn(cache);
        when(level.registryAccess()).thenReturn(access);
        when(level.getMinY()).thenReturn(0);
        when(level.getHeightmapPos(eq(Heightmap.Types.MOTION_BLOCKING_NO_LEAVES), eq(BlockPos.ZERO)))
            .thenAnswer(call -> {
                int y = 255;
                while (y >= 0 && !Heightmap.Types.MOTION_BLOCKING_NO_LEAVES.isOpaque().test(
                        state(new BlockPos(0, y, 0)))) --y;
                return new BlockPos(0, y + 1, 0);
            });
        when(level.getBlockState(any())).thenAnswer(call -> state(call.getArgument(0)));
        when(level.destroyBlock(any(), eq(true), isNull())).thenAnswer(call -> {
            destroyed.add(call.getArgument(0, BlockPos.class).immutable());
            return true;
        });
        when(level.setBlockAndUpdate(any(), any())).thenAnswer(call -> {
            BlockPos pos = call.getArgument(0);
            BlockState state = call.getArgument(1);
            edits.add(new Edit(xyz(pos), Block.getId(state), destroyed.remove(pos)));
            cells.put(pos.immutable(), state);
            return true;
        });
    }

    private static int[] xyz(BlockPos p) { return new int[]{p.getX(), p.getY(), p.getZ()}; }

    private BlockState state(BlockPos p) {
        return cells.getOrDefault(p, (p.getY() <= floor ? Blocks.END_STONE : Blocks.AIR).defaultBlockState());
    }

    private void run(PrintWriter out, int floor, Integer saved, Block... column) {
        this.floor = floor;
        for (boolean active : List.of(false, true)) {
            edits.clear();
            cells.clear();
            for (int i = 0; i < column.length; i++) {
                cells.put(new BlockPos(0, floor + i + 1, 0), column[i].defaultBlockState());
            }
            cells.put(new BlockPos(-1, floor, 1), Blocks.END_PORTAL.defaultBlockState());
            cells.put(new BlockPos(2, floor + 1, -1), Blocks.STONE.defaultBlockState());
            var initial = cells.entrySet().stream().map(e -> new Cell(xyz(e.getKey()),
                BuiltInRegistries.BLOCK.getKey(e.getValue().getBlock()).toString())).toList();
            var fight = EnderDragonFight.createDefault();
            fight.level = level;
            fight.origin = BlockPos.ZERO;
            fight.exitPortalLocation = saved == null ? null : new BlockPos(0, saved, 0);
            fight.spawnExitPortal(active);
            if (!destroyed.isEmpty()) throw new AssertionError("destroy without replacement");
            var row = new Row(floor, saved, active, initial, xyz(fight.exitPortalLocation), edits);
            out.println(new Gson().toJson(Map.of("podium", row)));
        }
    }

    static void dump(PrintWriter out, RegistryAccess.Frozen access) throws ReflectiveOperationException {
        var trace = new PodiumTrace(access);
        trace.run(out, 64, null);
        trace.run(out, 72, null, Blocks.BEDROCK, Blocks.BEDROCK, Blocks.OAK_LEAVES);
        trace.run(out, 62, null, Blocks.BEDROCK, Blocks.BEDROCK, Blocks.BEDROCK);
        trace.run(out, 53, null, Blocks.WATER);
        trace.run(out, -1, null);
        trace.run(out, 64, 0);
        trace.run(out, 69, 65);
    }
}
