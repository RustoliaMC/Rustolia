import java.io.BufferedWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.sounds.SoundSource;
import net.minecraft.util.RandomSource;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.context.BlockPlaceContext;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.FenceGateBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockRedstoneEvent;
import static org.mockito.Mockito.*;

/** Real FenceGateBlock callbacks and SignalGetter. The mock supplies
 * cardinal walls, power below, and the result of one redstone listener. */
public final class GateTrace {
    private static final BlockPos AT = new BlockPos(47, 64, 42);
    private static final BlockHitResult HIT = new BlockHitResult(Vec3.atCenterOf(AT), Direction.UP, AT, false);
    private final Player player = mock(Player.class, withSettings().stubOnly());
    private final RandomSource random = RandomSource.create(777);
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(this::answer));
    private final StringBuilder effects = new StringBuilder();
    private BlockState state;
    private boolean source, disabled, veto, manual;
    private int walls;

    private Object answer(org.mockito.invocation.InvocationOnMock call) throws Throwable {
        return switch (call.getMethod().getName()) {
            case "getBlockState", "getBlockStateIfLoaded" -> {
                BlockPos pos = call.getArgument(0);
                if (pos.equals(AT)) yield state;
                if (source && pos.equals(AT.below())) yield Blocks.REDSTONE_BLOCK.defaultBlockState();
                for (Direction d : Direction.values())
                    if ((walls & (1 << d.ordinal())) != 0 && pos.equals(AT.relative(d)))
                        yield Blocks.COBBLESTONE_WALL.defaultBlockState();
                yield Blocks.AIR.defaultBlockState();
            }
            case "getRandom" -> random;
            case "signalsDisabled" -> disabled;
            case "getDirectSignal", "getDirectSignalTo", "getSignal", "hasNeighborSignal" -> call.callRealMethod();
            case "setBlock" -> {
                if (!AT.equals(call.getArgument(0)) || (int)call.getArgument(2) != (Block.UPDATE_CLIENTS | (manual ? Block.UPDATE_IMMEDIATE : 0)))
                    throw new AssertionError("unexpected gate write");
                state = call.getArgument(1);
                effects.append(" set=").append(Block.getId(state));
                yield true;
            }
            case "playSound" -> {
                SoundEvent sound = call.getArgument(2);
                float pitch = call.getArgument(5);
                if (!AT.equals(call.getArgument(1)) || call.getArgument(3) != SoundSource.BLOCKS
                    || (float)call.getArgument(4) != 1 || pitch < 0.9F || pitch > 1)
                    throw new AssertionError("unexpected gate sound");
                effects.append(" sound=").append(BuiltInRegistries.SOUND_EVENT.getId(sound))
                    .append(',').append(call.getArgument(0) == player);
                yield null;
            }
            default -> RETURNS_DEFAULTS.answer(call);
        };
    }

    private BlockRedstoneEvent vote(BlockPos pos, int old, int next) {
        if (!pos.equals(AT)) throw new AssertionError("unexpected redstone event");
        var event = new BlockRedstoneEvent(null, old, next);
        if (veto) event.setNewCurrent(7);
        effects.append(" vote=").append(old).append(',').append(next).append(',').append(event.getNewCurrent());
        return event;
    }

    private void write(BufferedWriter out, String action, BlockState initial, int arg) throws IOException {
        out.write(action + " " + Block.getId(initial) + " " + arg + " " + walls + " " + source
            + " " + disabled + " " + Block.getId(state));
        var shape = state.getCollisionShape(level, AT);
        if (!shape.isEmpty()) {
            var box = shape.bounds();
            for (double v : new double[]{box.minX, box.minY, box.minZ, box.maxX, box.maxY, box.maxZ})
                out.write(" " + Math.round(v * 16));
        }
        out.write(effects.toString());
        out.newLine();
        effects.setLength(0);
    }

    private void placements(BufferedWriter out, Block block) throws IOException {
        var ctx = mock(BlockPlaceContext.class, withSettings().stubOnly());
        when(ctx.getLevel()).thenReturn(level);
        when(ctx.getClickedPos()).thenReturn(AT);
        for (int yaw : new int[]{-180, -90, 0, 90}) {
            when(ctx.getHorizontalDirection()).thenReturn(Direction.fromYRot(yaw));
            for (int mask : new int[]{0, 4, 8, 16, 32, 60}) {
                walls = mask;
                for (int mode = 0; mode < 3; mode++) {
                    source = mode != 0;
                    disabled = mode == 2;
                    state = Blocks.AIR.defaultBlockState();
                    state = block.getStateForPlacement(ctx);
                    write(out, "place", block.defaultBlockState(), yaw);
                }
            }
        }
    }

    private void actions(BufferedWriter out, Block block) throws IOException {
        for (var initial : block.getStateDefinition().getPossibleStates()) {
            walls = initial.getValue(FenceGateBlock.IN_WALL) ?
                (1 << initial.getValue(FenceGateBlock.FACING).getClockWise().ordinal()) : 0;
            source = disabled = false;
            manual = true;
            for (int yaw : new int[]{-180, -90, 0, 90}) {
                state = initial;
                when(player.getDirection()).thenReturn(Direction.fromYRot(yaw));
                if (state.useWithoutItem(level, player, HIT) != InteractionResult.SUCCESS)
                    throw new AssertionError("gate hand interaction");
                write(out, "hand", initial, yaw);
            }
            manual = false;
            for (String action : new String[]{"fall", "rise", "vetoFall", "vetoRise", "disabled"}) {
                state = initial;
                source = action.equals("rise") || action.equals("vetoRise") || action.equals("disabled");
                disabled = action.equals("disabled");
                veto = action.startsWith("veto");
                state.handleNeighborChanged(level, AT, Blocks.REDSTONE_BLOCK, null, false);
                write(out, action, initial, 0);
            }
            if (block != Blocks.OAK_FENCE_GATE) continue;
            source = disabled = false;
            for (Direction d : Direction.values()) {
                BlockPos neighbor = AT.relative(d);
                int sides = d.getAxis().isVertical() ? 1 : 4;
                for (int mask = 0; mask < sides; mask++) {
                    walls = ((mask & 1) << d.ordinal()) | ((mask >> 1) << d.getOpposite().ordinal());
                    state = initial;
                    state = initial.updateShape(level, level, AT, d, neighbor, level.getBlockState(neighbor), random);
                    write(out, "shape", initial, d.ordinal());
                }
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        var trace = new GateTrace();
        try (var out = Files.newBufferedWriter(Path.of(args[0]));
             var events = mockStatic(CraftEventFactory.class, call -> switch (call.getMethod().getName()) {
                 case "callBinaryRedstoneChange" -> call.callRealMethod();
                 case "callRedstoneChange" -> trace.vote(call.getArgument(1), call.getArgument(2), call.getArgument(3));
                 default -> RETURNS_DEFAULTS.answer(call);
             })) {
            for (Block block : BuiltInRegistries.BLOCK) {
                if (!(block instanceof FenceGateBlock)) continue;
                trace.placements(out, block);
                trace.actions(out, block);
            }
        }
    }
}

