import io.canvasmc.canvas.WorldConfig;
import io.papermc.paper.configuration.WorldConfiguration;
import java.io.BufferedWriter;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.SplittableRandom;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.item.BoneMealItem;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.BlockGetter;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.CropBlock;
import net.minecraft.world.level.block.FarmlandBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.chunk.LevelChunk;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockFadeEvent;
import org.spigotmc.SpigotWorldConfig;
import static org.mockito.Mockito.*;

/** Execute the assembled block methods. Supply only the world, settings and
 * uncancelled block writes. Block IDs come from the loaded Canvas registry. */
public final class FarmingTrace {
    private final Map<BlockPos, BlockState> cells = new HashMap<>();
    private final RandomSource random = RandomSource.create(0);
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final Method speed;
    private int light;

    private FarmingTrace() throws Exception {
        speed = CropBlock.class.getDeclaredMethod("getGrowthSpeed", Block.class, BlockGetter.class, BlockPos.class);
        speed.setAccessible(true);
        var config = mock(SpigotWorldConfig.class);
        config.wheatModifier = config.carrotModifier = config.potatoModifier = config.beetrootModifier
            = config.torchFlowerModifier = 100;
        var field = Level.class.getDeclaredField("spigotConfig");
        field.setAccessible(true);
        field.set(level, config);
        var paper = mock(WorldConfiguration.class);
        paper.tickRates = paper.new TickRates();
        when(level.paperConfig()).thenReturn(paper);
        var canvas = mock(WorldConfig.class);
        canvas.farming = new WorldConfig.Farming();
        when(level.canvasConfig()).thenReturn(canvas);
        when(level.getRandom()).thenReturn(random);
        when(level.getRawBrightness(any(BlockPos.class), eq(0))).thenAnswer(call -> light);
        when(level.getBlockState(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)));
        var chunk = mock(LevelChunk.class, withSettings().stubOnly());
        when(level.getChunk(anyInt(), anyInt())).thenReturn(chunk);
        when(chunk.getBlockStateFinal(anyInt(), anyInt(), anyInt())).thenAnswer(call ->
            read(new BlockPos((int)call.getArgument(0), (int)call.getArgument(1), (int)call.getArgument(2))));
        when(level.setBlockAndUpdate(any(BlockPos.class), any(BlockState.class))).thenAnswer(call -> {
            cells.put(call.getArgument(0), call.getArgument(1));
            return true;
        });
    }

    private BlockState read(BlockPos pos) {
        return cells.getOrDefault(pos, Blocks.AIR.defaultBlockState());
    }

    private void crops(BufferedWriter out) throws Exception {
        var seeds = new SplittableRandom(5023);
        for (var crop : List.of(Blocks.WHEAT, Blocks.CARROTS, Blocks.POTATOES, Blocks.BEETROOTS, Blocks.TORCHFLOWER_CROP)) {
            for (var state : crop.getStateDefinition().getPossibleStates()) {
                for (int layout = 0; layout < 7; ++layout) {
                    cells.clear();
                    light = layout == 6 ? 0 : 15;
                    var pos = new BlockPos(47, light == 0 ? 40 : 64, 47);
                    for (int x = -1; x <= 1; ++x) for (int z = -1; z <= 1; ++z) {
                        var at = pos.offset(x, 0, z);
                        boolean center = x == 0 && z == 0;
                        var soil = Blocks.FARMLAND.defaultBlockState().setValue(FarmlandBlock.MOISTURE,
                            layout < 2 ? 0 : layout == 5 ? Math.floorMod(x + 3 * z, 8) : 7);
                        boolean gap = layout == 0 && !center || layout == 5 && x == -1 && z == 0;
                        cells.put(at.below(), gap ? Blocks.DIRT.defaultBlockState() : soil);
                        if (center || layout == 2 && z == 0 || layout == 3 && (x == 0 || z == 0)
                            || layout == 4 && x == z) cells.put(at, state);
                        if (layout == 5 && x == 1 && z == 1) {
                            cells.put(at, (crop == Blocks.WHEAT ? Blocks.CARROTS : Blocks.WHEAT).defaultBlockState());
                        }
                    }
                    float growth = (float)speed.invoke(null, crop, level, pos);
                    out.write("plot " + pos.getY() + " " + growth + " " + state.isRandomlyTicking());
                    for (int x = -1; x <= 1; ++x) for (int z = -1; z <= 1; ++z) {
                        var at = pos.offset(x, 0, z);
                        out.write(" " + Block.getId(read(at.below())) + " " + Block.getId(read(at)));
                    }
                    out.newLine();
                    for (int i = 0; i < 12; ++i) {
                        long seed = seeds.nextLong();
                        cells.put(pos, state);
                        random.setSeed(seed);
                        if (state.isRandomlyTicking()) state.randomTick(level, pos, random);
                        out.write("draw " + seed + " " + Block.getId(read(pos)) + " " + random.nextLong());
                        cells.put(pos, state);
                        random.setSeed(seed);
                        var meal = new ItemStack(Items.BONE_MEAL);
                        boolean accepted = BoneMealItem.growCrop(meal, level, pos);
                        if (accepted != meal.isEmpty()) throw new AssertionError("inconsistent bone meal consumption");
                        out.write(" " + accepted + " " + Block.getId(read(pos)) + " " + random.nextLong());
                        out.newLine();
                    }
                }
            }
        }
    }

    private void soil(BufferedWriter out) throws Exception {
        var pos = new BlockPos(31, 63, 31);
        for (int n = 0; n <= 7; ++n) for (var crop : List.of(Blocks.AIR, Blocks.WHEAT)) {
            for (var delta : List.of(new BlockPos(5, 0, 0), new BlockPos(0, 2, 0), new BlockPos(4, 0, 4),
                    new BlockPos(-4, 1, 4), new BlockPos(1, 0, -1))) {
                cells.clear();
                var farmland = Blocks.FARMLAND.defaultBlockState().setValue(FarmlandBlock.MOISTURE, n);
                var water = delta.getX() == 1 ? Blocks.OAK_SLAB.defaultBlockState().setValue(BlockStateProperties.WATERLOGGED, true)
                    : Blocks.WATER.defaultBlockState();
                cells.put(pos, farmland);
                cells.put(pos.above(), crop.defaultBlockState());
                cells.put(pos.offset(delta), water);
                farmland.randomTick(level, pos, random);
                out.write("soil " + Block.getId(farmland) + " " + Block.getId(read(pos.above())) + " "
                    + delta.getX() + " " + delta.getY() + " " + delta.getZ() + " " + Block.getId(water)
                    + " " + Block.getId(read(pos)));
                out.newLine();
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        var trace = new FarmingTrace();
        var fade = mock(BlockFadeEvent.class);
        try (var out = Files.newBufferedWriter(Path.of(args[0]));
             var events = mockStatic(CraftEventFactory.class, call -> switch (call.getMethod().getName()) {
                 case "handleMoistureChangeEvent", "handleBlockGrowEvent" -> {
                     trace.cells.put(call.getArgument(1), call.getArgument(2));
                     yield true;
                 }
                 case "callBlockFadeEvent" -> fade;
                 default -> throw new AssertionError(call.getMethod());
             })) {
            trace.crops(out);
            trace.soil(out);
        }
    }
}
