import java.io.BufferedWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.item.context.BlockPlaceContext;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.FenceBlock;
import net.minecraft.world.level.block.FenceGateBlock;
import net.minecraft.world.level.block.IronBarsBlock;
import net.minecraft.world.level.block.LiquidBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.material.Fluids;
import static org.mockito.Mockito.*;

/** FenceBlock and IronBarsBlock callbacks. A sparse, otherwise empty level
 * supplies the placement neighborhood and records water tick requests. */
public final class FenceTrace {
    private static final BlockPos AT = new BlockPos(47, 64, 42);
    private static final Direction[] SIDES = {Direction.NORTH, Direction.SOUTH, Direction.WEST, Direction.EAST};
    private final Map<BlockPos, BlockState> cells = new HashMap<>();
    private final RandomSource random = RandomSource.create(777);
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(this::answer));
    private final BlockPlaceContext context = mock(BlockPlaceContext.class, withSettings().stubOnly());
    private int delay;

    private Object answer(org.mockito.invocation.InvocationOnMock call) throws Throwable {
        return switch (call.getMethod().getName()) {
            case "getBlockState", "getBlockStateIfLoaded" ->
                cells.getOrDefault(call.getArgument(0), Blocks.AIR.defaultBlockState());
            case "getFluidState" -> cells.getOrDefault(call.getArgument(0), Blocks.AIR.defaultBlockState()).getFluidState();
            case "scheduleTick" -> {
                if (!AT.equals(call.getArgument(0)) || call.getArgument(1) != Fluids.WATER || delay != -1)
                    throw new AssertionError("unexpected tick");
                delay = call.getArgument(2);
                yield null;
            }
            default -> RETURNS_DEFAULTS.answer(call);
        };
    }

    private int update(BlockState state, Direction side, BlockState neighbor) {
        delay = -1;
        return Block.getId(state.updateShape(level, level, AT, side, AT.relative(side), neighbor, random));
    }

    // One dry representative of each connection rule against the complete
    // registry, including every gate orientation and all connection exceptions.
    private void sweep(BufferedWriter out) throws IOException {
        for (Block block : List.of(Blocks.OAK_FENCE, Blocks.NETHER_BRICK_FENCE, Blocks.IRON_BARS)) {
            var state = block.defaultBlockState();
            for (var neighbor : Block.BLOCK_STATE_REGISTRY) {
                var row = new StringBuilder("all ").append(Block.getId(state)).append(' ').append(Block.getId(neighbor));
                for (var side : SIDES) {
                    row.append(' ').append(update(state, side, neighbor));
                    if (delay != -1) throw new AssertionError("dry tick");
                }
                out.write(row.append('\n').toString());
            }
        }
    }

    private void place(BufferedWriter out, Block block) throws IOException {
        var gate = Blocks.OAK_FENCE_GATE.defaultBlockState();
        var mixed = List.of(Blocks.OAK_FENCE.defaultBlockState(), Blocks.NETHER_BRICK_FENCE.defaultBlockState(),
            gate, gate.setValue(FenceGateBlock.FACING, Direction.EAST).setValue(FenceGateBlock.OPEN, true),
            Blocks.GLASS_PANE.defaultBlockState(), Blocks.COPPER_BARS.weathering().exposed().defaultBlockState(),
            Blocks.COBBLESTONE_WALL.defaultBlockState(), Blocks.OAK_LEAVES.defaultBlockState());
        var water = Blocks.WATER.defaultBlockState();
        for (var target : List.of(Blocks.AIR.defaultBlockState(), water,
                water.setValue(LiquidBlock.LEVEL, 1), Blocks.LAVA.defaultBlockState())) {
            cells.put(AT, target);
            for (int layout = 0; layout < 16 + mixed.size(); layout++) {
                var row = new StringBuilder("place ").append(Block.getId(block.defaultBlockState()))
                    .append(' ').append(Block.getId(target));
                for (int i = 0; i < SIDES.length; i++) {
                    var neighbor = layout < 16
                        ? ((layout & 1 << i) == 0 ? Blocks.AIR : Blocks.STONE).defaultBlockState()
                        : mixed.get((layout - 16 + i) % mixed.size());
                    cells.put(AT.relative(SIDES[i]), neighbor);
                    row.append(' ').append(Block.getId(neighbor));
                }
                out.write(row.append(' ').append(Block.getId(block.getStateForPlacement(context))).append('\n').toString());
            }
        }
        cells.clear();
    }

    private void shapes(BufferedWriter out, Block block) throws IOException {
        for (var state : block.getStateDefinition().getPossibleStates()) {
            for (var side : Direction.values()) {
                for (var neighbor : List.of(Blocks.AIR.defaultBlockState(), Blocks.STONE.defaultBlockState())) {
                    int next = update(state, side, neighbor);
                    out.write("shape " + Block.getId(state) + " " + side.ordinal() + " " + Block.getId(neighbor)
                        + " " + next + " " + delay + "\n");
                }
            }
        }
    }

    private void run(BufferedWriter out) throws IOException {
        when(context.getLevel()).thenReturn(level);
        when(context.getClickedPos()).thenReturn(AT);
        sweep(out);
        for (var block : BuiltInRegistries.BLOCK) {
            if (block instanceof FenceBlock || block instanceof IronBarsBlock) {
                place(out, block);
                shapes(out, block);
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        try (var out = Files.newBufferedWriter(Path.of(args[0]))) {
            new FenceTrace().run(out);
        }
    }
}
