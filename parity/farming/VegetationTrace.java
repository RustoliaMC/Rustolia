import io.canvasmc.canvas.WorldConfig;
import io.papermc.paper.configuration.WorldConfiguration;
import java.io.BufferedWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.SplittableRandom;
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
import net.minecraft.world.level.block.LeavesBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.block.state.properties.SlabType;
import net.minecraft.world.level.chunk.LevelChunk;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockFadeEvent;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

/** Run Canvas block callbacks at a four-chunk corner. The sparse world accepts
 * writes without plugins, supplies sky or underground light and skips loot. */
public final class VegetationTrace {
    private final Map<BlockPos, BlockState> cells = new HashMap<>();
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final WorldConfig config = mock(WorldConfig.class);
    private final RandomSource random = RandomSource.create(0);
    private boolean scheduled;

    private VegetationTrace() throws Exception {
        var registries = RegistryDump.load().compositeAccess();
        when(level.registryAccess()).thenReturn(registries);
        var paper = mock(WorldConfiguration.class);
        paper.tickRates = paper.new TickRates();
        when(level.paperConfig()).thenReturn(paper);
        config.farming = new WorldConfig.Farming();
        when(level.canvasConfig()).thenReturn(config);
        var server = mock(CraftServer.class);
        var manager = mock(PluginManager.class);
        when(server.getPluginManager()).thenReturn(manager);
        when(level.getCraftServer()).thenReturn(server);
        when(level.getMaxLocalRawBrightness(any(BlockPos.class))).thenAnswer(call ->
            call.getArgument(0, BlockPos.class).getY() < 64 ? 0 : 15);
        var chunk = mock(LevelChunk.class, withSettings().stubOnly());
        when(level.getChunkIfLoaded(any(BlockPos.class))).thenReturn(chunk);
        when(chunk.getBlockStateFinal(anyInt(), anyInt(), anyInt())).thenAnswer(call ->
            read(new BlockPos((int)call.getArgument(0), (int)call.getArgument(1), (int)call.getArgument(2))));
        when(chunk.getBlockState(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)));
        when(chunk.getFluidState(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)).getFluidState());
        when(level.getBlockState(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)));
        when(level.getFluidState(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)).getFluidState());
        when(level.removeBlock(any(BlockPos.class), anyBoolean())).thenCallRealMethod();
        when(level.setBlockAndUpdate(any(BlockPos.class), any(BlockState.class))).thenCallRealMethod();
        when(level.setBlock(any(BlockPos.class), any(BlockState.class), anyInt())).thenAnswer(call -> {
            cells.put(call.getArgument(0), call.getArgument(1));
            return true;
        });
        doAnswer(call -> {
            if ((int)call.getArgument(2) != 1) throw new AssertionError("leaf delay");
            scheduled = true;
            return null;
        }).when(level).scheduleTick(any(BlockPos.class), any(Block.class), anyInt());
    }

    private BlockState read(BlockPos pos) {
        return cells.getOrDefault(pos, Blocks.AIR.defaultBlockState());
    }

    private void grass(BufferedWriter out) throws Exception {
        var seeds = new SplittableRandom(5023);
        var snow = Blocks.SNOW.defaultBlockState();
        var slab = Blocks.OAK_SLAB.defaultBlockState();
        var water = Blocks.WATER.defaultBlockState();
        var covers = List.of(Blocks.AIR.defaultBlockState(), snow, snow.setValue(BlockStateProperties.LAYERS, 2),
            Blocks.SNOW_BLOCK.defaultBlockState(), Blocks.POWDER_SNOW.defaultBlockState(), Blocks.GLASS.defaultBlockState(),
            Blocks.STONE.defaultBlockState(), water, water.setValue(BlockStateProperties.LEVEL, 1),
            water.setValue(BlockStateProperties.LEVEL, 8), slab, slab.setValue(BlockStateProperties.SLAB_TYPE, SlabType.TOP),
            slab.setValue(BlockStateProperties.WATERLOGGED, true));
        int[] heights = {-3, -2, -1, 0, 0, 0, 1, -3, 1};
        for (var block : List.of(Blocks.GRASS_BLOCK, Blocks.MYCELIUM, Blocks.PODZOL)) {
            for (var state : block.getStateDefinition().getPossibleStates()) {
                var pos = new BlockPos(47, 68, 47);
                for (var above : covers) {
                    var next = state.updateShape(level, level, pos, Direction.UP, pos.above(), above, random);
                    out.write("snow " + Block.getId(state) + " " + state.isRandomlyTicking()
                        + " " + Block.getId(above) + " " + Block.getId(next));
                    out.newLine();
                }
            }
            var state = block.defaultBlockState();
            if (!state.isRandomlyTicking()) continue;
            for (int y : List.of(68, 40)) for (int n = 0; n < covers.size() * 4; ++n) {
                cells.clear();
                var pos = new BlockPos(47, y, 47);
                long seed = seeds.nextLong();
                random.setSeed(seed);
                out.write("spread " + y + " " + seed);
                var plot = new BlockPos[9];
                for (int i = 0; i < plot.length; ++i) {
                    var at = plot[i] = pos.offset(i / 3 - 1, heights[i], i % 3 - 1);
                    cells.put(at, i == 4 ? state : Blocks.DIRT.defaultBlockState());
                    // Leave the center exposed in half the trials so that
                    // occluded target columns get a chance to be sampled.
                    int cover = i == 4 && n >= 2 * covers.size() ? 0 : (n + i) % covers.size();
                    cells.put(at.above(), covers.get(cover));
                    out.write(" " + at.getY() + " " + Block.getId(read(at)) + " " + Block.getId(read(at.above())));
                }
                state.randomTick(level, pos, random);
                for (var at : plot) out.write(" " + Block.getId(read(at)));
                out.write(" " + random.nextLong());
                out.newLine();
            }
        }
    }

    private void leaves(BufferedWriter out) throws Exception {
        var pos = new BlockPos(47, 74, 47);
        var context = mock(BlockPlaceContext.class);
        when(context.getLevel()).thenReturn(level);
        when(context.getClickedPos()).thenReturn(pos);
        var seeds = new SplittableRandom(109);
        var options = List.of(Blocks.OAK_LOG, Blocks.STRIPPED_WARPED_HYPHAE, Blocks.STRIPPED_POPLAR_WOOD,
            Blocks.SCAFFOLDING, Blocks.AIR, Blocks.BIRCH_LEAVES, Blocks.CHERRY_LEAVES, Blocks.AZALEA_LEAVES);
        for (var block : BuiltInRegistries.BLOCK) {
            if (!(block instanceof LeavesBlock)) continue;
            for (var state : block.getStateDefinition().getPossibleStates()) {
                cells.clear();
                cells.put(pos, state);
                out.write("leaf " + Block.getId(state));
                int neighbors = seeds.nextInt(1, 5);
                for (int i = 0; i < neighbors; ++i) {
                    var neighbor = options.get(seeds.nextInt(options.size())).defaultBlockState();
                    if (neighbor.getBlock() instanceof LeavesBlock) {
                        neighbor = neighbor.setValue(LeavesBlock.DISTANCE, seeds.nextInt(1, 8));
                    }
                    cells.put(pos.relative(Direction.values()[seeds.nextInt(6)]), neighbor);
                }
                for (var direction : Direction.values()) {
                    var at = pos.relative(direction);
                    scheduled = false;
                    state.updateShape(level, level, pos, direction, at, read(at), random);
                    out.write(" " + Block.getId(read(at)) + " " + scheduled);
                }
                state.tick(level, pos, random);
                out.write(" " + Block.getId(read(pos)));
                cells.put(pos, state);
                if (state.isRandomlyTicking()) state.randomTick(level, pos, random);
                out.write(" " + state.isRandomlyTicking() + " " + Block.getId(read(pos)));
                var replaced = (seeds.nextBoolean() ? Blocks.WATER : Blocks.AIR).defaultBlockState();
                cells.put(pos, replaced);
                out.write(" " + Block.getId(replaced) + " " + Block.getId(block.defaultBlockState())
                    + " " + Block.getId(block.getStateForPlacement(context)));
                out.newLine();
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var trace = new VegetationTrace();
        var fade = mock(BlockFadeEvent.class);
        try (var out = Files.newBufferedWriter(Path.of(args[0]));
             var events = mockStatic(CraftEventFactory.class, call -> switch (call.getMethod().getName()) {
                 case "handleBlockSpreadEvent" -> {
                     trace.cells.put(call.getArgument(2), call.getArgument(3));
                     yield true;
                 }
                 case "callBlockFadeEvent" -> fade;
                 default -> throw new AssertionError(call.getMethod());
             });
             var loot = mockStatic(Block.class, call -> call.getMethod().getName().equals("dropResources")
                 ? null : call.callRealMethod())) {
            for (boolean disabled : List.of(false, true)) {
                trace.config.disableGrassLightChecks = disabled;
                trace.config.farming.disableLeafDecay = disabled;
                out.write("settings " + disabled + "\n");
                trace.grass(out);
                trace.leaves(out);
            }
        }
    }
}
