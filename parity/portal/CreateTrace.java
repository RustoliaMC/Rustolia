import com.google.gson.Gson;
import io.papermc.paper.configuration.GlobalConfiguration;
import io.papermc.paper.configuration.WorldConfiguration;
import io.papermc.paper.configuration.type.number.IntOr;
import java.io.PrintWriter;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.OptionalInt;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction.Axis;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.NetherPortalBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.border.WorldBorder;
import net.minecraft.world.level.dimension.LevelStem;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.portal.PortalForcer;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.util.BlockStateListPopulator;
import org.bukkit.craftbukkit.util.CapturedBlock;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

/** Invoke PortalForcer.createPortal with real vanilla states and the real
 * ordered block collector. Suppress plugin dispatch and final placement. */
final class CreateTrace {
    private record Cell(int[] pos, String name) {}
    private record Edit(int[] pos, String name, Axis axis, int flags) {}
    private record Create(boolean nether, int[] target, Axis axis, int radius, int floor,
                          Integer ceiling, double border, List<Cell> cells, int[] min, List<Edit> edits) {}
    private final Map<BlockPos,BlockState> states = new HashMap<>();
    private final PrintWriter out;
    private final Gson json = new Gson();
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final WorldConfiguration config = mock(WorldConfiguration.class);
    private int low, floor;

    private CreateTrace(PrintWriter out) {
        this.out = out;
        var server = mock(CraftServer.class);
        var manager = mock(PluginManager.class);
        when(server.getPluginManager()).thenReturn(manager);
        when(level.getCraftServer()).thenReturn(server);
        config.environment = mock(WorldConfiguration.Environment.class);
        when(level.paperConfig()).thenReturn(config);
        when(level.getBlockState(any())).thenAnswer(call -> block(call.getArgument(0)));
        when(level.getHeight(eq(Heightmap.Types.MOTION_BLOCKING), anyInt(), anyInt())).thenAnswer(call -> {
            int x = call.getArgument(1), z = call.getArgument(2);
            int y = level.getMaxY();
            while (y >= low && !Heightmap.Types.MOTION_BLOCKING.isOpaque().test(block(new BlockPos(x, y, z)))) y--;
            return y + 1;
        });
    }

    private BlockState block(BlockPos pos) {
        if (pos.getY() < low) return Blocks.VOID_AIR.defaultBlockState();
        return states.getOrDefault(pos, (pos.getY() <= floor ? Blocks.STONE : Blocks.AIR).defaultBlockState());
    }

    private static String name(BlockState state) {
        return BuiltInRegistries.BLOCK.getKey(state.getBlock()).toString();
    }

    private static int[] xyz(BlockPos p) { return new int[]{p.getX(), p.getY(), p.getZ()}; }

    @SuppressWarnings("unchecked")
    private void create(boolean nether, BlockPos target, Axis axis, int radius, int floor, Integer ceiling, double diameter) throws Exception {
        this.floor = floor;
        this.low = nether ? 0 : -64;
        var border = new WorldBorder();
        border.setSize(diameter);
        when(level.getWorldBorder()).thenReturn(border);
        when(level.getMinY()).thenReturn(low);
        when(level.getMaxY()).thenReturn(nether ? 255 : 319);
        when(level.getLogicalHeight()).thenReturn(nether ? 128 : 384);
        when(level.getTypeKey()).thenReturn(nether ? LevelStem.NETHER : LevelStem.OVERWORLD);
        config.environment.netherCeilingVoidDamageHeight = ceiling == null
            ? IntOr.Disabled.DISABLED : new IntOr.Disabled(OptionalInt.of(ceiling));
        var capture = new BlockStateListPopulator(level);
        try (var ignored = mockConstruction(BlockStateListPopulator.class, (batch, context) -> {
            when(batch.setBlock(any(), any(), anyInt())).thenAnswer(call ->
                capture.setBlock(call.getArgument(0), call.getArgument(1), (int) call.getArgument(2)));
            when(batch.setBlockAndUpdate(any(), any())).thenAnswer(call ->
                capture.setBlockAndUpdate(call.getArgument(0), call.getArgument(1)));
        })) {
            var area = new PortalForcer(level).createPortal(target, axis, null, radius).orElse(null);
            var field = BlockStateListPopulator.class.getDeclaredField("blocks");
            field.setAccessible(true);
            var blocks = (Map<BlockPos, CapturedBlock>) field.get(capture);
            var edits = blocks.entrySet().stream().map(entry -> {
                var b = entry.getValue();
                return new Edit(xyz(entry.getKey()), name(b.state()),
                    b.state().getOptionalValue(NetherPortalBlock.AXIS).orElse(null), b.flags());
            }).toList();
            var cells = states.entrySet().stream().map(entry -> new Cell(xyz(entry.getKey()), name(entry.getValue()))).toList();
            out.println(json.toJson(Map.of("create", new Create(nether, xyz(target), axis, radius,
                floor, ceiling, diameter, cells, area == null ? null : xyz(area.minCorner), edits))));
        }
        states.clear();
    }

    static void dump(PrintWriter out) throws Exception {
        var config = new GlobalConfiguration();
        config.unsupportedSettings = config.new UnsupportedSettings();
        try (var globals = mockStatic(GlobalConfiguration.class)) {
            globals.when(GlobalConfiguration::get).thenReturn(config);
            var t = new CreateTrace(out);
            for (Axis axis : List.of(Axis.X, Axis.Z)) {
                var origin = new BlockPos(15, 64, -16);
                t.create(false, origin, axis, 16, 63, null, 1000);
                t.create(true, origin, axis, 1, -1, null, 1000);
                t.create(true, origin.atY(240), axis, 1, 126, null, 1000);
                t.create(true, origin, axis, 1, -1, 79, 1000);
                t.create(true, origin, axis, 1, 63, 80, 1000);
                t.create(false, new BlockPos(-5, 0, -5), axis, 0, -65, null, 10);
                t.states.put(origin, Blocks.WATER.defaultBlockState());
                t.create(false, origin, axis, 3, 63, null, 1000);
                t.states.put(origin.below(), Blocks.BEDROCK.defaultBlockState());
                t.create(false, origin, axis, 3, 63, null, 1000);
                t.states.put(origin.relative(axis == Axis.X ? Axis.Z : Axis.X, 1), Blocks.STONE.defaultBlockState());
                t.create(false, origin, axis, 0, 63, null, 1000);
                t.states.put(origin.above(3), Blocks.STONE.defaultBlockState());
                t.create(false, origin, axis, 0, 63, null, 1000);
                t.states.put(origin.above(4), Blocks.STONE.defaultBlockState());
                t.create(false, origin, axis, 0, 63, null, 1000);
            }
        }
    }
}
