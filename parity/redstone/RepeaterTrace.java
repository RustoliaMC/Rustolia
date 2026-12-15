import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import java.io.DataOutputStream;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.entity.player.Abilities;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.context.BlockPlaceContext;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.DiodeBlock;
import net.minecraft.world.level.block.RepeaterBlock;
import net.minecraft.world.level.block.SupportType;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.SlabType;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.ticks.LevelTicks;
import net.minecraft.world.ticks.TickPriority;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockRedstoneEvent;
import static net.minecraft.world.level.block.state.properties.BlockStateProperties.*;
import static org.mockito.Mockito.*;

/**
 * Canvas DiodeBlock and RepeaterBlock bound to a sparse, non-recursive level.
 * Exercise the actual methods once per record. Neighbor fanout and schedule
 * requests are inspected, not recursively executed by a synthetic engine.
 *
 * Unsigned bytes except state IDs (big-endian u32) and tick priorities (i8).
 * D6 = DOWN, UP, NORTH, SOUTH, WEST, EAST. GRID = flags plus four IDs
 * (N,S,W,E). All other blocks are air apart from stone below the center.
 * Flags = disabled signals (1), willTickThisTick (2), binary veto via 7 (4).
 * TIME = delay, priority (0,0 if absent). RESULT = event (none 0, off 1,
 * on 2), next ID, TIME. Each row starts with a type, terminated by type 0.
 *
 * 1 ID, D6 * (weak, direct, wire-connects)
 * 2 ID, mayBuild, succeeded, next ID
 * 3 player's horizontal direction, GRID, placed ID, TIME
 * 4 ID, GRID, input power, locked, prioritize, D6 * new shape ID, TIME
 * 5 ID, GRID, RESULT
 * 6 ID, input ID, TIME, RESULT, RESULT (input disappears before first tick)
 * 7 ID, support ID, full up, rigid up, survives, updated ID
 */
public final class RepeaterTrace {
    private static final BlockPos AT = new BlockPos(3,64,5);
    private static final Direction[] HORIZONTAL = {Direction.NORTH, Direction.SOUTH, Direction.WEST, Direction.EAST};
    private static final int LAYOUTS = 16;
    private final RepeaterBlock repeater = (RepeaterBlock) Blocks.REPEATER;
    private final BlockState air = Blocks.AIR.defaultBlockState();
    private final BlockState source = Blocks.REDSTONE_BLOCK.defaultBlockState();
    private final BlockState wire = Blocks.REDSTONE_WIRE.defaultBlockState().setValue(POWER, 6);
    private final Map<BlockPos,BlockState> cells = new HashMap<>();
    private final RandomSource random = RandomSource.create(24);
    private final Player player = mock(Player.class);
    private final Abilities abilities = new Abilities();
    private final BlockPlaceContext context = mock(BlockPlaceContext.class);
    private final BlockHitResult hit = new BlockHitResult(Vec3.atCenterOf(AT), Direction.UP, AT, false);
    private final int[] rows = new int[8];
    private final DataOutputStream out;
    private final Method input;
    private int flags, delay, priority, event, writes, updates;
    private Direction facing;

