import java.io.BufferedWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.tags.BlockTags;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LiquidBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockIgniteEvent;
import static org.mockito.Mockito.*;

/** Replay the assembled LavaFluid.randomTick with loaded, sparse terrain.
 * Capture ignite requests before cancellation and writes before neighbor ticks. */
public final class LavaTrace {
    private enum Plot { WOOD, WET_SLAB, AZALEA, SOUL_GROUND, SOUL_FLOOR, STONE, WATER, WALL }

    private static final BlockPos SOURCE = new BlockPos(47, 70, 47);
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final Map<BlockPos, BlockState> initial = new TreeMap<>();
    private final Map<BlockPos, BlockState> edits = new TreeMap<>();
    private final List<BlockPos> ignites = new ArrayList<>();
    private boolean enabled;
    private int veto;

    private LavaTrace() {
        when(level.canSpreadFireAround(SOURCE)).thenAnswer(call -> enabled);
        when(level.isLoaded(any(BlockPos.class))).thenReturn(true);
        when(level.hasChunkAt(any(BlockPos.class))).thenReturn(true);
        when(level.isInsideBuildHeight(anyInt())).thenReturn(true);
        when(level.getBlockState(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)));
        when(level.isEmptyBlock(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)).isAir());
        when(level.setBlockAndUpdate(any(BlockPos.class), any(BlockState.class))).thenAnswer(call -> {
            var pos = call.getArgument(0, BlockPos.class).immutable();
            BlockState state = call.getArgument(1);
            if (read(pos) == state) return false;
            if (before(pos) == state) edits.remove(pos);
            else edits.put(pos, state);
            return true;
        });
    }

    private BlockState before(BlockPos pos) {
        return initial.getOrDefault(pos, Blocks.AIR.defaultBlockState());
    }

    private BlockState read(BlockPos pos) {
        return edits.getOrDefault(pos, before(pos));
    }

    private void prepare(Plot plot) {
        initial.clear();
        // Soul sand under the fuel distinguishes placement at the sampled
        // position from placement one block above in the horizontal pass.
        for (int x = -1; x <= 1; ++x) for (int z = -1; z <= 1; ++z) {
            var base = SOURCE.offset(x, 0, z);
            switch (plot) {
                case WOOD -> {
                    initial.put(base, Blocks.OAK_PLANKS.defaultBlockState());
                    initial.put(base.above(3), Blocks.OAK_LEAVES.defaultBlockState());
                }
                case WET_SLAB -> initial.put(base, Blocks.OAK_SLAB.defaultBlockState()
                    .setValue(BlockStateProperties.WATERLOGGED, true));
                case AZALEA -> initial.put(base, Blocks.AZALEA.defaultBlockState());
                case SOUL_GROUND -> {
                    initial.put(base.below(), Blocks.SOUL_SAND.defaultBlockState());
                    initial.put(base, Blocks.OAK_PLANKS.defaultBlockState());
                }
                case SOUL_FLOOR -> {
                    initial.put(base, Blocks.SOUL_SOIL.defaultBlockState());
                    initial.put(base.above(2), Blocks.OAK_LEAVES.defaultBlockState());
                }
                case STONE, WATER -> {
                    initial.put(base.above(), (plot == Plot.STONE ? Blocks.STONE : Blocks.WATER).defaultBlockState());
                    initial.put(base.above(3), Blocks.OAK_LEAVES.defaultBlockState());
                }
                case WALL -> {
                    if (z == -1) initial.put(base.above(), Blocks.OAK_LOG.defaultBlockState());
                }
            }
        }
        initial.put(SOURCE, Blocks.LAVA.defaultBlockState().setValue(LiquidBlock.LEVEL, plot == Plot.WALL ? 4 : 0));
    }

    private static void position(BufferedWriter out, BlockPos at) throws Exception {
        var d = at.subtract(SOURCE);
        out.write(" " + d.getX() + " " + d.getY() + " " + d.getZ());
    }

    private static void blocks(BufferedWriter out, Map<BlockPos, BlockState> states) throws Exception {
        for (var entry : states.entrySet()) {
            position(out, entry.getKey());
            out.write(" " + Block.getId(entry.getValue()));
        }
    }

    private void tick(BufferedWriter out, int seed, boolean spread, int mask) throws Exception {
        enabled = spread;
        veto = mask;
        edits.clear();
        ignites.clear();
        var random = RandomSource.create(seed);
        before(SOURCE).getFluidState().randomTick(level, SOURCE, random);
        out.write("tick " + seed + " " + enabled + " " + veto + " " + initial.size());
        blocks(out, initial);
        out.write(" " + random.nextInt() + " " + ignites.size());
        for (var pos : ignites) position(out, pos);
        blocks(out, edits);
        out.newLine();
    }

    private void run(BufferedWriter out) throws Exception {
        for (var state : Block.BLOCK_STATE_REGISTRY) {
            out.write("rules " + Block.getId(state) + " " + state.ignitedByLava()
                + " " + state.is(BlockTags.BLOCKS_LAVA_FIRE_SPREAD) + "\n");
        }
        var allow = mock(BlockIgniteEvent.class);
        var cancel = mock(BlockIgniteEvent.class);
        when(cancel.isCancelled()).thenReturn(true);
        try (var events = mockStatic(CraftEventFactory.class, call -> {
            if (!call.getMethod().getName().equals("callBlockIgniteEvent")
                || call.getArgument(0) != level || !SOURCE.equals(call.getArgument(2))) {
                throw new AssertionError(call.getMethod());
            }
            int bit = 1 << ignites.size();
            ignites.add(call.getArgument(1, BlockPos.class).immutable());
            return (veto & bit) == 0 ? allow : cancel;
        })) {
            for (var plot : Plot.values()) {
                prepare(plot);
                tick(out, 0, false, 0);
                tick(out, 0, true, 7);
                for (int seed = 0; seed < 16; ++seed) {
                    tick(out, seed, true, 0);
                    tick(out, seed, true, 1);
                }
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        try (var out = Files.newBufferedWriter(Path.of(args[0]))) {
            new LavaTrace().run(out);
        }
    }
}
