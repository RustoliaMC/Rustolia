import ca.spottedleaf.moonrise.common.util.TickThread;
import io.papermc.paper.configuration.GlobalConfiguration;
import io.papermc.paper.configuration.WorldConfiguration;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import java.io.BufferedWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.SplittableRandom;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.tags.BlockTags;
import net.minecraft.util.RandomSource;
import net.minecraft.world.entity.player.Abilities;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.context.BlockPlaceContext;
import net.minecraft.world.item.context.UseOnContext;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.BambooStalkBlock;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BambooLeaves;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.redstone.CollectingNeighborUpdater;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.plugin.PluginManager;
import org.spigotmc.SpigotWorldConfig;
import static org.mockito.Mockito.*;

/** Real Canvas bamboo callbacks on a sparse column, with uncancelled spreads.
 * Player bone meal goes through ItemStack.useOn and its ordered capture pass. */
public final class BambooTrace {
    private static final BlockPos AT = new BlockPos(47, 64, 47);
    private final BlockState AIR = Blocks.AIR.defaultBlockState();
    private final BlockState DIRT = Blocks.DIRT.defaultBlockState();
    private final BlockState THIN = Blocks.BAMBOO.defaultBlockState();
    private final BlockState THICK = THIN.setValue(BambooStalkBlock.AGE, 1);
    private final Map<BlockPos, BlockState> cells = new HashMap<>();
    private final RegionizedWorldData region = mock(RegionizedWorldData.class);
    private final WorldConfiguration paper = mock(WorldConfiguration.class);
    private final CraftWorld world = mock(CraftWorld.class);
    private final LevelChunk chunk = mock(LevelChunk.class, withSettings().stubOnly());
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(this::answer));
    private final CollectingNeighborUpdater neighbors = new CollectingNeighborUpdater(level, 512);
    private final RandomSource random = RandomSource.create(0);
    private final UseOnContext context = mock(UseOnContext.class);
    private final BufferedWriter out;
    private BlockPos target;
    private ItemStack meal;
    private int delay;

    private BambooTrace(BufferedWriter out) throws Exception {
        this.out = out;
        var spigot = mock(SpigotWorldConfig.class);
        spigot.bambooModifier = 100;
        var config = Level.class.getDeclaredField("spigotConfig");
        config.setAccessible(true);
        config.set(level, spigot);
        // Canvas caches the build bounds directly in Level.
        for (var name : List.of("minY", "maxY")) {
            var field = Level.class.getDeclaredField(name);
            field.setAccessible(true);
            field.setInt(level, name.equals("minY") ? -64 : 319);
        }
        paper.maxGrowthHeight = paper.new MaxGrowthHeight();
        paper.maxGrowthHeight.bamboo = paper.maxGrowthHeight.new Bamboo();
        for (var name : List.of("capturedBlockStates", "capturedBlockEntities")) {
            var field = RegionizedWorldData.class.getField(name);
            field.setAccessible(true);
            field.set(region, new LinkedHashMap<>());
        }
        when(world.getHandle()).thenReturn(level);
        when(chunk.getBlockState(any(BlockPos.class))).thenAnswer(call -> committed(call.getArgument(0)));
        when(chunk.getFluidState(any(BlockPos.class))).thenAnswer(call -> committed(call.getArgument(0)).getFluidState());
        var player = mock(Player.class);
        when(player.getAbilities()).thenReturn(new Abilities());
        when(context.getPlayer()).thenReturn(player);
        when(context.getLevel()).thenReturn(level);
        when(context.getClickedFace()).thenReturn(Direction.UP);
        when(context.getClickedPos()).thenAnswer(call -> target);
        when(context.getItemInHand()).thenAnswer(call -> meal);
    }

    private BlockState committed(BlockPos pos) {
        if (pos.getY() < -64 || pos.getY() >= 320) return Blocks.VOID_AIR.defaultBlockState();
        return cells.getOrDefault(pos, AIR);
    }

    private Object answer(org.mockito.invocation.InvocationOnMock call) throws Throwable {
        return switch (call.getMethod().getName()) {
            case "getWorld" -> world;
            case "getMinecraftWorld" -> level;
            case "getCurrentWorldData" -> region;
            case "paperConfig" -> paper;
            case "getRandom" -> random;
            case "isInsideBuildHeight", "isOutsideBuildHeight", "isEmptyBlock",
                 "notifyAndUpdatePhysics", "checkCapturedTreeStateForObserverNotify" -> call.callRealMethod();
            case "getChunkIfLoaded" -> chunk;
            case "getRawBrightness" -> call.getArgument(0, BlockPos.class).getY() < 64 ? 0 : 15;
            case "getBlockState" -> {
                // Level sees provisional writes. BambooStalkBlock also reads
                // directly from LevelChunk, which sees only committed blocks.
                BlockPos pos = call.getArgument(0);
                var pending = region.captureTreeGeneration ? region.capturedBlockStates.get(pos) : null;
                yield pending == null ? committed(pos) : pending.getHandle();
            }
            case "setBlock" -> {
                if (region.captureTreeGeneration) yield call.callRealMethod();
                var pos = call.getArgument(0, BlockPos.class).immutable();
                if (level.isOutsideBuildHeight(pos)) yield false;
                BlockState next = call.getArgument(1);
                var old = committed(pos);
                if (old == next) yield false;
                cells.put(pos, next);
                level.notifyAndUpdatePhysics(pos, null, old, next, next, call.getArgument(2),
                    call.getArguments().length == 4 ? call.getArgument(3) : 512);
                yield true;
            }
            case "neighborShapeChanged" -> {
                neighbors.shapeUpdate(call.getArgument(0), call.getArgument(3), call.getArgument(1),
                    call.getArgument(2), call.getArgument(4), call.getArgument(5));
                yield null;
            }
            case "scheduleTick" -> {
                if (call.getArgument(1) != Blocks.BAMBOO || !AT.equals(call.getArgument(0)))
                    throw new AssertionError("Unexpected bamboo tick");
                delay = call.getArgument(2);
                yield null;
            }
            case "destroyBlock" -> {
                if (!(boolean)call.getArgument(1)) throw new AssertionError("Expected drops");
                cells.remove(call.getArgument(0));
                yield true;
            }
            default -> RETURNS_DEFAULTS.answer(call);
        };
    }

    private void placement() throws Exception {
        var place = mock(BlockPlaceContext.class);
        when(place.getLevel()).thenReturn(level);
        when(place.getClickedPos()).thenReturn(AT);
        var bases = new ArrayList<>(List.of(AIR, Blocks.STONE.defaultBlockState(),
            Blocks.FARMLAND.defaultBlockState(), Blocks.CLAY.defaultBlockState(), THICK));
        for (var block : BuiltInRegistries.BLOCK) {
            var state = block.defaultBlockState();
            if (state.is(BlockTags.SUPPORTS_BAMBOO)) bases.add(state);
        }
        for (var below : bases) for (var current : List.of(AIR, Blocks.WATER.defaultBlockState(), Blocks.LAVA.defaultBlockState())) {
            for (var above : List.of(AIR, THIN, THICK)) {
                cells.put(AT.below(), below);
                cells.put(AT, current);
                cells.put(AT.above(), above);
                var result = Blocks.BAMBOO.getStateForPlacement(place);
                out.write("place " + Block.getId(below) + " " + Block.getId(current) + " "
                    + Block.getId(above) + " " + (result == null ? -1 : Block.getId(result)));
                out.newLine();
            }
        }
    }

    private void support() throws Exception {
        var states = new ArrayList<>(Blocks.BAMBOO.getStateDefinition().getPossibleStates());
        states.add(Blocks.BAMBOO_SAPLING.defaultBlockState());
        for (var below : List.of(AIR, DIRT)) for (var state : states) {
            cells.clear();
            cells.put(AT.below(), below);
            cells.put(AT, state);
            if (state.is(Blocks.BAMBOO)) {
                state.tick(level, AT, random);
                out.write("tick " + Block.getId(below) + " " + Block.getId(state) + " " + Block.getId(committed(AT)));
                out.newLine();
                cells.put(AT, state);
            }
            for (var above : List.of(AIR, THIN, THICK)) for (var face : List.of(Direction.UP, Direction.DOWN, Direction.EAST)) {
                cells.put(AT.above(), above);
                delay = -1;
                var neighbor = AT.relative(face);
                var result = state.updateShape(level, level, AT, face, neighbor, committed(neighbor), random);
                out.write("shape " + Block.getId(below) + " " + Block.getId(state) + " " + Block.getId(above)
                    + " " + face.get3DDataValue() + " " + state.canSurvive(level, AT) + " "
                    + Block.getId(result) + " " + delay);
                out.newLine();
            }
        }
    }

    private String column(BlockPos base, int count) {
        var result = new StringBuilder();
        for (int i = 0; i < count; ++i) result.append(' ').append(Block.getId(committed(base.above(i))));
        return result.toString();
    }

    // Height zero denotes the sapling. Positive heights are stalks, indexed
    // from the bottom, with up to two free cells for a bone meal roll.
    private void grow(boolean natural, int y, int height, int index, long seed, int blocker, boolean done)
            throws Exception {
        cells.clear();
        var base = new BlockPos(47, y, 47);
        int size = Math.max(height, 1);
        cells.put(base.below(), DIRT);
        if (height == 0) cells.put(base, Blocks.BAMBOO_SAPLING.defaultBlockState());
        for (int i = 0; i < height; ++i) {
            var state = height < 4 ? THIN : THICK;
            if (i > 0 && i >= height - 3) {
                var leaves = height >= 4 && i >= height - 2 ? BambooLeaves.LARGE : BambooLeaves.SMALL;
                state = state.setValue(BambooStalkBlock.LEAVES, leaves);
            }
            if (done && i == height - 1) state = state.setValue(BambooStalkBlock.STAGE, 1);
            cells.put(base.above(i), state);
        }
        if (blocker > 0) cells.put(base.above(size - 1 + blocker), Blocks.STONE.defaultBlockState());
        int count = Math.min(size + 2, 320 - y);
        var initial = column(base, count);
        target = base.above(index);
        var state = committed(target);
        random.setSeed(seed);
        boolean used = false;
        if (natural) {
            if (state.isRandomlyTicking()) state.randomTick(level, target, random);
        } else {
            meal = new ItemStack(Items.BONE_MEAL);
            used = meal.useOn(context).consumesAction();
            if (used != meal.isEmpty()) throw new AssertionError("Bone meal consumption");
        }
        out.write("grow " + natural + " " + y + " " + seed + " " + index + " " + state.isRandomlyTicking()
            + " " + used + " " + random.nextLong() + " " + count + initial + column(base, count));
        out.newLine();
    }

    private void growth() throws Exception {
        var seeds = new SplittableRandom(5341);
        for (int height = 0; height <= BambooStalkBlock.MAX_HEIGHT; ++height) {
            int top = Math.max(0, height - 1);
            for (int i = 0; i < 12; ++i) {
                grow(true, 64, height, top, seeds.nextLong(), 0, false);
                grow(false, 64, height, i % 3 == 0 ? 0 : i % 3 == 1 ? top / 2 : top, seeds.nextLong(), 0, false);
            }
            for (boolean natural : List.of(false, true)) {
                grow(natural, 64, height, top, 4096, 1, false);
                grow(natural, 24, height, top, 4096, 0, false);
                if (height > 0) grow(natural, 64, height, top, 4096, 0, true);
                if (height > 1) grow(natural, 64, height, 0, 4096, 0, true);
            }
            grow(false, 64, height, top, 0, 2, false);
        }
        for (int height : List.of(0, 1, 3, 11, 15)) {
            int size = Math.max(1, height);
            grow(false, 320 - size, height, 0, 0, 0, false);
            grow(false, 319 - size, height, 0, 0, 0, false);
            grow(true, 320 - size, height, size - 1, 4096, 0, false);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        var config = new GlobalConfiguration();
        config.unsupportedSettings = config.new UnsupportedSettings();
        var plugins = mock(PluginManager.class);
        try (var out = Files.newBufferedWriter(Path.of(args[0]));
             var globals = mockStatic(GlobalConfiguration.class);
             var bukkit = mockStatic(Bukkit.class);
             var threads = mockStatic(TickThread.class, call ->
                 call.getMethod().getName().equals("isTickThreadFor") ? true : RETURNS_DEFAULTS.answer(call))) {
            globals.when(GlobalConfiguration::get).thenReturn(config);
            bukkit.when(Bukkit::getPluginManager).thenReturn(plugins);
            var trace = new BambooTrace(out);
            trace.placement();
            trace.support();
            trace.growth();
        }
    }
}
