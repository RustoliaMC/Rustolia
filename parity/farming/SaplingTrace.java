import java.io.BufferedWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;
import java.util.TreeMap;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.SaplingBlock;
import net.minecraft.world.level.block.VineBlock;
import net.minecraft.world.level.block.grower.TreeGrower;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.blockscan.BlockMatcher;
import net.minecraft.world.level.chunk.ChunkGenerator;
import org.bukkit.TreeType;
import static org.mockito.Mockito.*;

/** Grow single saplings and 2x2 squares with the compiled grower and vanilla
 * registry features. Record final differences after decoration and leaf updates. */
public final class SaplingTrace {
    private static final int MIN_Y = -64, MAX_Y = 319;
    private record Species(String name, Block sapling, TreeGrower grower) {}
    private record Site(int corner, int stages, int planted, int obstructionX, BlockState obstruction) {}

    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final ChunkGenerator generator = mock(ChunkGenerator.class);
    private final RandomSource random = RandomSource.create(0);
    private final Map<BlockPos, BlockState> initial = new HashMap<>();
    private final Map<BlockPos, BlockState> edits = new TreeMap<>();

    private SaplingTrace() throws Exception {
        var access = RegistryDump.load().compositeAccess();
        when(level.registryAccess()).thenReturn(access);
        when(level.getMinY()).thenReturn(MIN_Y);
        when(level.getMaxY()).thenReturn(MAX_Y);
        when(level.getRandom()).thenReturn(random);
        // Only cherry bee cases place a dandelion inside the search box.
        var flowers = mock(BlockMatcher.class, RETURNS_SELF);
        when(flowers.anyMatched()).thenAnswer(call -> initial.containsValue(Blocks.DANDELION.defaultBlockState()));
        when(level.findBlocksIn(any(BlockPos.class), any(BlockPos.class))).thenReturn(flowers);
        when(level.getBlockState(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)));
        when(level.getFluidState(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)).getFluidState());
        when(level.isStateAtPosition(any(BlockPos.class), any())).thenCallRealMethod();
        when(level.isFluidAtPosition(any(BlockPos.class), any())).thenCallRealMethod();
        when(level.setBlock(any(BlockPos.class), any(BlockState.class), anyInt())).thenAnswer(call -> {
            var pos = call.getArgument(0, BlockPos.class).immutable();
            // Direct Level.setBlock rejects crown writes above the build limit.
            if (pos.getY() < MIN_Y || pos.getY() > MAX_Y) return false;
            BlockState next = call.getArgument(1);
            if (read(pos) == next) return false;
            if (next == before(pos)) edits.remove(pos);
            else edits.put(pos, next);
            return true;
        });
    }

    private BlockState before(BlockPos pos) {
        if (pos.getY() < MIN_Y || pos.getY() > MAX_Y) return Blocks.VOID_AIR.defaultBlockState();
        var ground = pos.getY() == 63 ? Blocks.GRASS_BLOCK : pos.getY() < 63 ? Blocks.DIRT : Blocks.AIR;
        return initial.getOrDefault(pos, ground.defaultBlockState());
    }

    private BlockState read(BlockPos pos) {
        return edits.getOrDefault(pos, before(pos));
    }

    private void grow(BufferedWriter out, Species species, int seed, int y, int blocked) throws Exception {
        grow(out, species, seed, y, blocked, -1, 1);
    }

    private void grow(BufferedWriter out, Species species, int seed, int y, int blocked, int corner, int stages)
            throws Exception {
        grow(out, species, seed, y, blocked, corner, stages, 0);
    }

    private void grow(BufferedWriter out, Species species, int seed, int y, int blocked, int corner, int stages,
            int obstructionX) throws Exception {
        grow(out, species, seed, y, blocked,
            new Site(corner, stages, corner < 0 ? 1 : 15, obstructionX, Blocks.STONE.defaultBlockState()));
    }

    private void grow(BufferedWriter out, Species species, int seed, int y, int blocked, Site site) throws Exception {
        initial.clear();
        edits.clear();
        // Bits 0..3 are NW, NE, SW, SE. The triggering sapling is always
        // mature, while TreeGrower matches its neighbors by block alone.
        int corner = site.corner;
        var anchor = new BlockPos(47, y, 47);
        var origin = anchor;
        if (species.name.equals("cherry_bees")) initial.put(anchor.offset(2, 0, 2), Blocks.DANDELION.defaultBlockState());
        for (int i = 0; i < 4; ++i) {
            if ((site.planted & (1 << i)) == 0) continue;
            var pos = anchor.offset(i & 1, 0, i >> 1);
            if (i == corner) origin = pos;
            initial.put(pos, species.sapling.defaultBlockState().setValue(SaplingBlock.STAGE, (site.stages >> i) & 1));
            initial.put(pos.below(), Blocks.GRASS_BLOCK.defaultBlockState());
        }
        var state = read(origin);
        if (state.getValue(SaplingBlock.STAGE) != 1) throw new AssertionError("Immature trigger");
        if (blocked != 0) {
            var at = origin.offset(site.obstructionX, blocked, 0);
            initial.put(at, site.obstruction);
            if (site.obstruction.is(Blocks.VINE) && site.obstruction.getValue(VineBlock.WEST)) {
                initial.put(at.west(), Blocks.OAK_LOG.defaultBlockState());
            }
        }
        random.setSeed(seed);
        boolean grown = species.grower.growTree(level, generator, origin, state, random);
        var type = SaplingBlock.treeTypeRT.get();
        SaplingBlock.treeTypeRT.remove();
        if (species.grower == TreeGrower.OAK) {
            boolean fancy = seed == 9 || seed == 36 || seed == 45 || seed == 54 || seed == 63;
            if (type != (fancy ? TreeType.BIG_TREE : TreeType.TREE)) throw new AssertionError(type);
        }
        String name = species.name;
        boolean expected = y == 64 && blocked != 2;
        if (species.grower == TreeGrower.JUNGLE) {
            boolean mega = site.planted == 15;
            if (type != (mega ? TreeType.JUNGLE : TreeType.SMALL_JUNGLE)) throw new AssertionError(type);
            name = mega ? "mega_jungle" : "jungle";
            // The highest cases use the maximum 31 and 12 block trunks.
            expected = y <= (mega ? 288 : 307) && (blocked == 0 ||
                (mega ? site.obstructionX > 2 : site.obstructionX > 1 || site.obstruction.is(Blocks.VINE)));
            boolean vines = edits.values().stream().anyMatch(block -> block.is(Blocks.VINE));
            if (vines != (grown && mega)) throw new AssertionError("Unexpected jungle vines for seed " + seed);
        } else if (species.grower == TreeGrower.CHERRY) {
            if (type != TreeType.CHERRY) throw new AssertionError(type);
            // Capture the nest block before any bees are populated.
            long nests = edits.values().stream().filter(b -> b.is(Blocks.BEE_NEST)).count();
            if (nests != (name.equals("cherry_bees") && seed != 0 ? 1 : 0)) throw new AssertionError(nests);
            // At the height limit seeds 0 and 1 draw eight and seven blocks respectively.
            expected = (blocked == 0 || site.obstructionX > 2) && y <= (seed == 1 ? 312 : 311);
        } else if (species.grower == TreeGrower.ACACIA) {
            if (type != TreeType.ACACIA) throw new AssertionError(type);
            // The high-altitude pair below both draw the maximum nine-block trunk.
            expected = y <= 310 && (blocked == 0 || site.obstructionX > 2);
        } else if (species.grower == TreeGrower.DARK_OAK || species.grower == TreeGrower.PALE_OAK) {
            var expectedType = species.grower == TreeGrower.DARK_OAK ? TreeType.DARK_OAK : TreeType.PALE_OAK;
            if (type != expectedType) throw new AssertionError(type);
            // Seed 27 is nine blocks high. Radius two starts at row eight.
            expected = site.planted == 15 && y <= 310 && (blocked == 0 || site.obstruction.is(Blocks.VINE)
                || (site.obstructionX == 2 && blocked == 2));
        } else if (corner >= 0) {
            boolean pine = type == TreeType.MEGA_PINE;
            if (!pine && type != TreeType.MEGA_REDWOOD) throw new AssertionError(type);
            name = pine ? "mega_pine" : "mega_spruce";
            if (y != 64) expected = y == (pine ? 301 : 297);
            if (grown && edits.values().stream().noneMatch(block -> block.is(Blocks.PODZOL))) {
                throw new AssertionError("Missing giant podzol");
            }
        }
        if (grown != expected || grown == edits.isEmpty()) {
            throw new AssertionError(species + " " + seed + " " + y + " " + blocked + " " + edits.size());
        }
        out.write("tree " + name + " " + seed + " " + y + " " + blocked + " " + grown + " "
            + random.nextLong() + " " + edits.size());
        if (corner >= 0) out.write(" " + corner + " " + site.stages);
        if (species.grower == TreeGrower.ACACIA || species.grower == TreeGrower.CHERRY) out.write(" " + site.obstructionX);
        if (species.grower == TreeGrower.DARK_OAK || species.grower == TreeGrower.PALE_OAK
                || species.grower == TreeGrower.JUNGLE) {
            out.write(" " + site.planted + " " + site.obstructionX + " " + Block.getId(site.obstruction));
        }
        out.newLine();
        for (var entry : edits.entrySet()) {
            var pos = entry.getKey();
            out.write(pos.getX() + " " + pos.getY() + " " + pos.getZ() + " " + Block.getId(entry.getValue()));
            out.newLine();
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var trace = new SaplingTrace();
        var oak = new Species("oak", Blocks.OAK_SAPLING, TreeGrower.OAK);
        var birch = new Species("birch", Blocks.BIRCH_SAPLING, TreeGrower.BIRCH);
        var spruce = new Species("spruce", Blocks.SPRUCE_SAPLING, TreeGrower.SPRUCE);
        var acacia = new Species("acacia", Blocks.ACACIA_SAPLING, TreeGrower.ACACIA);
        var darkOak = new Species("dark_oak", Blocks.DARK_OAK_SAPLING, TreeGrower.DARK_OAK);
        var paleOak = new Species("pale_oak", Blocks.PALE_OAK_SAPLING, TreeGrower.PALE_OAK);
        var cherry = new Species("cherry", Blocks.CHERRY_SAPLING, TreeGrower.CHERRY);
        var flowers = new Species("cherry_bees", Blocks.CHERRY_SAPLING, TreeGrower.CHERRY);
        var jungle = new Species("jungle", Blocks.JUNGLE_SAPLING, TreeGrower.JUNGLE);
        try (var out = Files.newBufferedWriter(Path.of(args[0]))) {
            for (var species : new Species[] {oak, birch, spruce}) {
                for (int seed = 0; seed < (species == oak ? 16 : 8); ++seed) {
                    trace.grow(out, species, seed, 64, 0);
                }
                trace.grow(out, species, 0, 64, 2);
                trace.grow(out, species, 0, 317, 0);
            }
            // These seeds select FANCY_OAK. The last tree clips below the obstruction.
            for (int seed : new int[] {36, 45, 54, 63}) trace.grow(out, oak, seed, 64, 0);
            trace.grow(out, oak, 9, 64, 2);
            trace.grow(out, oak, 9, 317, 0);
            trace.grow(out, oak, 54, 64, 8);

            // Each weighted branch gets all four trigger corners, an extreme
            // height roll, a blocked trunk and both sides of the height limit.
            var stages = new int[] {1, 6, 13, 15};
            for (int seed : new int[] {0, 4096}) {
                for (int corner = 0; corner < 4; ++corner) {
                    trace.grow(out, spruce, seed + corner, 64, 0, corner, stages[corner]);
                }
                trace.grow(out, spruce, seed == 0 ? 5 : 4100, 64, 0, 3, 8);
                trace.grow(out, spruce, seed, 64, 2, 1, 2);
                int ceiling = seed == 0 ? 301 : 297;
                trace.grow(out, spruce, seed, ceiling, 0, 2, 5);
                trace.grow(out, spruce, seed, ceiling + 1, 0, 2, 5);
            }

            // ForkingTrunkPlacer can skip the branch, bend in any direction
            // or start a second branch below the first valid trunk layer.
            for (int seed : new int[] {0, 1, 2, 3, 4, 5, 7, 9, 10, 14, 18, 20, 37, 69}) {
                trace.grow(out, acacia, seed, 64, 0);
            }
            trace.grow(out, acacia, 2, 64, 2);
            // Check either side of the radius-two clearance across the seam.
            for (int dx : new int[] {2, 3}) trace.grow(out, acacia, 2, 64, 3, -1, 1, dx);
            trace.grow(out, acacia, 18, 310, 0);
            trace.grow(out, acacia, 18, 311, 0);

            // Dark oak has no fallback tree. Exercise every trigger corner,
            // mixed stages, both crown caps and zero through nine branches.
            for (int seed : new int[] {0, 2, 4, 9, 11, 18, 26, 27, 125, 148}) {
                int corner = seed & 3;
                trace.grow(out, darkOak, seed, 64, 0, corner, stages[corner]);
            }
            for (int planted : new int[] {1, 7}) {
                trace.grow(out, darkOak, 27, 64, 0, new Site(0, 1, planted, 0, Blocks.STONE.defaultBlockState()));
            }
            trace.grow(out, darkOak, 27, 64, 2, 3, 8);
            trace.grow(out, darkOak, 27, 64, 2, 0, 1, 2);
            trace.grow(out, darkOak, 27, 64, 8, 0, 1, 2);
            // Both vines pass clearance but the NW trunk check skips this
            // row. Shape updates remove only the vine lacking support.
            var vine = Blocks.VINE.defaultBlockState();
            for (var state : new BlockState[] {vine, vine.setValue(VineBlock.WEST, true)}) {
                trace.grow(out, darkOak, 27, 64, 1, new Site(0, 1, 15, 0, state));
            }
            trace.grow(out, darkOak, 27, 310, 0, 2, 5);
            trace.grow(out, darkOak, 27, 311, 0, 2, 5);

            // TreeGrower selects PALE_OAK_BONEMEAL, without the pale
            // moss or creaking heart decorators of the terrain features.
            for (int seed : new int[] {0, 2, 9, 11, 18, 27, 125, 148}) {
                int corner = seed & 3;
                trace.grow(out, paleOak, seed, 64, 0, corner, stages[corner]);
            }
            for (int planted : new int[] {1, 7}) {
                trace.grow(out, paleOak, 27, 64, 0, new Site(0, 1, planted, 0, Blocks.STONE.defaultBlockState()));
            }
            trace.grow(out, paleOak, 27, 64, 2, 3, 8);
            trace.grow(out, paleOak, 27, 64, 8, 0, 1, 2);
            trace.grow(out, paleOak, 27, 310, 0, 2, 5);
            trace.grow(out, paleOak, 27, 311, 0, 2, 5);

            // One, two and three branches, including overlapping crowns and
            // hanging leaves crossing the chunk corners.
            for (int seed : new int[] {0, 1, 2, 3, 4, 5, 6, 7, 9, 13, 14, 18, 47}) {
                trace.grow(out, cherry, seed, 64, 0);
            }
            trace.grow(out, cherry, 1, 64, 2);
            for (int dx : new int[] {2, 3}) trace.grow(out, cherry, 1, 64, 2, -1, 1, dx);
            trace.grow(out, cherry, 1, 64, 6, -1, 1, 4);
            for (int y = 310; y <= 312; ++y) trace.grow(out, cherry, 0, y, 0);
            for (int y = 312; y <= 313; ++y) trace.grow(out, cherry, 1, y, 0);
            for (int seed : new int[] {0, 13, 18, 47}) trace.grow(out, flowers, seed, 64, 0);

            // Singles use JUNGLE_TREE_NO_VINE. Only a complete 2x2 square
            // selects the mega feature and both of its vine decorators.
            var single = new Site(0, 1, 1, 0, Blocks.STONE.defaultBlockState());
            for (int seed : new int[] {0, 1, 2, 3, 4, 5, 9, 13, 20}) {
                trace.grow(out, jungle, seed, 64, 0, single);
            }
            trace.grow(out, jungle, 5, 64, 0, new Site(2, 5, 7, 0, Blocks.STONE.defaultBlockState()));
            trace.grow(out, jungle, 5, 64, 2, single);
            for (int dx : new int[] {1, 2}) {
                trace.grow(out, jungle, 5, 64, 2, new Site(0, 1, 1, dx, Blocks.STONE.defaultBlockState()));
            }
            var attached = vine.setValue(VineBlock.WEST, true);
            trace.grow(out, jungle, 5, 64, 1, new Site(0, 1, 1, 0, attached));
            trace.grow(out, jungle, 5, 307, 0, single);
            trace.grow(out, jungle, 5, 308, 0, single);

            for (int seed : new int[] {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 18, 58, 63}) {
                int corner = seed & 3;
                trace.grow(out, jungle, seed, 64, 0, corner, stages[corner]);
            }
            // A blocked square restores all four stages without trying
            // the single feature. Mega jungle also treats vines as barriers.
            trace.grow(out, jungle, 63, 64, 2, 3, 8);
            for (int dx : new int[] {2, 3}) trace.grow(out, jungle, 63, 64, 2, 0, 1, dx);
            trace.grow(out, jungle, 63, 64, 1, new Site(0, 1, 15, 0, attached));
            trace.grow(out, jungle, 63, 288, 0, 2, 5);
            trace.grow(out, jungle, 63, 289, 0, 2, 5);
        }
    }
}
