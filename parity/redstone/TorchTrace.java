import io.papermc.paper.threadedregions.RegionizedWorldData;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LevelEvent;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.AttachFace;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.ticks.LevelTicks;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockRedstoneEvent;
import static org.mockito.Mockito.*;

/** Real Canvas torch methods and region toggle deque. The mock level supplies
 * a small grid, a controllable region clock and pending tick membership. */
public final class TorchTrace {
    private static final BlockPos A = new BlockPos(3, 64, 5), B = new BlockPos(10, 64, 9);
    private static final int AIR = 6, CONDUCTOR = 7;
    private final RegionizedWorldData region = mock(RegionizedWorldData.class);
    private final RandomSource random = RandomSource.create(91);
    private final DataOutputStream out;
    private long now = 1L << 34;
    private BlockPos at;
    private BlockState state;
    private Direction support, checked;
    private int source, delay, event, change;
    private boolean disabled, pending, powered, veto;

    private TorchTrace(DataOutputStream out) {
        this.out = out;
        when(region.getRedstoneGameTime()).thenAnswer(call -> now);
    }

    private BlockState read(BlockPos p) {
        if (p.equals(at)) return state;
        if (source == CONDUCTOR) {
            var base = at.relative(support);
            if (p.equals(base)) return Blocks.STONE.defaultBlockState();
            if (p.equals(base.below())) return Blocks.LEVER.defaultBlockState()
                .setValue(BlockStateProperties.ATTACH_FACE, AttachFace.CEILING)
                .setValue(BlockStateProperties.POWERED, true);
        } else if (source < AIR && p.equals(at.relative(Direction.values()[source]))) {
            return Blocks.REDSTONE_BLOCK.defaultBlockState();
        }
        return Blocks.AIR.defaultBlockState();
    }

