import io.canvasmc.canvas.WorldConfig;
import io.papermc.paper.configuration.GlobalConfiguration;
import java.io.BufferedWriter;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.Registries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.attribute.EnvironmentAttributeSystem;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.context.BlockPlaceContext;
import net.minecraft.world.level.LightLayer;
import net.minecraft.world.level.biome.Biomes;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.SnowLayerBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.block.state.properties.SlabType;
import net.minecraft.world.level.gamerules.GameRules;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockFadeEvent;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

/** Run the assembled callbacks on an empty Overworld column. Canvas receives
 * the selected surface, biome, weather and block light as fixture inputs. */
public final class SnowTrace {
    private final Map<BlockPos, BlockState> cells = new HashMap<>();
    private final BlockPos top = new BlockPos(47, 68, 47);
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final WorldConfig config = mock(WorldConfig.class);
    private int light, height;
    private boolean raining, cold;

    private SnowTrace() throws Exception {
        var global = new GlobalConfiguration();
        global.unsupportedSettings = global.new UnsupportedSettings();
        var setter = GlobalConfiguration.class.getDeclaredMethod("set", GlobalConfiguration.class);
        setter.setAccessible(true);
        setter.invoke(null, global);
        var biomes = RegistryDump.load().compositeAccess().lookupOrThrow(Registries.BIOME);
        var plains = biomes.getOrThrow(Biomes.PLAINS);
        var snowy = biomes.getOrThrow(Biomes.SNOWY_PLAINS);
        when(level.getBiome(top)).thenAnswer(call -> cold ? snowy : plains);
        when(level.getHeightmapPos(Heightmap.Types.MOTION_BLOCKING, top)).thenReturn(top);
        when(level.getSeaLevel()).thenReturn(63);
        when(level.isInsideBuildHeight(anyInt())).thenReturn(true);
        when(level.isRaining()).thenAnswer(call -> raining);
        var rules = mock(GameRules.class);
        when(level.getGameRules()).thenReturn(rules);
        when(rules.get(GameRules.MAX_SNOW_ACCUMULATION_HEIGHT)).thenAnswer(call -> height);
        when(level.canvasConfig()).thenReturn(config);
        when(level.environmentAttributes()).thenReturn(EnvironmentAttributeSystem.builder().build());
        when(level.getBrightness(eq(LightLayer.BLOCK), any(BlockPos.class))).thenAnswer(call -> light);
        when(level.getBlockState(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)));
        when(level.getFluidState(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)).getFluidState());
        when(level.isWaterAt(any(BlockPos.class))).thenCallRealMethod();
        when(level.removeBlock(any(BlockPos.class), anyBoolean())).thenCallRealMethod();
        when(level.setBlockAndUpdate(any(BlockPos.class), any(BlockState.class))).thenCallRealMethod();
        when(level.setBlock(any(BlockPos.class), any(BlockState.class), anyInt())).thenAnswer(call -> {
            cells.put(call.getArgument(0), call.getArgument(1));
            return true;
        });
        doCallRealMethod().when(level).tickPrecipitation(top);
        var server = mock(CraftServer.class);
        var manager = mock(PluginManager.class);
        when(server.getPluginManager()).thenReturn(manager);
        when(level.getCraftServer()).thenReturn(server);
        when(level.checkEntityCollision(any(), isNull(), any(), any(), eq(true))).thenReturn(true);
    }

    private BlockState read(BlockPos pos) {
        return cells.getOrDefault(pos, Blocks.AIR.defaultBlockState());
    }

    private static BlockState snow(int layers) {
        return Blocks.SNOW.defaultBlockState().setValue(SnowLayerBlock.LAYERS, layers);
    }

    private void placement(BufferedWriter out) throws Exception {
        var slab = Blocks.OAK_SLAB.defaultBlockState();
        var stone = Blocks.STONE.defaultBlockState();
        var air = Blocks.AIR.defaultBlockState();
        for (var below : List.of(stone, air, slab, slab.setValue(BlockStateProperties.SLAB_TYPE, SlabType.TOP),
            Blocks.WATER.defaultBlockState(), Blocks.HONEY_BLOCK.defaultBlockState(), Blocks.SOUL_SAND.defaultBlockState(),
            Blocks.MUD.defaultBlockState(), Blocks.OAK_LEAVES.defaultBlockState(), Blocks.BARRIER.defaultBlockState(), Blocks.ICE.defaultBlockState(),
            Blocks.PACKED_ICE.defaultBlockState(), Blocks.BLUE_ICE.defaultBlockState(), snow(7), snow(8))) {
            cells.put(top.below(), below);
            out.write("support " + Block.getId(below) + " " + snow(1).canSurvive(level, top));
            out.newLine();
        }
        Method placement = BlockItem.class.getDeclaredMethod("getPlacementState", BlockPlaceContext.class);
        placement.setAccessible(true);
        cells.put(top.below(), stone);
        cells.put(top.east().below(), stone);
        for (int n = 0; n <= 8; ++n) for (var face : List.of(Direction.UP, Direction.EAST)) {
            var clicked = n == 0 ? stone : snow(n);
            for (var adjacent : face == Direction.UP ? List.of(air) : List.of(air, stone, snow(2), snow(8))) {
                cells.put(top, clicked);
                cells.put(top.relative(face), adjacent);
                var hit = new BlockHitResult(Vec3.atCenterOf(top), face, top, false);
                var context = new BlockPlaceContext(level, null, InteractionHand.MAIN_HAND, new ItemStack(Items.SNOW), hit);
                var next = context.canPlace() ? (BlockState)placement.invoke(Items.SNOW, context) : null;
                int target = next == null ? -1 : context.getClickedPos().equals(top) ? 0 : 1;
                out.write("plant " + face.ordinal() + " " + Block.getId(clicked) + " " + Block.getId(adjacent)
                    + " " + target + " " + Block.getId(next));
                out.newLine();
            }
        }
    }

    private void melt(BufferedWriter out) throws Exception {
        var random = RandomSource.create(5023);
        for (boolean off : List.of(false, true)) {
            config.disableSnowLightChecks = off;
            for (int n = 0; n <= 8; ++n) {
                var state = n == 0 ? Blocks.ICE.defaultBlockState() : snow(n);
                for (int blockLight : List.of(0, 9, 10, 11, 12)) {
                    if (n == 8 && blockLight > 0) continue;
                    cells.clear();
                    cells.put(top, state);
                    light = blockLight;
                    state.randomTick(level, top, random);
                    out.write("melt " + off + " " + Block.getId(state) + " " + light + " " + Block.getId(read(top)));
                    out.newLine();
                }
            }
        }
    }

    private void weather(BufferedWriter out) throws Exception {
        var water = Blocks.WATER.defaultBlockState();
        var wetSlab = Blocks.OAK_SLAB.defaultBlockState().setValue(BlockStateProperties.WATERLOGGED, true);
        var air = Blocks.AIR.defaultBlockState();
        var stone = Blocks.STONE.defaultBlockState();
        for (int n = 0; n <= 8; ++n) for (int cap : List.of(0, 1, 4, 8)) {
            column(out, true, true, cap, 0, n == 0 ? air : snow(n), stone, 0);
        }
        for (boolean snow : List.of(false, true)) for (boolean rain : List.of(false, true)) {
            for (var below : List.of(stone, water, water.setValue(BlockStateProperties.LEVEL, 2), wetSlab)) {
                column(out, snow, rain, 1, 0, air, below, 0);
            }
        }
        for (int neighborCount = 1; neighborCount <= 4; ++neighborCount) {
            column(out, true, false, 1, 0, air, water, neighborCount);
        }
        for (int blockLight : List.of(9, 10)) {
            column(out, true, true, 1, blockLight, air, stone, 0);
            column(out, true, false, 1, blockLight, air, water, 0);
        }
    }

    private void column(BufferedWriter out, boolean snow, boolean rain, int cap, int blockLight,
                        BlockState above, BlockState below, int neighbors) throws Exception {
        cold = snow;
        raining = rain;
        height = cap;
        light = blockLight;
        cells.clear();
        cells.put(top, above);
        cells.put(top.below(), below);
        for (int i = 0; i < neighbors; ++i) cells.put(top.below().relative(Direction.values()[2 + i]), Blocks.WATER.defaultBlockState());
        level.tickPrecipitation(top);
        out.write("column " + cold + " " + raining + " " + height + " " + light + " "
            + Block.getId(above) + " " + Block.getId(below) + " " + neighbors + " "
            + Block.getId(read(top)) + " " + Block.getId(read(top.below())));
        out.newLine();
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var trace = new SnowTrace();
        var fade = mock(BlockFadeEvent.class);
        try (var out = Files.newBufferedWriter(Path.of(args[0]));
             var events = mockStatic(CraftEventFactory.class, call -> switch (call.getMethod().getName()) {
                 case "handleBlockFormEvent" -> {
                     trace.cells.put(call.getArgument(1), call.getArgument(2));
                     yield true;
                 }
                 case "callBlockFadeEvent" -> fade;
                 default -> throw new AssertionError(call.getMethod());
             });
             var loot = mockStatic(Block.class, call -> call.getMethod().getName().equals("dropResources")
                 ? null : call.callRealMethod())) {
            trace.placement(out);
            trace.melt(out);
            trace.weather(out);
        }
    }
}
