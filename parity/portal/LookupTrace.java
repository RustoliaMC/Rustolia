import com.google.gson.Gson;
import io.papermc.paper.configuration.WorldConfiguration;
import io.papermc.paper.configuration.type.number.IntOr;
import java.io.PrintWriter;
import java.util.HashMap;
import java.util.Map;
import java.util.Optional;
import java.util.OptionalInt;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction.Axis;
import net.minecraft.core.SectionPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.ai.village.poi.PoiManager;
import net.minecraft.world.entity.ai.village.poi.PoiSection;
import net.minecraft.world.entity.ai.village.poi.PoiTypes;
import net.minecraft.world.level.LevelHeightAccessor;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.NetherPortalBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.border.WorldBorder;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.dimension.DimensionType;
import net.minecraft.world.level.dimension.LevelStem;
import net.minecraft.world.level.portal.PortalForcer;
import static org.mockito.Mockito.*;

/** Existing portal lookup through the real PortalForcer, Moonrise PoiAccess
 * and NetherPortalBlock, backed by in-memory POI sections and full blocks. */
final class LookupTrace {
    private final PrintWriter out;
    private final Gson json = new Gson();
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final PoiManager poi = mock(PoiManager.class, withSettings().stubOnly());
    private final Map<Long, PoiSection> sections = new HashMap<>();
    private final Map<BlockPos, BlockState> states = new HashMap<>();
    private final WorldConfiguration config = mock(WorldConfiguration.class);

    private record Rect(int[] min, Axis axis, int width, int height) {
        Rect(int x, int y, int z, Axis axis, int width, int height) {
            this(new int[]{x, y, z}, axis, width, height);
        }
    }
    private record Lookup(boolean nether, double[] pos, double[] border, Integer ceiling,
                          int[] target, int radius, Rect[] portals, Rect expected) {}

    private LookupTrace(PrintWriter out) {
        this.out = out;
        config.environment = mock(WorldConfiguration.Environment.class);
        when(level.paperConfig()).thenReturn(config);
        when(level.getPoiManager()).thenReturn(poi);
        when(level.getPortalForcer()).thenReturn(new PortalForcer(level));
        when(poi.getOrLoad(anyLong())).thenAnswer(call -> Optional.ofNullable(sections.get((long) call.getArgument(0))));
        var chunk = mock(ChunkAccess.class, withSettings().stubOnly());
        when(chunk.getPersistedStatus()).thenReturn(ChunkStatus.FULL);
        when(chunk.getBlockState(any())).thenAnswer(call -> block(call.getArgument(0)));
        when(level.getChunk(anyInt(), anyInt(), eq(ChunkStatus.EMPTY))).thenReturn(chunk);
        when(level.getBlockStateFromEmptyChunk(any())).thenAnswer(call -> block(call.getArgument(0)));
    }

    private BlockState block(BlockPos at) {
        return states.getOrDefault(at, Blocks.AIR.defaultBlockState());
    }

    private static int[] xyz(BlockPos p) { return new int[]{p.getX(), p.getY(), p.getZ()}; }

