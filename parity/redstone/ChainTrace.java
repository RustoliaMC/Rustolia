import ca.spottedleaf.moonrise.common.util.TickThread;
import io.papermc.paper.configuration.WorldConfiguration;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.*;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.util.RandomSource;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.BlockGetter;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.AttachFace;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.redstone.CollectingNeighborUpdater;
import net.minecraft.world.level.redstone.NeighborUpdater;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockRedstoneEvent;
import static org.mockito.Mockito.*;

/** Run the patched block methods and real collecting neighbor stack. The
 * fixture supplies loaded cells, the UPDATE_NEIGHBORS leg of a write,
 * and the results of a synthetic listener. It skips BlockPhysicsEvent and
 * shape callbacks because the fixtures keep the topology fixed. */
final class ChainTrace {
    final Map<BlockPos,BlockState> cells = new LinkedHashMap<>();
    final Map<BlockPos,Integer> pending = new LinkedHashMap<>();
    final Player player = mock(Player.class);
    final WorldConfiguration config = mock(WorldConfiguration.class);
    final RandomSource random = RandomSource.create(19);
    final DataOutputStream out;
    record Network(Map<BlockPos,BlockState> cells, BlockPos at, boolean disabled) {}
    static final List<Network> networks = new ArrayList<>();
    int policy;
    int events;
    CollectingNeighborUpdater neighbors;
    final ServerLevel level;
    ChainTrace(DataOutputStream out) {
        this.out = out;
        config.misc = mock(WorldConfiguration.Misc.class);
        config.misc.redstoneImplementation = WorldConfiguration.Misc.RedstoneImplementation.VANILLA;
        level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(call -> {
            return switch (call.getMethod().getName()) {
                case "getBlockState", "getBlockStateIfLoaded" -> get(call.getArgument(0));
                case "getDirectSignal", "getDirectSignalTo", "getSignal", "hasSignal",
                     "hasNeighborSignal", "getBestNeighborSignal", "getBestOwnOrNeighbourSignal",
                     "setBlockAndUpdate" -> call.callRealMethod();
                case "getRandom" -> random;
                case "signalsDisabled" -> policy == 7;
                case "paperConfig" -> config;
                case "enabledFeatures" -> FeatureFlags.DEFAULT_FLAGS;
                case "updateNeighborsAt" -> {
                    neighbors.updateNeighborsAtExceptFromFacing(call.getArgument(0), call.getArgument(1), null, null);
                    yield null;
                }
                case "setBlock" -> {
                    BlockPos p = call.getArgument(0);
                    BlockState state = call.getArgument(1);
                    int flags = call.getArgument(2);
                    var old = cells.put(p,state);
                    out.writeByte(2); position(p); out.writeInt(Block.getId(state));
                    if ((flags & Block.UPDATE_NEIGHBORS) != 0)
                        neighbors.updateNeighborsAtExceptFromFacing(p, old.getBlock(), null, null);
                    yield true;
                }
                case "scheduleTick" -> {
                    BlockPos p = call.getArgument(0);
                    int delay = call.getArgument(2);
                    if (pending.putIfAbsent(p,delay) == null) {
                        out.writeByte(3); position(p); out.writeInt(delay);
                    }
                    yield null;
                }
                case "playSound" -> {
                    if (call.getArguments().length == 4) yield call.callRealMethod();
                    out.writeByte(4); position(call.getArgument(1));
                    SoundEvent cue = call.getArgument(2);
                    out.writeInt(BuiltInRegistries.SOUND_EVENT.getId(cue));
                    out.writeBoolean(call.getArgument(0) == player);
                    out.writeFloat(call.getArgument(4)); out.writeFloat(call.getArgument(5));
                    yield null;
                }
                default -> RETURNS_DEFAULTS.answer(call);
            };
        }));
    }

    BlockState get(BlockPos p) { return cells.getOrDefault(p,Blocks.AIR.defaultBlockState()); }

    void position(BlockPos p) throws Exception {
        out.writeInt(p.getX()); out.writeInt(p.getY()); out.writeInt(p.getZ());
    }

    BlockRedstoneEvent listener(BlockPos p, int old, int next) throws Exception {
        var event = new BlockRedstoneEvent(null, old, next);
        var state = get(p);
        if (policy == 1 && (state.is(Blocks.LEVER) || state.is(Blocks.STONE_BUTTON))) event.setNewCurrent(7);
        if (policy == 2 && state.is(Blocks.REDSTONE_WIRE)) event.setNewCurrent(Math.min(6,next));
        if (policy == 3 && state.is(Blocks.REDSTONE_WIRE)) event.setNewCurrent(old);
        if (policy == 4 && state.is(Blocks.REDSTONE_LAMP)) event.setNewCurrent(8);
        if (policy == 5 && state.getBlock() instanceof CopperBulbBlock) event.setNewCurrent(old);
        if (policy == 6 && next == 0) event.setNewCurrent(15);
        events++;
        out.writeByte(1); position(p); out.writeInt(Block.getId(state));
        out.writeInt(old); out.writeInt(next); out.writeInt(event.getNewCurrent());
        return event;
    }

    void act(BlockPos at, boolean tick, int policy, int limit) throws Exception {
        neighbors = new CollectingNeighborUpdater(level,limit);
        this.policy = policy;
        out.writeByte(policy >= 7 ? 3 : tick ? 2 : 1);
        position(at); out.writeInt(policy); out.writeInt(limit);
        out.writeInt(cells.size());
        for (var cell : cells.entrySet()) {
            position(cell.getKey()); out.writeInt(Block.getId(cell.getValue()));
        }
        if (policy >= 7) {
            // External redstone block edit. Call the same neighbor stack as
            // an UPDATE_ALL write and then the direct shape callbacks.
            var old = get(at).isAir() ? Blocks.REDSTONE_BLOCK : Blocks.AIR;
            level.updateNeighborsAt(at,old);
            for (var d : NeighborUpdater.UPDATE_ORDER) {
                var p = at.relative(d);
                var before = get(p);
                if (!before.is(Blocks.REDSTONE_WIRE)) continue;
                var after = before.updateShape(level, level, p, d.getOpposite(), at, get(at), random);
                if (before != after) level.setBlock(p,after,Block.UPDATE_CLIENTS);
            }
        } else if (tick) {
            pending.remove(at);
            get(at).tick(level,at,random);
        } else {
            get(at).useWithoutItem(level,player,new BlockHitResult(Vec3.atCenterOf(at),Direction.UP,at,false));
        }
        out.writeByte(0);
    }

    void dust(BlockPos p) {
        cells.put(p.below(),Blocks.STONE.defaultBlockState());
        cells.put(p,Blocks.REDSTONE_WIRE.defaultBlockState());
    }

    void fixture(BlockPos pos, int n, int mode, int limit) throws Exception {
        pending.clear();
        cells.clear();
        var input = n % 2 == 0 ? Blocks.LEVER : Blocks.STONE_BUTTON;
        cells.put(pos.below(),Blocks.STONE.defaultBlockState());
        cells.put(pos,input.defaultBlockState().setValue(BlockStateProperties.ATTACH_FACE,AttachFace.FLOOR));
        for (int i=1;i<=n;++i) dust(pos.east(i));
        if (n>=3) {
            dust(pos.east(2).south());
            cells.put(pos.east(2).south(2),Blocks.COPPER_BULB.weathering().unaffected().defaultBlockState());
        }
        cells.put(pos.east(n+1),Blocks.REDSTONE_LAMP.defaultBlockState());
        cells.put(pos.below().west(),Blocks.COPPER_BULB.weathering().exposed().defaultBlockState());
        var shape = RedstoneWireBlock.class.getDeclaredMethod("getConnectionState",BlockGetter.class,BlockState.class,BlockPos.class);
        shape.setAccessible(true);
        for (var p : cells.keySet()) {
            if (get(p).is(Blocks.REDSTONE_WIRE)) cells.put(p,(BlockState)shape.invoke(Blocks.REDSTONE_WIRE,level,get(p),p));
        }
        act(pos,false,mode == 6 ? 0 : mode,limit);
        if (mode == 1) return;
        if (input == Blocks.STONE_BUTTON) {
            act(pos,false,mode,limit);
            if (pending.containsKey(pos)) act(pos,true,mode,limit);
        } else {
            act(pos,false,mode,limit);
        }
        for (var p : List.copyOf(pending.keySet())) act(p,true,mode,limit);
    }

    static void run(Path file) throws Exception {
        try (var out = new DataOutputStream(Files.newOutputStream(file))) {
            var trace = new ChainTrace(out);
            var region = mock(RegionizedWorldData.class);
            region.shouldSignal = true;
            try (var scheduler = mockStatic(TickRegionScheduler.class);
                 var threads = mockStatic(TickThread.class, call ->
                     call.getMethod().getName().equals("isTickThreadFor") ? true : RETURNS_DEFAULTS.answer(call));
                 var physics = mockStatic(NeighborUpdater.class,call -> {
                     if (!call.getMethod().getName().equals("executeUpdate")) return call.callRealMethod();
                     BlockState state = call.getArgument(1);
                     state.handleNeighborChanged(call.getArgument(0), call.getArgument(2), call.getArgument(3),
                         call.getArgument(4), call.getArgument(5));
                     return null;
                 });
                 var events = mockStatic(CraftEventFactory.class, call -> switch (call.getMethod().getName()) {
                     case "callBinaryRedstoneChange" -> call.callRealMethod();
                     case "callRedstoneChange" -> trace.listener(call.getArgument(1),call.getArgument(2),call.getArgument(3));
                     default -> RETURNS_DEFAULTS.answer(call);
                 })) {
                scheduler.when(TickRegionScheduler::getCurrentRegionizedWorldData).thenReturn(region);
                for (int n=0;n<=4;++n) {
                    for (int mode=0;mode<=6;++mode)
                        trace.fixture(new BlockPos(45,64,42),n,mode,1000000);
                }
                trace.fixture(new BlockPos(-17, 77, -31), 4, 0, -1);
                trace.fixture(new BlockPos(4194314,-20,524290), 3, 0, -1);
                for (int limit : new int[]{0,1,6,15})
                    trace.fixture(new BlockPos(0,64,0), 4, 0, limit);
                for (var network : networks) {
                    trace.pending.clear();
                    trace.cells.clear();
                    trace.cells.putAll(network.cells());
                    trace.act(network.at(),false,network.disabled() ? 7 : 8,1000000);
                }
                if (!region.shouldSignal || trace.events < 100) throw new AssertionError("insufficient neighbor events");
                out.writeByte(0);
            }
        }
    }
}