    private final LevelTicks<?> ticks = mock(LevelTicks.class, withSettings().stubOnly().defaultAnswer(call -> {
        if (!call.getMethod().getName().equals("willTickThisTick")) return RETURNS_DEFAULTS.answer(call);
        if (!at.equals(call.getArgument(0)) || state.getBlock() != call.getArgument(1))
            throw new AssertionError("Wrong pending tick lookup");
        return pending;
    }));
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(call ->
        switch (call.getMethod().getName()) {
            case "getCurrentWorldData" -> region;
            case "getBlockTicks" -> ticks;
            case "getBlockState" -> read(call.getArgument(0));
            case "signalsDisabled" -> disabled;
            case "getDirectSignal", "getDirectSignalTo", "getSignal", "setBlockAndUpdate" -> call.callRealMethod();
            case "hasSignal" -> {
                checked = call.getArgument(1);
                if (!at.relative(checked).equals(call.getArgument(0))) throw new AssertionError("Wrong input position");
                powered = (boolean) call.callRealMethod();
                yield powered;
            }
            case "setBlock" -> {
                if (!at.equals(call.getArgument(0)) || (int) call.getArgument(2) != Block.UPDATE_ALL)
                    throw new AssertionError("Wrong state update");
                state = call.getArgument(1);
                yield true;
            }
            case "levelEvent" -> {
                if (!at.equals(call.getArgument(1)) || (int) call.getArgument(2) != 0 || event != 0
                        || state.getValue(BlockStateProperties.LIT) || delay != 0
                        || (int) call.getArgument(0) != LevelEvent.REDSTONE_TORCH_BURNOUT)
                    throw new AssertionError("Wrong burnout event");
                event = call.getArgument(0);
                yield null;
            }
            case "scheduleTick" -> {
                if (!at.equals(call.getArgument(0)) || state.getBlock() != call.getArgument(1) || delay != 0)
                    throw new AssertionError("Wrong scheduled tick");
                delay = call.getArgument(2);
                yield null;
            }
            default -> RETURNS_DEFAULTS.answer(call);
        }));

    private BlockRedstoneEvent listen(BlockPos pos, int old, int proposed) {
        if (!at.equals(pos) || change != 0 || old != (state.getValue(BlockStateProperties.LIT) ? 15 : 0)
                || proposed != 15 - old) throw new AssertionError("Wrong redstone proposal");
        change = proposed == 0 ? 1 : 2;
        var event = new BlockRedstoneEvent(null, old, proposed);
        if (veto) event.setNewCurrent(7);
        return event;
    }

    private void reset(BlockPos p, BlockState initial, int input, boolean suppressed) {
        at = p;
        state = initial;
        source = input;
        disabled = suppressed;
        checked = null;
        delay = event = change = 0;
        veto = pending = false;
    }

    private void input() throws Exception {
        out.writeByte(source);
        out.writeBoolean(disabled);
        out.writeByte(checked.ordinal());
        out.writeBoolean(powered);
    }

    private BlockState tick(BlockPos p, BlockState initial, long time, int input, boolean suppressed, boolean cancel)
            throws Exception {
        reset(p, initial, input, suppressed);
        now = time;
        veto = cancel;
        state.tick(level, p, random);
        out.writeByte(3);
        out.writeInt(Block.getId(initial));
        out.writeByte(p.getX());
        out.writeByte(p.getZ());
        out.writeLong(time);
        input();
        out.writeBoolean(veto);
        out.writeByte(change);
        out.writeInt(Block.getId(state));
        out.writeByte(delay);
        out.writeInt(event);
        out.writeByte(region.redstoneUpdateInfos == null ? 0 : region.redstoneUpdateInfos.size());
        return state;
    }

    private void neighbor(BlockState initial, int side, boolean suppressed, boolean due) throws Exception {
        reset(A, initial, side, suppressed);
        pending = due;
        state.handleNeighborChanged(level, at, Blocks.STONE, null, false);
        if (initial != state || change != 0 || event != 0) throw new AssertionError("Immediate toggle");
        out.writeByte(2);
        out.writeInt(Block.getId(initial));
        input();
        out.writeBoolean(pending);
        out.writeByte(delay);
    }

    private void burnout(BlockState lit, int last, boolean held) throws Exception {
        long start = now + 256;
        BlockState next = lit;
        for (int i = 0; i < 8; ++i) {
            long time = start + (i == 7 ? last : i * (last == 28 ? 4 : 8));
            next = tick(A, next, time, CONDUCTOR, false, false);
            if (i < 7) next = tick(A, next, time + 2, AIR, false, false);
            if (i == 4) {
                var other = tick(B, lit, time + 2, CONDUCTOR, false, false);
                tick(B, other, time + 4, AIR, false, false);
            }
        }
        if (delay != (last <= 60 ? 160 : 0) || (event != 0) != (delay != 0))
            throw new AssertionError("Burnout window or restart");
        int restart = delay;
        if (restart != 0) {
            // A cooldown is not the same as willTickThisTick. Test the
            // request even if the level queue would deduplicate it.
            neighbor(next, AIR, false, false);
            neighbor(next, AIR, false, true);
        }
        if (last == 28) {
            // Forced probes isolate the inclusive window from the 160-tick queue.
            next = tick(A, next, start + 30, AIR, false, false);
            next = tick(A, next, start + 60, AIR, false, false);
            tick(A, next, start + 61, AIR, false, false);
        } else if (held) {
            next = tick(A, next, now + restart, CONDUCTOR, false, false);
            neighbor(next, AIR, false, false);
            if (delay != 2) throw new AssertionError("No recovery after input fell");
            tick(A, next, now + delay, AIR, false, false);
        } else {
            tick(A, next, now + (restart == 0 ? 2 : restart), AIR, false, false);
        }
    }

    private void write() throws Exception {
        for (Block block : new Block[]{Blocks.REDSTONE_TORCH, Blocks.REDSTONE_WALL_TORCH}) {
            for (BlockState initial : block.getStateDefinition().getPossibleStates()) {
                support = block == Blocks.REDSTONE_TORCH ? Direction.DOWN
                    : initial.getValue(BlockStateProperties.HORIZONTAL_FACING).getOpposite();
                reset(A, initial, AIR, false);
                out.writeByte(1);
                out.writeInt(Block.getId(initial));
                for (Direction d : Direction.values()) {
                    out.writeByte(level.getSignal(at, d));
                    out.writeByte(level.getDirectSignal(at, d));
                }
                for (int side = 0; side <= CONDUCTOR; ++side) {
                    for (int flags = 0; flags < 4; ++flags) {
                        neighbor(initial, side, (flags & 1) != 0, (flags & 2) != 0);
                    }
                }
                for (int flags = 0; flags < 8; ++flags) {
                    tick(A, initial, now + 256, (flags & 1) == 0 ? AIR : CONDUCTOR,
                        (flags & 2) != 0, (flags & 4) != 0);
                }
                if (initial.getValue(BlockStateProperties.LIT)) {
                    burnout(initial, 28, false);
                    burnout(initial, 60, false);
                    burnout(initial, 60, true);
                    burnout(initial, 61, false);
                }
            }
        }
        out.writeByte(0);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        try (var out = new DataOutputStream(Files.newOutputStream(Path.of(args[0])))) {
            var trace = new TorchTrace(out);
            try (var events = mockStatic(CraftEventFactory.class, call -> switch (call.getMethod().getName()) {
                case "callBinaryRedstoneChange" -> call.callRealMethod();
                case "callRedstoneChange" -> trace.listen(call.getArgument(1), call.getArgument(2), call.getArgument(3));
                default -> RETURNS_DEFAULTS.answer(call);
            })) {
                trace.write();
            }
        }
    }
}
