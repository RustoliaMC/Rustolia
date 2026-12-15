import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import java.io.BufferedOutputStream;
import java.io.DataOutputStream;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.HolderLookup;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.sounds.SoundSource;
import net.minecraft.util.RandomSource;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.SimpleContainer;
import net.minecraft.world.entity.player.Abilities;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.AbstractContainerMenu;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.context.BlockPlaceContext;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.SignalGetter;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.ComparatorBlock;
import net.minecraft.world.level.block.DiodeBlock;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.entity.ComparatorBlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.ticks.LevelTicks;
import net.minecraft.world.ticks.TickPriority;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockRedstoneEvent;
import static net.minecraft.world.level.block.state.properties.BlockStateProperties.*;
import static org.mockito.Mockito.*;

/**
 * Run Canvas ComparatorBlock against a sparse grid with real comparator
 * entities. Capture the front notifications without ticking the receivers.
 *
 * All fields are bytes except state IDs (big-endian u32). Records begin
 * with 1 (place), 2 (neighbor then forced tick), 3 (use), 4 (container)
 * or 0 (end). Type 4 has a slot count, (kind, count) pairs and signal,
 * where kinds 0..2 are stone, snowball and iron pickaxe. For types 1..3,
 * Initial ID, output, flags (1 disabled, 2 pending, 4 veto, 8 mayBuild),
 * player direction, cell count, cells (signed dx/dy/dz, ID, output).
 * Input, alternate input, prioritize, delay and signed priority (0,0 absent),
 * binary event (0 absent, 1 off, 2 on), front notifications, use success,
 * hundredths of pitch, final ID, saved OutputSignal, six pairs of weak and
 * direct signals in DOWN, UP, NORTH, SOUTH, WEST, EAST order.
 */
public final class ComparatorTrace {
    private static final BlockPos AT = new BlockPos(3, 64, 5);
    private static final int LAYOUTS = 32;
    private final ComparatorBlock comparator = (ComparatorBlock) Blocks.COMPARATOR;
    private final BlockState air = Blocks.AIR.defaultBlockState();
    private final BlockState stone = Blocks.STONE.defaultBlockState();
    private final BlockState source = Blocks.REDSTONE_BLOCK.defaultBlockState();
    private final Map<BlockPos, BlockState> cells = new LinkedHashMap<>();
    private final Map<BlockPos, ComparatorBlockEntity> entities = new HashMap<>();
    private final RandomSource random = RandomSource.create(24);
    private final Player player = mock(Player.class);
    private final Abilities abilities = new Abilities();
    private final BlockPlaceContext context = mock(BlockPlaceContext.class);
    private final BlockHitResult hit = new BlockHitResult(Vec3.atCenterOf(AT), Direction.UP, AT, false);
    private final HolderLookup.Provider lookup;
    private final DataOutputStream out;
    private final Method input, alternate;
    private final int[] rows = new int[5];
    private int flags, delay, priority, event, updates, writes, pitch;
    private Direction facing;

