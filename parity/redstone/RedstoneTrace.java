import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;
import java.util.LinkedHashMap;
import java.lang.reflect.Method;
import java.util.Random;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.context.BlockPlaceContext;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.StandingAndWallBlockItem;
import net.minecraft.world.InteractionHand;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.plugin.PluginManager;
import net.minecraft.world.level.BlockGetter;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.redstone.DefaultRedstoneWireEvaluator;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockRedstoneEvent;
import static org.mockito.Mockito.*;

/** Use real block methods and Folia's region-local feedback switch.
 * The map supplies block reads. Writes and tick requests are observed,
 * without recursively running a second neighbor update in this fixture. */
public class RedstoneTrace {
    private static final BlockPos ORIGIN = BlockPos.ZERO;
    private final Map<BlockPos,BlockState> grid = new LinkedHashMap<>();
    private final Map<BlockPos,Integer> delays = new HashMap<>();
    private boolean disabled;
    private int scheduled;
    private final PluginManager plugins = mock(PluginManager.class,withSettings().stubOnly());
    private final CraftServer server = mock(CraftServer.class,withSettings().stubOnly().defaultAnswer(call ->
        call.getMethod().getName().equals("getPluginManager") ? plugins : RETURNS_DEFAULTS.answer(call)));
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(call -> {
        return switch (call.getMethod().getName()) {
            case "getBlockState" -> grid.getOrDefault(call.getArgument(0), Blocks.AIR.defaultBlockState());
            case "signalsDisabled" -> disabled;
            case "getCraftServer" -> server;
            case "isUnobstructed" -> true;
            case "getDirectSignal", "getDirectSignalTo", "getSignal", "hasSignal", "hasNeighborSignal",
                 "getBestNeighborSignal", "getBestOwnOrNeighbourSignal" -> call.callRealMethod();
            case "enabledFeatures" -> FeatureFlags.DEFAULT_FLAGS;
            case "setBlock", "setBlockAndUpdate" -> {
                grid.put(call.getArgument(0), call.getArgument(1));
                yield true;
            }
            case "scheduleTick" -> {
                scheduled = call.getArgument(2);
                delays.put(call.getArgument(0), scheduled);
                yield null;
            }
            default -> RETURNS_DEFAULTS.answer(call);
        };
    }));

    private void write(DataOutputStream out) throws Exception {
        var wire = (RedstoneWireBlock)Blocks.REDSTONE_WIRE;
        var evaluator = new DefaultRedstoneWireEvaluator(wire);
        var connections = RedstoneWireBlock.class.getDeclaredMethod("getConnectionState",
            BlockGetter.class, BlockState.class, BlockPos.class);
        connections.setAccessible(true);
        var random = new Random(0x6c5b1ee7L);
        var blocks = new Block[]{Blocks.AIR, Blocks.AIR, Blocks.AIR, Blocks.STONE, Blocks.GLASS,
            Blocks.STONE_SLAB, Blocks.HOPPER, Blocks.REDSTONE_BLOCK, Blocks.LEVER, Blocks.STONE_BUTTON,
            Blocks.OAK_BUTTON, Blocks.REDSTONE_WIRE, Blocks.REDSTONE_WIRE, Blocks.REDSTONE_LAMP, Blocks.COPPER_BULB.weathering().exposed()};
        var wireStates = wire.getStateDefinition().getPossibleStates();
        for (int trial = 0; trial < 384; ++trial) {
            grid.clear();
            disabled = trial % 7 == 0;
            for (var pos : BlockPos.betweenClosed(-2,-2,-2,2,2,2)) {
                if (pos.distManhattan(ORIGIN) > 2) continue;
                var block = blocks[random.nextInt(blocks.length)];
                var states = block.getStateDefinition().getPossibleStates();
                grid.put(pos.immutable(), states.get(random.nextInt(states.size())));
            }
            var state = wireStates.get(random.nextInt(wireStates.size()));
            if (trial % 8 == 0) state = wire.defaultBlockState().setValue(RedstoneWireBlock.POWER, trial % 15);
            grid.put(ORIGIN,state);
            out.writeByte(1);
            out.writeBoolean(disabled);
            out.writeInt(grid.size());
            for (var cell : grid.entrySet()) {
                var p = cell.getKey();
                out.writeByte(p.getX()); out.writeByte(p.getY()); out.writeByte(p.getZ());
                out.writeInt(Block.getId(cell.getValue()));
            }
            out.writeInt(Block.getId((BlockState)connections.invoke(wire,level,state,ORIGIN)));
            out.writeBoolean(state.canSurvive(level,ORIGIN));
            out.writeByte(evaluator.calculateTargetStrength(level,ORIGIN));
            out.writeByte(level.getBestNeighborSignal(ORIGIN));
            out.writeByte(level.getDirectSignalTo(ORIGIN));
            for (Direction direction : Direction.values()) out.writeByte(level.getSignal(ORIGIN,direction));
        }
        disabled = false;
        for (var block : BuiltInRegistries.BLOCK) {
            if (block instanceof LeverBlock || block instanceof ButtonBlock) {
                for (var state : block.getStateDefinition().getPossibleStates()) {
                    grid.clear();
                    grid.put(ORIGIN,state);
                    scheduled = 0;
                    if (block instanceof LeverBlock lever) lever.pull(state,level,ORIGIN,null);
                    else if (!state.getValue(BlockStateProperties.POWERED))
                        ((ButtonBlock)block).press(state,level,ORIGIN,null);
                    out.writeByte(2);
                    out.writeInt(Block.getId(state));
                    out.writeInt(Block.getId(grid.get(ORIGIN)));
                    out.writeInt(scheduled);
                    for (Direction direction : Direction.values())
                        out.writeByte(level.getDirectSignal(ORIGIN,direction));
                    if (block instanceof ButtonBlock) grid.get(ORIGIN).tick(level,ORIGIN,RandomSource.create(1));
                    out.writeInt(Block.getId(grid.get(ORIGIN)));
                }
            } else if (block instanceof RedstoneLampBlock || block instanceof CopperBulbBlock) {
                for (var state : block.getStateDefinition().getPossibleStates()) {
                    for (int bits = 0; bits < 8; ++bits) {
                        disabled = (bits & 4) != 0;
                        scheduled = 0;
                        grid.clear();
                        grid.put(ORIGIN, state);
                        if ((bits & 1) != 0) grid.put(ORIGIN.east(),Blocks.REDSTONE_BLOCK.defaultBlockState());
                        state.handleNeighborChanged(level,ORIGIN,Blocks.REDSTONE_BLOCK,null,false);
                        out.writeByte(3);
                        out.writeInt(Block.getId(state));
                        out.writeByte(bits);
                        out.writeInt(Block.getId(grid.get(ORIGIN)));
                        out.writeInt(scheduled);
                        if ((bits & 2) != 0) grid.put(ORIGIN.east(),Blocks.REDSTONE_BLOCK.defaultBlockState());
                        else grid.remove(ORIGIN.east());
                        if (scheduled != 0) grid.get(ORIGIN).tick(level,ORIGIN,RandomSource.create(1));
                        out.writeInt(Block.getId(grid.get(ORIGIN)));
                    }
                }
                disabled = false;
            }
        }
        networks(out, wire, connections, evaluator);
        placements(out);
        out.writeByte(0);
    }

    private void placements(DataOutputStream out) throws Exception {
        var player = mock(Player.class, withSettings().stubOnly());
        var context = mock(BlockPlaceContext.class, withSettings().stubOnly());
        var torch = StandingAndWallBlockItem.class.getDeclaredMethod("getPlacementState", BlockPlaceContext.class);
        torch.setAccessible(true);
        when(context.getHand()).thenReturn(InteractionHand.MAIN_HAND);
        when(context.getLevel()).thenReturn(level);
        when(context.getPlayer()).thenReturn(player);
        when(context.getClickedPos()).thenReturn(ORIGIN);
        // Mockito leaves replaceClicked false, as for placement into adjacent air.
        when(context.getNearestLookingDirections()).thenCallRealMethod();
        disabled = false;
        for (float[] look : new float[][]{
            {0,0}, {90,0}, {-90,0}, {180,0}, {45,45}, {-45,-45},
            {135,90}, {-135,-90}, {26,15}, {67,-32}, {-153,68}, {-497,-16}
        }) {
            when(player.getViewYRot(1.0F)).thenReturn(look[0]);
            when(player.getViewXRot(1.0F)).thenReturn(look[1]);
            when(context.getHorizontalDirection()).thenReturn(Direction.fromYRot(look[0]));
            for (Direction clicked : Direction.values()) {
                when(context.getClickedFace()).thenReturn(clicked);
                for (int mask = 0; mask < 64; mask++) {
                    grid.clear();
                    for (Direction side : Direction.values()) {
                        if ((mask & (1 << side.ordinal())) != 0)
                            grid.put(ORIGIN.relative(side), Blocks.STONE.defaultBlockState());
                    }
                    for (Block control : new Block[]{Blocks.LEVER, Blocks.STONE_BUTTON}) {
                        BlockState state = control.getStateForPlacement(context);
                        out.writeByte(5);
                        out.writeInt(Block.getId(control.defaultBlockState()));
                        out.writeFloat(look[0]);
                        out.writeFloat(look[1]);
                        out.writeByte(clicked.ordinal());
                        out.writeByte(mask);
                        out.writeInt(state == null ? -1 : Block.getId(state));
                    }
                    // Unlike a wall, the floor needs only a sturdy center.
                    if ((mask & 1) != 0) grid.put(ORIGIN.below(), Blocks.OAK_FENCE.defaultBlockState());
                    var result = (BlockState)torch.invoke(Items.REDSTONE_TORCH, context);
                    out.writeByte(6);
                    out.writeFloat(look[0]);
                    out.writeFloat(look[1]);
                    out.writeByte(clicked.ordinal());
                    out.writeByte(mask);
                    out.writeInt(result == null ? -1 : Block.getId(result));
                }
            }
        }
    }

    private void putWire(int x, int y, int z) {
        var p = new BlockPos(x,y,z);
        grid.put(p.below(), Blocks.STONE.defaultBlockState());
        grid.put(p, Blocks.REDSTONE_WIRE.defaultBlockState());
    }

    // Use the Java evaluator for each wire. Repeated full sweeps serve as an
    // independent reference for the Rust work queue, without assuming an
    // order for intermediate powers or playing synthetic receiver pulses.
    private void settle(RedstoneWireBlock wire, Method connections, DefaultRedstoneWireEvaluator evaluator)
        throws Exception {
        for (var p : grid.keySet()) {
            var state = grid.get(p);
            if (state.is(wire)) grid.put(p, (BlockState)connections.invoke(wire, level, state, p));
        }
        for (int pass = 0; ; ++pass) {
            if (pass > 32) throw new AssertionError("wire loop did not settle");
            boolean changed = false;
            for (var p : grid.keySet()) {
                var state = grid.get(p);
                if (!state.is(wire)) continue;
                evaluator.updatePowerStrength(level, p, state, null, false);
                changed |= grid.get(p) != state;
            }
            if (!changed) break;
        }
        delays.clear();
        for (var p : grid.keySet()) {
            var state = grid.get(p);
            if (state.getBlock() instanceof RedstoneLampBlock || state.getBlock() instanceof CopperBulbBlock)
                state.handleNeighborChanged(level, p, wire, null, false);
        }
    }

    private void networks(DataOutputStream out, RedstoneWireBlock wire, Method connections,
                          DefaultRedstoneWireEvaluator evaluator) throws Exception {
        for (int layout = 0; layout < 16; ++layout) {
            grid.clear();
            disabled = (layout & 8) != 0;
            int length = (layout & 4) != 0 ? 18 : 8;
            for (int x = 1; x <= length; ++x) {
                int y = (layout & 1) != 0 && x >= 3 && x <= 5 ? 1 : 0;
                putWire(x,y,0);
            }
            if ((layout & 2) != 0) {
                for (int x = 2; x <= 7; ++x) putWire(x,0,2);
                putWire(7,0,1);
                putWire(2,0,1);
            }
            putWire(1,0,-1);
            grid.put(new BlockPos(1,0,-2), Blocks.COPPER_BULB.weathering().exposed().defaultBlockState());
            grid.put(new BlockPos(length + 1,0,0), Blocks.REDSTONE_LAMP.defaultBlockState());
            grid.put(ORIGIN, Blocks.AIR.defaultBlockState());
            var other = new BlockPos(length,0,1);
            grid.put(other, Blocks.AIR.defaultBlockState());
            settle(wire, connections, evaluator);
            for (var p : new BlockPos[]{ORIGIN, other, ORIGIN, other, ORIGIN, ORIGIN}) {
                grid.put(p, grid.get(p).isAir() ? Blocks.REDSTONE_BLOCK.defaultBlockState() : Blocks.AIR.defaultBlockState());
                var input = new LinkedHashMap<>(grid);
                ChainTrace.networks.add(new ChainTrace.Network(input,p,disabled));
                settle(wire, connections, evaluator);
                out.writeByte(4);
                out.writeBoolean(disabled);
                out.writeByte(p.getX()); out.writeByte(p.getY()); out.writeByte(p.getZ());
                out.writeInt(input.size());
                for (var cell : input.entrySet()) {
                    var at = cell.getKey();
                    out.writeByte(at.getX()); out.writeByte(at.getY()); out.writeByte(at.getZ());
                    out.writeInt(Block.getId(cell.getValue()));
                    out.writeInt(Block.getId(grid.get(at)));
                    out.writeByte(delays.getOrDefault(at,0));
                }
                for (var at : delays.keySet()) grid.get(at).tick(level,at,RandomSource.create(1));
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        var region = mock(RegionizedWorldData.class);
        region.shouldSignal = true;
        try (var scheduler = mockStatic(TickRegionScheduler.class);
             var events = mockStatic(CraftEventFactory.class, call ->
                 switch (call.getMethod().getName()) {
                     case "callBinaryRedstoneChange" -> true;
                     case "callRedstoneChange" -> new BlockRedstoneEvent(null, call.getArgument(2), call.getArgument(3));
                     default -> RETURNS_DEFAULTS.answer(call);
                 });
             var out = new DataOutputStream(Files.newOutputStream(Path.of(args[0])))) {
            scheduler.when(TickRegionScheduler::getCurrentRegionizedWorldData).thenReturn(region);
            new RedstoneTrace().write(out);
            if (!region.shouldSignal) throw new AssertionError("redstone feedback left disabled");
        }
        ChainTrace.run(Path.of(args[0]+".chains"));
    }
}
