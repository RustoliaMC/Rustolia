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
import net.minecraft.world.level.block.TrapDoorBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.Half;
import net.minecraft.world.level.material.Fluids;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockRedstoneEvent;
import static org.mockito.Mockito.*;

/** Real TrapDoorBlock callbacks and SignalGetter. The fixture supplies an
 * east neighbor, records writes, and optionally vetoes binary transitions. */
public final class TrapdoorTrace {
    private static final BlockPos AT = new BlockPos(47, 64, 42);
    private static final BlockHitResult HIT = new BlockHitResult(Vec3.atCenterOf(AT), Direction.UP, AT, false);
    private final Player player = mock(Player.class, withSettings().stubOnly());
    private final RandomSource random = RandomSource.create(777);
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(this::answer));
    private final StringBuilder effects = new StringBuilder();
    private BlockState state;
    private boolean source, wet, disabled, veto;

    private Object answer(org.mockito.invocation.InvocationOnMock call) throws Throwable {
        return switch (call.getMethod().getName()) {
            case "getBlockState", "getBlockStateIfLoaded" -> {
                BlockPos pos = call.getArgument(0);
                if (pos.equals(AT)) yield state;
                yield (source && pos.equals(AT.east()) ? Blocks.REDSTONE_BLOCK : Blocks.AIR).defaultBlockState();
            }
            case "getFluidState" -> wet ? Fluids.WATER.getSource(false) : Fluids.EMPTY.defaultFluidState();
            case "getRandom" -> random;
            case "signalsDisabled" -> disabled;
            case "getDirectSignal", "getDirectSignalTo", "getSignal", "hasNeighborSignal" -> call.callRealMethod();
            case "setBlock" -> {
                if (!AT.equals(call.getArgument(0)) || (int)call.getArgument(2) != Block.UPDATE_CLIENTS)
                    throw new AssertionError("unexpected trapdoor write");
                state = call.getArgument(1);
                effects.append(" set=").append(Block.getId(state));
                yield true;
            }
            case "scheduleTick" -> {
                if (!AT.equals(call.getArgument(0)) || call.getArgument(1) != Fluids.WATER || (int)call.getArgument(2) != 5)
                    throw new AssertionError("unexpected water tick");
                effects.append(" water");
                yield null;
            }
            case "playSound" -> {
                SoundEvent sound = call.getArgument(2);
                float pitch = call.getArgument(5);
                if (!AT.equals(call.getArgument(1)) || call.getArgument(3) != SoundSource.BLOCKS
                    || (float)call.getArgument(4) != 1 || pitch < 0.9F || pitch > 1)
                    throw new AssertionError("unexpected trapdoor sound");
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

    private void placements(BufferedWriter out, Block block) throws IOException {
        state = Blocks.AIR.defaultBlockState();
        disabled = false;
        var ctx = mock(BlockPlaceContext.class, withSettings().stubOnly());
        when(ctx.getLevel()).thenReturn(level);
        when(ctx.getClickedPos()).thenReturn(AT);
        for (Direction face : Direction.values()) {
            when(ctx.getClickedFace()).thenReturn(face);
            for (int height : new int[]{8, 12}) {
                when(ctx.getClickLocation()).thenReturn(new Vec3(47.5, 64 + height / 16.0, 42.5));
                for (boolean replace : new boolean[]{false, true}) {
                    when(ctx.replacingClickedOnBlock()).thenReturn(replace);
                    for (int mode = 0; mode < 4; mode++) {
                        source = (mode & 1) != 0;
                        wet = (mode & 2) != 0;
                        int yaw = (mode - 2) * 90;
                        when(ctx.getHorizontalDirection()).thenReturn(Direction.fromYRot(yaw));
                        out.write("place " + Block.getId(block.defaultBlockState()) + " " + face.ordinal()
                            + " " + height + " " + replace + " " + yaw + " " + wet + " " + source
                            + " " + Block.getId(block.getStateForPlacement(ctx)));
                        out.newLine();
                    }
                }
            }
        }
    }

    private void actions(BufferedWriter out, Block block) throws IOException {
        for (int mask = 0; mask < 16; mask++) {
            wet = (mask & 1) != 0;
            var initial = block.defaultBlockState()
                .setValue(TrapDoorBlock.WATERLOGGED, wet)
                .setValue(TrapDoorBlock.OPEN, (mask & 2) != 0)
                .setValue(TrapDoorBlock.POWERED, (mask & 4) != 0)
                .setValue(TrapDoorBlock.HALF, (mask & 8) == 0 ? Half.TOP : Half.BOTTOM)
                .setValue(TrapDoorBlock.FACING, Direction.fromYRot((mask & 3) * 90));
            for (String action : new String[]{"hand", "shape", "fall", "rise", "vetoFall", "vetoRise", "disabled"}) {
                state = initial;
                source = action.equals("rise") || action.equals("vetoRise") || action.equals("disabled");
                disabled = action.equals("disabled");
                veto = action.startsWith("veto");
                effects.setLength(0);
                if (action.equals("hand")) {
                    var result = state.useWithoutItem(level, player, HIT);
                    if (result != InteractionResult.SUCCESS && result != InteractionResult.PASS)
                        throw new AssertionError("unexpected hand result");
                    effects.append(" used=").append(result == InteractionResult.SUCCESS);
                } else if (action.equals("shape")) {
                    state = state.updateShape(level, level, AT, Direction.EAST, AT.east(),
                        level.getBlockState(AT.east()), random);
                } else {
                    state.handleNeighborChanged(level, AT, Blocks.REDSTONE_BLOCK, null, false);
                }
                var bounds = state.getCollisionShape(level, AT).bounds();
                out.write(action + " " + Block.getId(initial) + " " + Block.getId(state)
                    + " " + state.getFluidState().is(Fluids.WATER));
                for (double value : new double[]{bounds.minX, bounds.minY, bounds.minZ, bounds.maxX, bounds.maxY, bounds.maxZ})
                    out.write(" " + Math.round(value * 16));
                out.write(effects.toString());
                out.newLine();
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        var trace = new TrapdoorTrace();
        try (var out = Files.newBufferedWriter(Path.of(args[0]));
             var events = mockStatic(CraftEventFactory.class, call -> switch (call.getMethod().getName()) {
                 case "callBinaryRedstoneChange" -> call.callRealMethod();
                 case "callRedstoneChange" -> trace.vote(call.getArgument(1), call.getArgument(2), call.getArgument(3));
                 default -> RETURNS_DEFAULTS.answer(call);
             })) {
            for (Block block : new Block[]{Blocks.OAK_TRAPDOOR, Blocks.CHERRY_TRAPDOOR, Blocks.BAMBOO_TRAPDOOR,
                    Blocks.CRIMSON_TRAPDOOR, Blocks.IRON_TRAPDOOR, Blocks.COPPER_TRAPDOOR.weathering().exposed()}) {
                trace.placements(out, block);
                trace.actions(out, block);
            }
        }
    }
}