    private final LevelTicks<?> ticks = mock(LevelTicks.class, withSettings().stubOnly().defaultAnswer(call -> {
        if (!call.getMethod().getName().equals("willTickThisTick")) return RETURNS_DEFAULTS.answer(call);
        check(AT.equals(call.getArgument(0)) && call.getArgument(1) == comparator, "pending tick target");
        return (flags & 2) != 0;
    }));
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(call ->
        switch (call.getMethod().getName()) {
            case "getBlockTicks" -> ticks;
            case "getBlockState" -> cells.getOrDefault(call.getArgument(0), air);
            case "getBlockEntity" -> entities.get(call.getArgument(0));
            case "getEntitiesOfClass" -> java.util.List.of();
            case "enabledFeatures" -> FeatureFlags.DEFAULT_FLAGS;
            case "signalsDisabled" -> (flags & 1) != 0;
            case "getSignal", "getControlInputSignal", "getDirectSignal", "getDirectSignalTo" -> call.callRealMethod();
            case "setBlock" -> {
                check(AT.equals(call.getArgument(0)) && (int) call.getArgument(2) == Block.UPDATE_CLIENTS, "state write");
                cells.put(AT, call.getArgument(1));
                ++writes;
                yield true;
            }
            case "playSound" -> {
                check(call.getArgument(0) == player && AT.equals(call.getArgument(1))
                    && call.getArgument(2) == SoundEvents.COMPARATOR_CLICK && call.getArgument(3) == SoundSource.BLOCKS
                    && (float) call.getArgument(4) == 0.3F && writes == 0 && pitch == 0, "comparator click");
                pitch = Math.round(100 * (float) call.getArgument(5));
                yield null;
            }
            case "scheduleTick" -> {
                check(AT.equals(call.getArgument(0)) && call.getArgument(1) == comparator && delay == 0, "tick target");
                delay = call.getArgument(2);
                priority = call.getArguments().length == 3 ? TickPriority.NORMAL.getValue()
                    : ((TickPriority) call.getArgument(3)).getValue();
                yield null;
            }
            case "neighborChanged", "updateNeighborsAtExceptFromFacing" -> {
                check(AT.relative(facing.getOpposite()).equals(call.getArgument(0))
                    && call.getArgument(1) == comparator, "output neighbor");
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

    private ComparatorTrace(HolderLookup.Provider lookup, DataOutputStream out) throws Exception {
        this.lookup = lookup;
        this.out = out;
        input = ComparatorBlock.class.getDeclaredMethod("getInputSignal", Level.class, BlockPos.class, BlockState.class);
        alternate = DiodeBlock.class.getDeclaredMethod("getAlternateSignal", SignalGetter.class, BlockPos.class, BlockState.class);
        input.setAccessible(true);
        alternate.setAccessible(true);
        when(player.getAbilities()).thenReturn(abilities);
        when(context.getClickedPos()).thenReturn(AT);
        when(context.getLevel()).thenReturn(level);
        when(context.getHorizontalDirection()).thenAnswer(call -> facing.getOpposite());
    }

    private static void check(boolean ok, String what) {
        if (!ok) throw new AssertionError(what);
    }

    private BlockRedstoneEvent listen(BlockPos p, int old, int proposed) {
        check(p.equals(AT) && event == 0 && writes == (pitch == 0 ? 0 : 1)
            && old == (cells.get(AT).getValue(POWERED) ? 15 : 0) && proposed == 15 - old, "binary power transition");
        event = proposed == 0 ? 1 : 2;
        var answer = new BlockRedstoneEvent(null, old, proposed);
        if ((flags & 4) != 0) answer.setNewCurrent(7);
        return answer;
    }

    private static BlockState wire(int strength) {
        return Blocks.REDSTONE_WIRE.defaultBlockState().setValue(POWER, strength);
    }

    private static BlockState powered(Block block, Direction d) {
        return block.defaultBlockState().setValue(HORIZONTAL_FACING, d).setValue(POWERED, true);
    }

    private void put(BlockPos pos, BlockState state, int output) {
        var entity = (ComparatorBlockEntity) comparator.newBlockEntity(pos, state);
        entity.setOutputSignal(output);
        entities.put(pos, entity);
        cells.put(pos, state);
    }

    private void setup(int layout) {
        var back = AT.relative(facing);
        var far = back.relative(facing);
        var front = AT.relative(facing.getOpposite());
        var cw = facing.getClockWise();
        var side = AT.relative(cw);
        var other = AT.relative(cw.getOpposite());
        switch (layout) {
            case 0 -> {}
            case 1 -> cells.put(back, source);
            case 2 -> cells.put(back, wire(9));
            case 3 -> {
                cells.put(back, source);
                cells.put(side, wire(6));
            }
            case 4 -> {
                cells.put(back, wire(6));
                cells.put(other, wire(6));
            }
            case 5 -> {
                cells.put(back, wire(4));
                cells.put(side, wire(6));
            }
            case 6 -> {
                cells.put(back, wire(10));
                cells.put(side, wire(2));
                cells.put(other, wire(4));
            }
            case 7 -> {
                cells.put(back, wire(4));
                cells.put(side, source);
            }
            case 8, 9 -> cells.put(back, powered(Blocks.REPEATER, layout == 8 ? facing : facing.getOpposite()));
            case 10, 11 -> {
                cells.put(back, source);
                cells.put(side, powered(Blocks.REPEATER, layout == 10 ? cw : cw.getOpposite()));
            }
            case 12, 13 -> {
                put(back, powered(comparator, facing), 13);
                put(side, powered(comparator, cw), layout == 12 ? 5 : 13);
            }
            case 14 -> put(back, comparator.defaultBlockState().setValue(HORIZONTAL_FACING, facing), 13);
            case 15 -> put(back, powered(comparator, facing.getOpposite()), 10);
            case 16 -> cells.put(back, Blocks.COMPOSTER.defaultBlockState().setValue(LEVEL_COMPOSTER, 8));
            case 17 -> cells.put(back, Blocks.CAKE.defaultBlockState().setValue(BITES, 3));
            case 18 -> cells.put(back, Blocks.WATER_CAULDRON.defaultBlockState().setValue(LEVEL_CAULDRON, 2));
            case 19, 20 -> cells.put(back, Blocks.COPPER_BULB.weathering().unaffected().defaultBlockState().setValue(LIT, layout == 19));
            case 21 -> {
                cells.put(back, stone);
                cells.put(far, Blocks.COMPOSTER.defaultBlockState().setValue(LEVEL_COMPOSTER, 6));
            }
            case 22 -> {
                cells.put(back, stone);
                cells.put(far, Blocks.CAKE.defaultBlockState().setValue(BITES, 5));
                cells.put(side, wire(4));
            }
            case 23 -> {
                cells.put(back, stone);
                put(far, powered(comparator, facing), 10);
            }
            case 24 -> {
                cells.put(back, stone);
                cells.put(far, Blocks.COMPOSTER.defaultBlockState().setValue(LEVEL_COMPOSTER, 3));
                cells.put(back.relative(cw), powered(Blocks.REPEATER, cw));
            }
            case 25 -> {
                cells.put(back, Blocks.GLASS.defaultBlockState());
                cells.put(far, Blocks.COPPER_BULB.weathering().unaffected().defaultBlockState().setValue(LIT, true));
            }
            case 26, 27 -> {
                cells.put(back, source);
                cells.put(front, powered(Blocks.REPEATER, layout == 26 ? facing : facing.getOpposite()));
            }
            case 28 -> {
                cells.put(back, source);
                put(front, powered(comparator, cw), 7);
            }
            case 29 -> cells.put(back, powered(Blocks.LEVER, cw));
            case 30, 31 -> {
                cells.put(back, source);
                cells.put(side, powered(Blocks.LEVER, layout == 30 ? cw : cw.getOpposite()));
            }
            default -> throw new AssertionError("layout");
        }
    }

    private void row(int type, BlockState state, int layout, int bits, int output) throws Exception {
        delay = priority = event = updates = writes = pitch = 0;
        flags = bits;
        abilities.mayBuild = (flags & 8) != 0;
        facing = state.getValue(HORIZONTAL_FACING);
        cells.clear();
        entities.clear();
        cells.put(AT.below(), stone);
        setup(layout);
        if (type == 1) state = comparator.getStateForPlacement(context);
        rows[type]++;
        out.writeByte(type);
        out.writeInt(Block.getId(state));
        out.writeByte(output);
        out.writeByte(flags);
        out.writeByte(context.getHorizontalDirection().ordinal());
        out.writeByte(cells.size());
        for (var e : cells.entrySet()) {
            var delta = e.getKey().subtract(AT);
            out.writeByte(delta.getX());
            out.writeByte(delta.getY());
            out.writeByte(delta.getZ());
            out.writeInt(Block.getId(e.getValue()));
            var entity = entities.get(e.getKey());
            out.writeByte(entity == null ? 0 : entity.getOutputSignal());
        }
        put(AT, state, output);
        out.writeByte((int) input.invoke(comparator, level, AT, state));
        out.writeByte((int) alternate.invoke(comparator, level, AT, state));
        out.writeBoolean(comparator.shouldPrioritize(level, AT, state));
        boolean success = false;
        switch (type) {
            case 1 -> {
                state.onPlace(level, AT, air, false);
                comparator.setPlacedBy(level, AT, state, player, new ItemStack(Items.COMPARATOR));
                check(updates == 2 && event == 0, "placement");
            }
            case 2 -> {
                state.handleNeighborChanged(level, AT, Blocks.STONE, null, false);
                check(event == 0 && writes == 0 && updates == 0, "neighbor changed before tick");
                int scheduled = delay;
                state.tick(level, AT, random);
                check(delay == scheduled, "unexpected reschedule");
            }
            case 3 -> {
                var result = state.useWithoutItem(level, player, hit);
                check(result == (abilities.mayBuild ? InteractionResult.SUCCESS : InteractionResult.PASS), "build permission");
                success = result == InteractionResult.SUCCESS;
            }
            default -> throw new AssertionError("type");
        }
        check(writes == (success ? 1 : 0) + (event == 0 || (flags & 4) != 0 ? 0 : 1), "write count");
        check(updates == 0 || updates == 2, "partial neighbor update");
        out.writeByte(delay);
        out.writeByte(priority);
        out.writeByte(event);
        out.writeByte(updates);
        out.writeBoolean(success);
        out.writeByte(pitch);
        var next = cells.get(AT);
        out.writeInt(Block.getId(next));
        var saved = entities.get(AT).saveWithFullMetadata(lookup);
        int value = saved.getInt("OutputSignal").orElseThrow();
        check(BlockEntity.loadStatic(AT, next, saved, lookup) instanceof ComparatorBlockEntity loaded
            && loaded.getOutputSignal() == value, "restored output");
        out.writeByte(value);
        for (var d : Direction.values()) {
            out.writeByte(level.getSignal(AT, d));
            out.writeByte(level.getDirectSignal(AT, d));
        }
    }

    private void containers() throws Exception {
        var items = java.util.List.of(Items.STONE, Items.SNOWBALL, Items.IRON_PICKAXE);
        for (int size : new int[]{3, 5, 9, 18, 27, 36, 45, 54}) {
            for (int sample = 0; sample < 64; ++sample) {
                ++rows[4];
                out.writeByte(4);
                out.writeByte(size);
                var container = new SimpleContainer(size);
                for (int slot = 0; slot < size; ++slot) {
                    int kind = sample < 2 ? 0 : random.nextInt(items.size());
                    var item = new ItemStack(items.get(kind));
                    int limit = container.getMaxStackSize(item);
                    int count = switch (sample) {
                        case 0 -> 0;
                        case 1 -> slot == 0 ? 1 : 0;
                        case 2 -> limit;
                        default -> sample < 32
                            ? (slot * 28 < (sample - 3) * size ? limit : 0)
                            : random.nextInt(limit + 1);
                    };
                    item.setCount(count);
                    container.setItem(slot, item);
                    out.writeByte(kind);
                    out.writeByte(container.getItem(slot).getCount());
                }
                out.writeByte(AbstractContainerMenu.getRedstoneSignalFromContainer(container));
            }
        }
    }

    private void write() throws Exception {
        for (var state : comparator.getStateDefinition().getPossibleStates()) {
            for (int layout = 0; layout < LAYOUTS; ++layout) {
                if (state == comparator.defaultBlockState().setValue(HORIZONTAL_FACING, state.getValue(HORIZONTAL_FACING))) {
                    for (int flags : new int[]{0, 1}) row(1, state, layout, flags, 0);
                }
                // Cover mismatched saved output and POWERED as well as stable values.
                int old = switch (state.getValue(HORIZONTAL_FACING)) {
                    case NORTH -> 0;
                    case EAST -> 15;
                    case SOUTH -> layout % 16;
                    default -> 6;
                };
                for (int flags : new int[]{0, 1, 2, 4}) row(2, state, layout, flags, old);
                for (int flags : new int[]{0, 8, 9, 12}) row(3, state, layout, flags, old);
            }
        }
        containers();
        out.writeByte(0);
        Bootstrap.realStdoutPrintln("COMPARATOR " + java.util.Arrays.toString(rows));
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var lookup = RegistryDump.load().compositeAccess();
        var region = mock(RegionizedWorldData.class);
        region.shouldSignal = true;
        try (var out = new DataOutputStream(new BufferedOutputStream(Files.newOutputStream(Path.of(args[0]))))) {
            var trace = new ComparatorTrace(lookup, out);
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
