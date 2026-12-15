import ca.spottedleaf.moonrise.common.util.TickThread;
import io.papermc.paper.configuration.WorldConfiguration;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.AttachFace;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.block.state.properties.RedstoneSide;
import net.minecraft.world.level.redstone.CollectingNeighborUpdater;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.block.CraftBlock;
import static org.mockito.Mockito.*;

/** Run Canvas block methods, neighbor queue, CraftEventFactory and the plugin
 * manager. The grid replaces world storage and records the pending lamp tick. */
public final class SignalReference {
    private final BlockPos lever = new BlockPos(40, 64, 42);
    private final BlockPos wire = lever.east(), lamp = wire.east();
    private final Map<BlockPos,BlockState> grid = new HashMap<>();
    private final ServerLevel level;
    private CollectingNeighborUpdater queue;
    private boolean pending;

    private SignalReference(CraftServer server) {
        var config = mock(WorldConfiguration.class);
        config.misc = mock(WorldConfiguration.Misc.class);
        config.misc.redstoneImplementation = WorldConfiguration.Misc.RedstoneImplementation.VANILLA;
        var world = server.getWorld("fixture");
        level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "paperConfig" -> config;
            case "getCraftServer" -> server;
            case "getWorld" -> world;
            case "getMinecraftWorld" -> call.getMock();
            case "enabledFeatures" -> FeatureFlags.DEFAULT_FLAGS;
            case "getBlockState", "getBlockStateIfLoaded" ->
                grid.getOrDefault(call.getArgument(0), Blocks.AIR.defaultBlockState());
            case "getDirectSignal", "getDirectSignalTo", "getSignal", "hasSignal", "hasNeighborSignal",
                 "getBestNeighborSignal", "getBestOwnOrNeighbourSignal" -> call.callRealMethod();
            case "setBlockAndUpdate", "setBlock" -> {
                BlockPos pos = call.getArgument(0);
                BlockState next = call.getArgument(1);
                BlockState old = grid.put(pos, next);
                if (old != next && (call.getArguments().length == 2 || ((int) call.getArgument(2) & Block.UPDATE_NEIGHBORS) != 0)) {
                    queue.updateNeighborsAtExceptFromFacing(pos, old.getBlock(), null, null);
                }
                yield old != next;
            }
            case "updateNeighborsAt" -> {
                queue.updateNeighborsAtExceptFromFacing(call.getArgument(0), call.getArgument(1), null, null);
                yield null;
            }
            case "scheduleTick" -> {
                if (!lamp.equals(call.getArgument(0)) || call.getArgument(1) != Blocks.REDSTONE_LAMP
                        || (int) call.getArgument(2) != 4) throw new AssertionError("Expected a four-tick lamp delay");
                pending = true;
                yield null;
            }
            default -> RETURNS_DEFAULTS.answer(call);
        }));
        when(world.getBlockAt(anyInt(), anyInt(), anyInt())).thenAnswer(call ->
            CraftBlock.at(level, new BlockPos((int) call.getArgument(0), call.getArgument(1), call.getArgument(2))));
        queue = new CollectingNeighborUpdater(level, 1000000);
        for (BlockPos pos : new BlockPos[]{lever, wire, lamp}) grid.put(pos.below(), Blocks.GRASS_BLOCK.defaultBlockState());
        grid.put(lever, Blocks.LEVER.defaultBlockState()
            .setValue(BlockStateProperties.ATTACH_FACE, AttachFace.FLOOR)
            .setValue(BlockStateProperties.HORIZONTAL_FACING, Direction.SOUTH));
        grid.put(wire, Blocks.REDSTONE_WIRE.defaultBlockState()
            .setValue(BlockStateProperties.WEST_REDSTONE, RedstoneSide.SIDE)
            .setValue(BlockStateProperties.EAST_REDSTONE, RedstoneSide.SIDE));
        grid.put(lamp, Blocks.REDSTONE_LAMP.defaultBlockState());
    }

    private void run() {
        var player = mock(Player.class);
        var hit = new BlockHitResult(Vec3.atCenterOf(lever), Direction.UP, lever, false);
        for (int click = 0; click < 3; click++) {
            grid.get(lever).useWithoutItem(level, player, hit);
            SignalClient.trace(grid.get(lever), grid.get(wire), grid.get(lamp));
        }
        if (!pending) throw new AssertionError("No lamp tick scheduled");
        grid.get(lamp).tick(level, lamp, RandomSource.create(37));
        SignalClient.trace(grid.get(lever), grid.get(wire), grid.get(lamp));
        Bootstrap.realStdoutPrintln("CANVAS VERIFIED REDSTONE");
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        CraftRegistry.setMinecraftRegistry(RegistryDump.load().compositeAccess());
        PluginProbe.reference(Path.of(args[0]), Path.of(args[1]), (server, unused, listener) -> {
            var region = mock(RegionizedWorldData.class);
            region.shouldSignal = true;
            try (var scheduler = mockStatic(TickRegionScheduler.class);
                 var tick = mockStatic(TickThread.class, call ->
                     call.getMethod().getName().equals("isTickThreadFor") ? true : RETURNS_DEFAULTS.answer(call))) {
                scheduler.when(TickRegionScheduler::getCurrentRegionizedWorldData).thenReturn(region);
                new SignalReference(server).run();
            }
        });
    }
}
