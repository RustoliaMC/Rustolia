import io.canvasmc.canvas.util.FlowableFluidUtils;
import java.io.BufferedWriter;
import java.io.IOException;
import java.lang.reflect.Proxy;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.attribute.EnvironmentAttributeReader;
import net.minecraft.world.level.LevelReader;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LiquidBlock;
import net.minecraft.world.level.block.SlabBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.block.state.properties.SlabType;
import net.minecraft.world.level.material.FlowingFluid;

/** Run the predicate used by LevelChunk.postProcessGeneration in FILTERED mode.
 * The reader supplies only a finite block layout and Overworld attribute defaults.
 * All fluid, replacement, containment and collision checks run in Canvas. */
public final class FluidFilter {
    private final BlockPos origin = new BlockPos(0, 64, 0);
    private final BlockState stone = Blocks.STONE.defaultBlockState();
    private final BlockState air = Blocks.AIR.defaultBlockState();
    private final BlockState water = Blocks.WATER.defaultBlockState();
    private final BlockState lava = Blocks.LAVA.defaultBlockState();
    private final Map<BlockPos, BlockState> cells = new LinkedHashMap<>();
    private final BufferedWriter out;
    private final LevelReader level;
    private BlockState background;
    private int rows, keep;

    private FluidFilter(BufferedWriter out) {
        this.out = out;
        level = (LevelReader) Proxy.newProxyInstance(LevelReader.class.getClassLoader(),
            new Class<?>[]{LevelReader.class}, (proxy, method, args) -> switch (method.getName()) {
                case "getBlockState" -> cells.getOrDefault(args[0], background);
                case "getFluidState" -> cells.getOrDefault(args[0], background).getFluidState();
                case "environmentAttributes" -> EnvironmentAttributeReader.EMPTY;
                default -> throw new AssertionError(method);
            });
    }

    private static int id(BlockState state) {
        return Block.BLOCK_STATE_REGISTRY.getId(state);
    }

    private void begin(BlockState source) {
        cells.clear();
        cells.put(origin, source);
    }

    // One row is keep, fallback state ID, then absolute x y z state-ID tuples.
    // Emit the input layout in insertion order, with the origin always first.
    private void sample(BlockState fallback) throws IOException {
        background = fallback;
        BlockState source = cells.get(origin);
        boolean result = FlowableFluidUtils.needsPostProcessing(level, origin, source, source.getFluidState());
        StringBuilder line = new StringBuilder().append(result ? 1 : 0).append(' ').append(id(fallback));
        cells.forEach((pos, state) -> line.append(' ').append(pos.getX()).append(' ').append(pos.getY())
            .append(' ').append(pos.getZ()).append(' ').append(id(state)));
        out.write(line.append('\n').toString());
        ++rows;
        if (result) ++keep;
    }

    private void run() throws IOException {
        var sources = List.of(water, lava);
        int states = 0, origins = 0;
        for (BlockState state : Block.BLOCK_STATE_REGISTRY) {
            // Exclude shapes requiring dynamic block-entity or world context.
            if (state.getBlock().hasDynamicShape()) continue;
            ++states;
            for (BlockState source : sources) {
                begin(source);
                cells.put(origin.below(), state);
                sample(stone);
                begin(source);
                cells.put(origin.east(), state);
                sample(stone);
            }
            var fluid = state.getFluidState();
            if (!fluid.isEmpty() && fluid.getType() instanceof FlowingFluid) {
                ++origins;
                begin(state);
                sample(stone);
                sample(air);
            }
        }

        // Exercise directional occlusion on both sides of a face. One extra
        // horizontal source can trigger getUpdatedState's two-source shortcut.
        var bottom = Blocks.OAK_SLAB.defaultBlockState();
        var top = bottom.setValue(SlabBlock.TYPE, SlabType.TOP);
        var wet = BlockStateProperties.WATERLOGGED;
        var targets = List.of(air, water, lava, bottom, top, bottom.setValue(wet, true),
            water.setValue(LiquidBlock.LEVEL, 1), lava.setValue(LiquidBlock.LEVEL, 5));
        for (BlockState source : List.of(water, lava, bottom.setValue(wet, true),
                top.setValue(wet, true), Blocks.OAK_STAIRS.defaultBlockState().setValue(wet, true))) {
            BlockState same = source == lava ? lava : water;
            for (Direction face : Direction.Plane.HORIZONTAL) {
                BlockPos to = origin.relative(face);
                for (BlockState target : targets) {
                    begin(source);
                    cells.put(to, target);
                    sample(stone);
                    cells.put(to.above(), same);
                    sample(stone);
                    cells.put(to.relative(face), same);
                    sample(stone);
                }
            }
            for (BlockState target : targets) {
                BlockPos to = origin.below();
                begin(source);
                cells.put(to, target);
                cells.put(to.east(), same);
                sample(stone);
                cells.put(to.west(), same);
                sample(stone);
            }
        }
        Bootstrap.realStdoutPrintln("TRACE fluid filter " + rows + " kept " + keep
            + " states " + states + " fluid origins " + origins);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        BlockState.canvas$initPathTypeCache();
        try (var out = Files.newBufferedWriter(Path.of(args[0]))) {
            new FluidFilter(out).run();
        }
    }
}
