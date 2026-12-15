import ca.spottedleaf.moonrise.common.util.TickThread;
import io.papermc.paper.configuration.GlobalConfiguration;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import java.io.BufferedWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.RegistryAccess;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerChunkCache;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.ObserverBlock;
import net.minecraft.world.level.block.SaplingBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.blockscan.BlockMatcher;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.redstone.CollectingNeighborUpdater;
import net.minecraft.world.ticks.LevelChunkTicks;
import net.minecraft.world.ticks.LevelTicks;
import net.minecraft.world.ticks.ScheduledTick;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.craftbukkit.block.CapturedBlockState;
import org.bukkit.craftbukkit.block.CraftBlockState;
import org.bukkit.event.world.StructureGrowEvent;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

/** Blocked growth through SaplingBlock.advanceTree, Level's snapshot capture and
 * Paper's same-height notification. Only the sparse world and event listener are supplied. */
@SuppressWarnings({"deprecation", "removal"})
public final class TreeObserver {
    private static final BlockPos ROOT = new BlockPos(47, 64, 47);
    private final Map<BlockPos, BlockState> cells = new HashMap<>();
    private final ArrayList<String> requests = new ArrayList<>();
    private final RegionizedWorldData region = mock(RegionizedWorldData.class);
    private final LevelChunk loaded = mock(LevelChunk.class);
    private final ServerChunkCache chunks = mock(ServerChunkCache.class);
    private final CraftWorld world = mock(CraftWorld.class);
    private final BlockMatcher flowers = mock(BlockMatcher.class, RETURNS_SELF);
    private final RandomSource random = RandomSource.create(0);
    private final RegistryAccess.Frozen access;
    private final ServerLevel level;
    private final CollectingNeighborUpdater neighbors;
    private LevelTicks<Block> ticks;
    private String scenario;
    private int captured, flags, notifications, delay;