    private void lookup(boolean nether, double[] pos, double[] limits, Integer ceiling, Rect... portals) throws Exception {
        sections.clear();
        states.clear();
        var heights = LevelHeightAccessor.create(nether ? 0 : -64, nether ? 256 : 384);
        var field = PoiManager.class.getField("levelHeightAccessor");
        field.setAccessible(true);
        field.set(poi, heights);
        when(level.getTypeKey()).thenReturn(nether ? LevelStem.NETHER : LevelStem.OVERWORLD);
        config.environment.netherCeilingVoidDamageHeight = ceiling == null
            ? IntOr.Disabled.DISABLED : new IntOr.Disabled(OptionalInt.of(ceiling));

        for (var portal : portals) {
            var min = new BlockPos(portal.min[0], portal.min[1], portal.min[2]);
            var state = Blocks.NETHER_PORTAL.defaultBlockState().setValue(NetherPortalBlock.AXIS, portal.axis);
            for (int row = 0; row < portal.height; row++) {
                for (int column = 0; column < portal.width; column++) {
                    states.put(min.above(row).relative(portal.axis, column), state);
                }
            }
        }
        // The rebuild path in PoiManager visits blocks in SectionPos.blocksInside order.
        states.keySet().stream().map(SectionPos::of).distinct().forEach(section -> {
            var pois = new PoiSection(() -> {});
            section.blocksInside().forEach(p -> PoiTypes.forState(block(p))
                .ifPresent(type -> pois.add(p.immutable(), type)));
            sections.put(section.asLong(), pois);
        });
        var border = new WorldBorder();
        border.setAbsoluteMaxSize((int) limits[3]);
        border.setCenter(limits[0], limits[1]);
        border.setSize(limits[2]);
        var source = mock(DimensionType.class);
        var dest = mock(DimensionType.class);
        when(source.coordinateScale()).thenReturn(nether ? 1.0 : 8.0);
        when(dest.coordinateScale()).thenReturn(nether ? 8.0 : 1.0);
        double scale = DimensionType.getTeleportationScale(source, dest);
        var target = border.clampToBounds(pos[0] * scale, pos[1], pos[2] * scale);
        int radius = nether ? (int) (128 / dest.coordinateScale()) : 128;
        var area = NetherPortalBlock.findPortalAround(level, target, border, radius);
        var found = area == null ? null : new Rect(xyz(area.minCorner),
            block(area.minCorner).getValue(NetherPortalBlock.AXIS), area.axis1Size, area.axis2Size);
        out.println(json.toJson(Map.of("lookup", new Lookup(nether, pos, limits, ceiling, xyz(target), radius, portals, found))));
    }

    static void dump(PrintWriter out) throws Exception {
        var test = new LookupTrace(out);
        double[] wide = {0, 0, 59999968, 29999984};
        double[] origin = {0, 64, 0};
        test.lookup(true, origin, wide, null);
        test.lookup(true, origin, wide, null, new Rect(17, 64, 0, Axis.Z, 2, 3));
        test.lookup(true, origin, wide, null, new Rect(16, 64, 16, Axis.X, 2, 3));
        test.lookup(true, origin, wide, null, new Rect(-16, 220, -16, Axis.Z, 2, 3));
        test.lookup(true, origin, wide, null, new Rect(0, 75, 0, Axis.Z, 2, 3), new Rect(6, 64, 0, Axis.X, 2, 3));
        test.lookup(true, origin, wide, null, new Rect(0, 73, 0, Axis.Z, 2, 3), new Rect(0, 53, 0, Axis.X, 2, 3));
        test.lookup(true, origin, wide, null, new Rect(-7, 64, 0, Axis.X, 2, 3), new Rect(0, 64, -7, Axis.Z, 2, 3));
        test.lookup(true, origin, wide, null, new Rect(-7, 64, 0, Axis.X, 2, 3), new Rect(6, 64, 0, Axis.Z, 2, 3));
        test.lookup(true, new double[]{64,64,64}, wide, null,
            new Rect(4, 64, 8, Axis.X, 2, 3), new Rect(11, 64, 8, Axis.Z, 2, 3));
        test.lookup(true, new double[]{-8.125,64.5,-128.25}, wide, null, new Rect(-2, 63, -17, Axis.Z, 4, 6));
        test.lookup(true, new double[]{0,180,0}, wide, 128,
            new Rect(0, 180, 0, Axis.X, 2, 3), new Rect(15, 126, 0, Axis.X, 2, 4));
        test.lookup(true, new double[]{0,180,0}, wide, null,
            new Rect(0, 180, 0, Axis.X, 2, 3), new Rect(15, 126, 0, Axis.X, 2, 4));
        test.lookup(false, new double[]{500,64,-500}, new double[]{1.5,2.5,16, 100}, null,
            new Rect(10, 64, -6, Axis.X, 2, 3), new Rect(5, 64, -5, Axis.Z, 2, 3));
        test.lookup(false, new double[]{500,64,-500}, new double[]{0,0,1000, 100}, null,
            new Rect(100, 64, -100, Axis.Z, 2, 3), new Rect(93, 64, -100, Axis.X, 2, 3));
        test.lookup(false, new double[]{-0.125,50,0.125}, wide, null, new Rect(127, 48, -127, Axis.X, 2, 3));
        test.lookup(false, new double[]{-0.125,50,0.125}, wide, null, new Rect(128, 48, -127, Axis.X, 2, 3));
    }
}
