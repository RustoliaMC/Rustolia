import io.papermc.paper.configuration.WorldConfiguration;
import java.io.BufferedWriter;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.Difficulty;
import net.minecraft.world.attribute.EnvironmentAttributeSystem;
import net.minecraft.world.item.DyeColor;
import net.minecraft.world.level.BlockGetter;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.LevelReader;
import net.minecraft.world.level.block.BaseFireBlock;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.FireBlock;
import net.minecraft.world.level.block.SoulFireBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.block.state.properties.SlabType;
import net.minecraft.world.level.dimension.BuiltinDimensionTypes;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockFadeEvent;
import org.bukkit.event.block.BlockIgniteEvent;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

/** Run the assembled fire callbacks. The sparse Overworld supplies weather and
 * the spread gate, accepts all events and records writes without neighbor ticks. */
public final class FireTrace {
    private final BlockPos pos = new BlockPos(47, 70, 47);
    private final Map<BlockPos, BlockState> initial = new HashMap<>();
    private final Map<BlockPos, BlockState> edits = new TreeMap<>();
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final RandomSource random = RandomSource.create(0);
    private boolean rain, spread;
    private int delay;

    private FireTrace() throws Exception {
        var registries = RegistryDump.load().compositeAccess();
        when(level.dimensionType()).thenReturn(registries.getOrThrow(BuiltinDimensionTypes.OVERWORLD).value());
        var paper = mock(WorldConfiguration.class);
        paper.environment = paper.new Environment();
        when(level.paperConfig()).thenReturn(paper);
        when(level.getDifficulty()).thenReturn(Difficulty.NORMAL);
        when(level.environmentAttributes()).thenReturn(EnvironmentAttributeSystem.builder().build());
        when(level.canSpreadFireAround(pos)).thenAnswer(call -> spread);
        when(level.isRaining()).thenAnswer(call -> rain);
        when(level.isRainingAt(any(BlockPos.class))).thenAnswer(call -> rain);
        when(level.getRandom()).thenReturn(random);
        when(level.getBlockState(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)));
        when(level.isEmptyBlock(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)).isAir());
        when(level.removeBlock(any(BlockPos.class), eq(false))).thenAnswer(call ->
            write(call.getArgument(0), Blocks.AIR.defaultBlockState()));
        when(level.setBlock(any(BlockPos.class), any(BlockState.class), anyInt())).thenAnswer(call ->
            write(call.getArgument(0), call.getArgument(1)));
        doAnswer(call -> {
            if (delay != 0) throw new AssertionError("Multiple fire ticks");
            delay = call.getArgument(2);
            return null;
        }).when(level).scheduleTick(eq(pos), eq(Blocks.FIRE), anyInt());
    }

    private BlockState before(BlockPos p) {
        return initial.getOrDefault(p, Blocks.AIR.defaultBlockState());
    }

    private BlockState read(BlockPos p) {
        return edits.getOrDefault(p, before(p));
    }

    private boolean write(BlockPos p, BlockState state) {
        if (read(p) == state) return false;
        if (before(p) == state) edits.remove(p);
        else edits.put(p.immutable(), state);
        return true;
    }

    private static Method fireMethod(String name, Class<?>... parameters) throws Exception {
        var method = FireBlock.class.getDeclaredMethod(name, parameters);
        method.setAccessible(true);
        return method;
    }

    private void odds(BufferedWriter out) throws Exception {
        var ignite = fireMethod("getIgniteOdds", BlockState.class);
        var burn = fireMethod("getBurnOdds", BlockState.class);
        var infinite = level.dimensionType().infiniburn();
        for (var state : Block.BLOCK_STATE_REGISTRY) {
            out.write("odds " + Block.getId(state) + " " + ignite.invoke(Blocks.FIRE, state)
                + " " + burn.invoke(Blocks.FIRE, state) + " " + state.is(infinite)
                + " " + SoulFireBlock.canSurviveOnBlock(state)
                + " " + state.isFaceSturdy(EmptyBlockGetter.INSTANCE, BlockPos.ZERO, Direction.UP) + "\n");
        }
    }

    private void neighbors(BufferedWriter out) throws Exception {
        for (var direction : Direction.values()) out.write(" " + Block.getId(before(pos.relative(direction))));
    }

    private void placement(BufferedWriter out) throws Exception {
        // Use the LevelReader branch of updateShape so an unsupported fire
        // returns air without consulting a plugin manager.
        var reader = mock(LevelReader.class, withSettings().stubOnly());
        when(reader.getBlockState(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)));
        var valid = fireMethod("isValidFireLocation", BlockGetter.class, BlockPos.class);
        var fire = Blocks.FIRE.defaultBlockState().setValue(FireBlock.AGE, 7);
        var oak = Blocks.OAK_SLAB.defaultBlockState();
        var wet = oak.setValue(BlockStateProperties.WATERLOGGED, true);
        var stone = Blocks.STONE_SLAB.defaultBlockState();
        for (var below : List.of(Blocks.AIR.defaultBlockState(), Blocks.STONE.defaultBlockState(),
            Blocks.NETHERRACK.defaultBlockState(), Blocks.BEDROCK.defaultBlockState(),
            Blocks.SOUL_SOIL.defaultBlockState(), Blocks.SOUL_SAND.defaultBlockState(),
            Blocks.MAGMA_BLOCK.defaultBlockState(), Blocks.OAK_PLANKS.defaultBlockState(),
            Blocks.OAK_LEAVES.defaultBlockState(), Blocks.WATER.defaultBlockState(),
            oak, wet, wet.setValue(BlockStateProperties.SLAB_TYPE, SlabType.TOP),
            stone, stone.setValue(BlockStateProperties.SLAB_TYPE, SlabType.TOP), Blocks.GLASS.defaultBlockState())) {
            initial.put(pos.below(), below);
            for (int mask = 0; mask < 32; ++mask) {
                int bit = 1;
                for (var direction : Direction.values()) {
                    if (direction == Direction.DOWN) continue;
                    initial.put(pos.relative(direction), (mask & bit) == 0 ? wet : oak);
                    bit <<= 1;
                }
                var placed = BaseFireBlock.getState(reader, pos);
                var shape = fire.updateShape(reader, level, pos, Direction.DOWN, pos.below(), below, random);
                out.write("place");
                neighbors(out);
                out.write(" " + Block.getId(placed) + " " + placed.canSurvive(reader, pos)
                    + " " + Block.getId(shape) + " " + valid.invoke(Blocks.FIRE, reader, pos) + "\n");
            }
        }
    }

    private void tick(BufferedWriter out, int seed, int age, Block below, boolean raining, boolean enabled,
                      boolean fuel) throws Exception {
        edits.clear();
        initial.clear();
        initial.put(pos.below(), below.defaultBlockState());
        if (fuel) {
            initial.put(pos.east(), Blocks.OAK_PLANKS.defaultBlockState());
            initial.put(pos.west(), Blocks.WOOL.pick(DyeColor.WHITE).defaultBlockState());
            initial.put(pos.above(), Blocks.OAK_LEAVES.defaultBlockState());
            initial.put(pos.north(), Blocks.HAY_BLOCK.defaultBlockState());
            initial.put(pos.south(), Blocks.OAK_SLAB.defaultBlockState().setValue(BlockStateProperties.WATERLOGGED, true));
        }
        var start = Blocks.FIRE.defaultBlockState().setValue(FireBlock.AGE, age);
        initial.put(pos, start);
        rain = raining;
        spread = enabled;
        delay = 0;
        random.setSeed(seed);
        start.tick(level, pos, random);
        if (delay == 0) throw new AssertionError("Missing scheduled fire tick");
        out.write("tick " + seed + " " + Block.getId(start));
        neighbors(out);
        out.write(" " + rain + " " + spread + " " + delay + " " + random.nextInt());
        for (var entry : edits.entrySet()) {
            var d = entry.getKey().subtract(pos);
            out.write(" " + d.getX() + " " + d.getY() + " " + d.getZ() + " " + Block.getId(entry.getValue()));
        }
        out.newLine();
    }

    private void ticks(BufferedWriter out) throws Exception {
        var manager = mock(PluginManager.class);
        var fade = mock(BlockFadeEvent.class);
        var ignite = mock(BlockIgniteEvent.class);
        try (var bukkit = mockStatic(Bukkit.class);
             var events = mockStatic(CraftEventFactory.class, call -> switch (call.getMethod().getName()) {
                 case "callBlockFadeEvent" -> fade;
                 case "callBlockIgniteEvent" -> ignite;
                 case "handleBlockSpreadEvent" -> write(call.getArgument(2), call.getArgument(3));
                 default -> throw new AssertionError(call.getMethod());
             })) {
            bukkit.when(Bukkit::getPluginManager).thenReturn(manager);
            for (int age : new int[] {0, 3, 4, 15}) {
                for (int seed : new int[] {-7, 0, 1, 42}) for (var below : List.of(Blocks.STONE,
                    Blocks.NETHERRACK, Blocks.OAK_PLANKS)) {
                    for (boolean raining : new boolean[] {false, true}) for (boolean enabled : new boolean[] {false, true}) {
                        tick(out, seed, age, below, raining, enabled, false);
                    }
                }
                for (int seed = 0; seed < 16; ++seed) tick(out, seed, age, Blocks.STONE, false, true, true);
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var trace = new FireTrace();
        try (var out = Files.newBufferedWriter(Path.of(args[0]))) {
            trace.odds(out);
            trace.placement(out);
            trace.ticks(out);
        }
    }
}