    private final LevelTicks<?> ticks = mock(LevelTicks.class, withSettings().stubOnly().defaultAnswer(call -> {
        if (!call.getMethod().getName().equals("willTickThisTick")) return RETURNS_DEFAULTS.answer(call);
        check(AT.equals(call.getArgument(0)) && call.getArgument(1) == repeater, "pending tick");
        return (flags & 2) != 0;
    }));
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(call ->
        switch (call.getMethod().getName()) {
            case "getBlockTicks" -> ticks;
            case "getBlockState" -> cells.getOrDefault(call.getArgument(0), air);
            case "enabledFeatures" -> FeatureFlags.DEFAULT_FLAGS;
            case "signalsDisabled" -> (flags & 1) != 0;
            case "getSignal", "getControlInputSignal", "getDirectSignal", "getDirectSignalTo",
                 "setBlockAndUpdate" -> call.callRealMethod();
            case "setBlock" -> {
                check(AT.equals(call.getArgument(0)) && writes == 0, "state write");
                writes = call.getArgument(2);
                cells.put(AT, call.getArgument(1));
                yield true;
            }
            case "scheduleTick" -> {
                check(AT.equals(call.getArgument(0)) && call.getArgument(1) == repeater && delay == 0, "tick target");
                delay = call.getArgument(2);
                priority = call.getArguments().length == 3 ? TickPriority.NORMAL.getValue()
                    : ((TickPriority) call.getArgument(3)).getValue();
                yield null;
            }
            case "neighborChanged", "updateNeighborsAtExceptFromFacing" -> {
                check(AT.relative(facing.getOpposite()).equals(call.getArgument(0))
                    && call.getArgument(1) == repeater, "output neighbor");
                if (call.getMethod().getName().equals("neighborChanged")) {
                    check(updates == 0, "front update order");
                } else {
                    check(updates == 1 && call.getArgument(2) == facing, "skip backwards");
                }
                ++updates;
                yield null;
            }
            default -> RETURNS_DEFAULTS.answer(call);
        }));

    private RepeaterTrace(DataOutputStream out) throws Exception {
        this.out = out;
        input = DiodeBlock.class.getDeclaredMethod("getInputSignal", Level.class, BlockPos.class, BlockState.class);
        input.setAccessible(true);
        when(player.getAbilities()).thenReturn(abilities);
        when(context.getClickedPos()).thenReturn(AT);
        when(context.getLevel()).thenReturn(level);
        when(context.getHorizontalDirection()).thenAnswer(call -> facing.getOpposite());
    }

    private static void check(boolean ok, String what) {
        if (!ok) throw new AssertionError(what);
    }

    private void clearEffects() {
        delay = priority = event = writes = updates = 0;
    }

    private BlockState diode(Direction d, boolean powered) {
        return repeater.defaultBlockState().setValue(HORIZONTAL_FACING, d).setValue(POWERED, powered);
    }

    private void reset(BlockState initial, int layout, int bits) {
        clearEffects();
        flags = bits;
        facing = initial.getValue(HORIZONTAL_FACING);
        cells.clear();
        cells.put(AT, initial);
        cells.put(AT.below(), Blocks.STONE.defaultBlockState());
        var back = AT.relative(facing);
        var front = AT.relative(facing.getOpposite());
        Direction cw = facing.getClockWise(), ccw = facing.getCounterClockWise();
        switch (layout) {
            case 0 -> {}
            case 1 -> cells.put(back, source);
            case 2 -> cells.put(back, wire);
            case 3 -> cells.put(back, diode(facing, true));
            case 4 -> cells.put(back, diode(facing.getOpposite(), true));
            case 5 -> {
                cells.put(back, source);
                cells.put(AT.relative(cw), diode(cw, true));
            }
            case 6 -> {
                cells.put(back, source);
                cells.put(AT.relative(cw), diode(cw.getOpposite(), true));
            }
            case 7 -> cells.put(AT.relative(ccw), diode(ccw, true));
            case 8 -> cells.put(AT.relative(cw), source);
            case 9 -> cells.put(AT.relative(ccw), wire);
            case 10 -> {
                cells.put(back, source);
                cells.put(front, diode(facing, false));
            }
            case 11 -> cells.put(front, diode(facing, false));
            case 12 -> {
                cells.put(back, source);
                cells.put(front, diode(facing.getOpposite(), false));
            }
            case 13 -> {
                cells.put(back, source);
                cells.put(front, Blocks.COMPARATOR.defaultBlockState().setValue(HORIZONTAL_FACING, cw));
            }
            case 14 -> cells.put(back, Blocks.LEVER.defaultBlockState().setValue(POWERED, true));
            case 15 -> {
                cells.put(back, source);
                cells.put(AT.relative(ccw), diode(ccw, false));
            }
            default -> throw new AssertionError("layout");
        }
    }

    private BlockRedstoneEvent listen(BlockPos p, int old, int proposed) {
        check(p.equals(AT) && event == 0 && writes == 0 && old == (cells.get(AT).getValue(POWERED) ? 15 : 0)
            && proposed == 15 - old, "binary event order and current");
        event = proposed == 0 ? 1 : 2;
        var answer = new BlockRedstoneEvent(null, old, proposed);
        if ((flags & 4) != 0) answer.setNewCurrent(7);
        return answer;
    }

    private void row(int type) throws Exception {
        rows[type]++;
        out.writeByte(type);
    }

    private void id(BlockState state) throws Exception {
        out.writeInt(Block.getId(state));
    }

    private void grid() throws Exception {
        out.writeByte(flags);
        for (var d : HORIZONTAL) id(level.getBlockState(AT.relative(d)));
    }

    private void schedule() throws Exception {
        out.writeByte(delay);
        out.writeByte(priority);
    }

    private void outputs(BlockState state) throws Exception {
        reset(state, 0, 0);
        row(1);
        id(state);
        for (var d : Direction.values()) {
            out.writeByte(level.getSignal(AT, d));
            out.writeByte(level.getDirectSignal(AT, d));
            out.writeBoolean(state.shouldRedstoneWireConnectTo(level, AT, d));
        }
        for (boolean build : new boolean[]{false, true}) {
            reset(state, 0, 0);
            abilities.mayBuild = build;
            var result = state.useWithoutItem(level, player, hit);
            check(result == (build ? InteractionResult.SUCCESS : InteractionResult.PASS), "build permission");
            check(writes == (build ? Block.UPDATE_ALL : 0) && delay == 0 && event == 0, "delay cycle");
            row(2);
            id(state);
            out.writeBoolean(build);
            out.writeBoolean(result == InteractionResult.SUCCESS);
            id(cells.get(AT));
        }
    }

    private void placement(Direction d, int layout, int bits) throws Exception {
        reset(diode(d, false), layout, bits);
        cells.remove(AT);
        var placed = repeater.getStateForPlacement(context);
        cells.put(AT, placed);
        placed.onPlace(level, AT, air, false);
        check(updates == 2, "onPlace front fanout");
        repeater.setPlacedBy(level, AT, placed, player, new ItemStack(Items.REPEATER));
        check(event == 0 && writes == 0, "immediate placement power");
        row(3);
        out.writeByte(context.getHorizontalDirection().ordinal());
        grid();
        id(placed);
        schedule();
        cells.remove(AT);
        clearEffects();
        placed.affectNeighborsAfterRemoval(level, AT, false);
        check(updates == 2, "removal front fanout");
        clearEffects();
        placed.affectNeighborsAfterRemoval(level, AT, true);
        check(updates == 0, "piston removal");
    }

    private BlockState shape(BlockState state, Direction side) {
        var p = AT.relative(side);
        return state.updateShape(level, level, AT, side, p, level.getBlockState(p), random);
    }

    private void neighbor(BlockState state, int layout, int bits) throws Exception {
        reset(state, layout, bits);
        row(4);
        id(state);
        grid();
        out.writeByte((int) input.invoke(repeater, level, AT, state));
        out.writeBoolean(repeater.isLocked(level, AT, state));
        out.writeBoolean(repeater.shouldPrioritize(level, AT, state));
        for (Direction d : Direction.values()) id(shape(state, d));
        state.handleNeighborChanged(level, AT, Blocks.STONE, null, false);
        check(event == 0 && writes == 0, "immediate neighbor power");
        schedule();
    }

    private void tick() throws Exception {
        clearEffects();
        cells.get(AT).tick(level, AT, random);
        check(writes == (event == 0 || (flags & 4) != 0 ? 0 : Block.UPDATE_CLIENTS), "tick update flags");
        out.writeByte(event);
        id(cells.get(AT));
        schedule();
    }

    private void shortPulse(BlockState state) throws Exception {
        reset(state, 1, 0);
        row(6);
        id(state);
        id(source);
        state.handleNeighborChanged(level, AT, Blocks.REDSTONE_BLOCK, null, false);
        schedule();
        check(delay > 0 && priority == TickPriority.HIGH.getValue(), "rising pulse");
        cells.remove(AT.relative(facing));
        tick();
        check(event == 2 && delay > 0 && priority == TickPriority.VERY_HIGH.getValue(), "pulse extension");
        tick();
        check(event == 1 && delay == 0 && cells.get(AT) == state, "pulse completion");
    }

    private void support() throws Exception {
        var state = repeater.defaultBlockState();
        var slab = Blocks.STONE_SLAB.defaultBlockState();
        for (var base : new BlockState[]{air, Blocks.STONE.defaultBlockState(), Blocks.GLASS.defaultBlockState(),
                slab, slab.setValue(SLAB_TYPE, SlabType.TOP), Blocks.HOPPER.defaultBlockState(),
                Blocks.CAULDRON.defaultBlockState(), Blocks.OAK_FENCE.defaultBlockState(), Blocks.SOUL_SAND.defaultBlockState()}) {
            reset(state, 0, 0);
            var below = AT.below();
            cells.put(below, base);
            row(7);
            id(state);
            id(base);
            out.writeBoolean(base.isFaceSturdy(level, below, Direction.UP));
            out.writeBoolean(base.isFaceSturdy(level, below, Direction.UP, SupportType.RIGID));
            out.writeBoolean(state.canSurvive(level, AT));
            id(shape(state, Direction.DOWN));
        }
    }

    private void write() throws Exception {
        for (var d : HORIZONTAL) {
            for (int layout = 0; layout < LAYOUTS; ++layout) {
                placement(d, layout, 0);
                placement(d, layout, 1);
            }
        }
        for (var state : repeater.getStateDefinition().getPossibleStates()) {
            outputs(state);
            for (int layout = 0; layout < LAYOUTS; ++layout) {
                for (int bits : new int[]{0, 1, 2}) neighbor(state, layout, bits);
                for (int bits : new int[]{0, 1, 4}) {
                    reset(state, layout, bits);
                    row(5);
                    id(state);
                    grid();
                    tick();
                }
            }
            if (!state.getValue(LOCKED) && !state.getValue(POWERED)) shortPulse(state);
        }
        support();
        out.writeByte(0);
        Bootstrap.realStdoutPrintln("REPEATER " + java.util.Arrays.toString(rows));
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        var region = mock(RegionizedWorldData.class);
        region.shouldSignal = true;
        try (var out = new DataOutputStream(Files.newOutputStream(Path.of(args[0])))) {
            var trace = new RepeaterTrace(out);
            try (var scheduler = mockStatic(TickRegionScheduler.class);
                 var events = mockStatic(CraftEventFactory.class, call -> switch (call.getMethod().getName()) {
                     case "callBinaryRedstoneChange" -> call.callRealMethod();
                     case "callRedstoneChange" -> trace.listen(call.getArgument(1), call.getArgument(2), call.getArgument(3));
                     default -> RETURNS_DEFAULTS.answer(call);
                 })) {
                scheduler.when(TickRegionScheduler::getCurrentRegionizedWorldData).thenReturn(region);
                trace.write();
            }
        }
    }
}