    private TreeObserver() throws Exception {
        access = RegistryDump.load().compositeAccess();
        level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(this::answer));
        neighbors = new CollectingNeighborUpdater(level, 512);
        // Mockito skips the region constructor, including its per-region capture map.
        var field = RegionizedWorldData.class.getField("capturedBlockStates");
        field.setAccessible(true);
        field.set(region, new LinkedHashMap<>());
        when(world.getHandle()).thenReturn(level);
        when(chunks.getGenerator()).thenReturn(mock(ChunkGenerator.class));
        when(region.getBlockLevelTicks()).thenAnswer(call -> ticks);
    }

    private BlockState get(BlockPos pos) {
        if (region.captureTreeGeneration) {
            var snapshot = region.capturedBlockStates.get(pos);
            if (snapshot != null) return snapshot.getHandle();
        }
        return cells.getOrDefault(pos, Blocks.AIR.defaultBlockState());
    }

    private Object answer(org.mockito.invocation.InvocationOnMock call) throws Throwable {
        return switch (call.getMethod().getName()) {
            case "registryAccess" -> access;
            case "getMinecraftWorld" -> level;
            case "getWorld" -> world;
            case "getChunkSource" -> chunks;
            case "getCurrentWorldData" -> region;
            case "getMinY" -> -64;
            case "getMaxY" -> 319;
            case "getBlockState", "getBlockStateIfLoaded" -> get(call.getArgument(0));
            case "getFluidState" -> get(call.getArgument(0)).getFluidState();
            case "getChunkIfLoaded" -> loaded;
            case "findBlocksIn" -> flowers;
            case "getRandom" -> random;
            case "enabledFeatures" -> FeatureFlags.DEFAULT_FLAGS;
            case "isStateAtPosition", "isFluidAtPosition", "checkCapturedTreeStateForObserverNotify" ->
                call.callRealMethod();
            case "setBlock" -> {
                if (region.captureTreeGeneration) yield call.callRealMethod();
                if (get(call.getArgument(0)) != call.getArgument(1)) throw new AssertionError(scenario);
                yield false; // A restored sapling is already in the chunk.
            }
            case "notifyAndUpdatePhysics" -> {
                ++notifications;
                yield call.callRealMethod();
            }
            case "neighborShapeChanged" -> {
                neighbors.shapeUpdate(call.getArgument(0), call.getArgument(3), call.getArgument(1),
                    call.getArgument(2), call.getArgument(4), call.getArgument(5));
                yield null;
            }
            case "getBlockTicks" -> ticks;
            case "scheduleTick" -> {
                BlockPos pos = call.getArgument(0);
                Block block = call.getArgument(1);
                int next = call.getArgument(2);
                if (block != Blocks.OBSERVER || !get(pos).is(block) || (!requests.isEmpty() && delay != next))
                    throw new AssertionError(scenario);
                delay = next;
                requests.add(pos.getX() + "," + pos.getY() + "," + pos.getZ());
                ticks.schedule(new ScheduledTick<>(block, pos, next, requests.size()));
                yield null;
            }
            default -> RETURNS_DEFAULTS.answer(call);
        };
    }

    private void listen(StructureGrowEvent event) {
        captured = event.getBlocks().size();
        for (var block : event.getBlocks()) {
            var state = (CraftBlockState)block;
            if (state.getHandle() != get(state.getPosition()) || state.getFlags() != Block.UPDATE_NONE)
                throw new AssertionError("Unexpected restore in " + scenario);
            if (scenario.equals("known_shape")) state.setFlags(state.getFlags() | Block.UPDATE_KNOWN_SHAPE);
            flags = state.getFlags();
        }
        if (scenario.equals("cancelled")) event.setCancelled(true);
        // A plugin substituting an unchanged sapling above the triggering Y.
        if (scenario.equals("above"))
            event.getBlocks().set(0, CapturedBlockState.getTreeBlockState(level, ROOT, flags));
    }

    private void run(BufferedWriter out, String id) throws Exception {
        scenario = id;
        captured = flags = notifications = 0;
        delay = -1;
        requests.clear();
        cells.clear();
        random.setSeed(0);
        ticks = new LevelTicks<>(key -> true, level, true);
        for (int x = 2; x <= 3; ++x) for (int z = 2; z <= 3; ++z)
            ticks.addContainer(new ChunkPos(x, z), new LevelChunkTicks<>());

        boolean square = id.equals("square"), powered = id.equals("powered");
        boolean toward = !id.equals("away"), sameY = !id.equals("above");
        var trigger = sameY ? ROOT : ROOT.west().below();
        var sapling = (SaplingBlock)(square ? Blocks.DARK_OAK_SAPLING : Blocks.BIRCH_SAPLING);
        var mature = sapling.defaultBlockState().setValue(SaplingBlock.STAGE, 1);
        cells.put(trigger, mature);
        cells.put(trigger.below(), Blocks.GRASS_BLOCK.defaultBlockState());
        cells.put(trigger.above(2), Blocks.STONE.defaultBlockState());
        for (int i = 0; i < (square ? 4 : 1); ++i) {
            var pos = ROOT.offset(i % 2, 0, i / 2);
            cells.put(pos.below(), Blocks.GRASS_BLOCK.defaultBlockState());
            cells.put(pos, mature.setValue(SaplingBlock.STAGE, 1 - i % 2));
            var side = square && i % 2 == 0 ? Direction.WEST : Direction.EAST;
            var watch = pos.relative(side);
            cells.put(watch, Blocks.OBSERVER.defaultBlockState()
                .setValue(ObserverBlock.FACING, toward ? side.getOpposite() : side)
                .setValue(ObserverBlock.POWERED, powered));
            if (id.equals("pending")) ticks.schedule(new ScheduledTick<>(Blocks.OBSERVER, watch, 7, 0));
        }
        sapling.advanceTree(level, trigger, mature, random);
        if (captured != (square ? 4 : 1)) throw new AssertionError("Missing capture in " + id);
        if (ticks.count() != requests.size() + (id.equals("pending") ? 1 : 0))
            throw new AssertionError("Unexpected queued observer count in " + id);
        out.write("case " + id + " " + captured + " " + powered + " " + toward + " " + sameY
            + " " + flags + " " + notifications + " " + requests.size() + " " + delay
            + " " + (requests.isEmpty() ? "-" : String.join(";", requests)));
        out.newLine();
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var trace = new TreeObserver();
        var config = new GlobalConfiguration();
        config.unsupportedSettings = config.new UnsupportedSettings();
        var plugins = mock(PluginManager.class);
        doAnswer(call -> {
            trace.listen(call.getArgument(0));
            return null;
        }).when(plugins).callEvent(any(StructureGrowEvent.class));
        try (var out = Files.newBufferedWriter(Path.of(args[0]));
             var globals = mockStatic(GlobalConfiguration.class);
             var bukkit = mockStatic(Bukkit.class);
             var threads = mockStatic(TickThread.class, call ->
                 call.getMethod().getName().equals("isTickThreadFor") ? true : RETURNS_DEFAULTS.answer(call))) {
            bukkit.when(Bukkit::getPluginManager).thenReturn(plugins);
            globals.when(GlobalConfiguration::get).thenReturn(config);
            for (var id : new String[]{"single", "square", "above", "known_shape",
                    "cancelled", "powered", "away", "pending"}) trace.run(out, id);
        }
    }
}
