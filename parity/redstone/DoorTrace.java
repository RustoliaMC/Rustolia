import io.papermc.paper.configuration.GlobalConfiguration;
import java.io.BufferedWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.LinkedHashMap;
import java.util.Map;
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
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.context.BlockPlaceContext;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.DoorBlock;
import net.minecraft.world.level.block.SlabBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.DoorHingeSide;
import net.minecraft.world.level.block.state.properties.DoubleBlockHalf;
import net.minecraft.world.level.block.state.properties.SlabType;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockRedstoneEvent;
import static org.mockito.Mockito.*;

/** Real DoorBlock callbacks and SignalGetter over a sparse level. On a door
 * write deliver the vertical shape update to its counterpart synchronously. */
public final class DoorTrace {
    private static final BlockPos LOWER = new BlockPos(47, 64, 42);
    private final BlockState AIR = Blocks.AIR.defaultBlockState();
    private final BlockState STONE = Blocks.STONE.defaultBlockState();
    private final BlockState POWER = Blocks.REDSTONE_BLOCK.defaultBlockState();
    private final Map<BlockPos, BlockState> cells = new LinkedHashMap<>();
    private final RandomSource random = RandomSource.create(777);
    private final Player player = mock(Player.class, withSettings().stubOnly());
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(this::answer));
    private final BlockPlaceContext context = mock(BlockPlaceContext.class, withSettings().stubOnly());
    private final StringBuilder effects = new StringBuilder();
    private BlockPos at;
    private boolean hand, veto, disabled;

    private BlockState read(BlockPos pos) {
        return cells.getOrDefault(pos, AIR);
    }

    private Object answer(org.mockito.invocation.InvocationOnMock call) throws Throwable {
        return switch (call.getMethod().getName()) {
            case "getBlockState", "getBlockStateIfLoaded" -> read(call.getArgument(0));
            case "getMaxY" -> 319;
            case "getRandom" -> random;
            case "signalsDisabled" -> disabled;
            case "getDirectSignal", "getDirectSignalTo", "getSignal", "hasNeighborSignal" -> call.callRealMethod();
            case "setBlockAndUpdate" -> {
                if (!at.above().equals(call.getArgument(0))) throw new AssertionError("placement");
                cells.put(at.above(), call.getArgument(1));
                yield true;
            }
            case "setBlock" -> {
                int flags = Block.UPDATE_CLIENTS | (hand ? Block.UPDATE_IMMEDIATE : 0);
                if (!at.equals(call.getArgument(0)) || (int)call.getArgument(2) != flags)
                    throw new AssertionError("door write");
                BlockState next = call.getArgument(1);
                cells.put(at, next);
                Direction face = at.equals(LOWER) ? Direction.DOWN : Direction.UP;
                BlockPos other = at.relative(face.getOpposite());
                BlockState mirrored = read(other).updateShape(level, level, other, face, at, next, random);
                cells.put(other, mirrored);
                effects.append(" set=").append(Block.getId(next)).append(" set=").append(Block.getId(mirrored));
                yield true;
            }
            case "playSound" -> {
                SoundEvent sound = call.getArgument(2);
                float pitch = call.getArgument(5);
                if (!at.equals(call.getArgument(1)) || call.getArgument(3) != SoundSource.BLOCKS
                    || (float)call.getArgument(4) != 1 || pitch < 0.9F || pitch > 1
                    || call.getArgument(0) != (hand ? player : null))
                    throw new AssertionError("door sound");
                effects.append(" sound=").append(BuiltInRegistries.SOUND_EVENT.getId(sound)).append(',').append(hand);
                yield null;
            }
            default -> RETURNS_DEFAULTS.answer(call);
        };
    }

    private BlockRedstoneEvent vote(BlockPos pos, int old, int next) {
        if (!pos.equals(at)) throw new AssertionError("event position");
        var event = new BlockRedstoneEvent(null, old, next);
        if (veto) event.setNewCurrent(7);
        effects.append(" vote=").append(old).append(',').append(next).append(',').append(event.getNewCurrent());
        return event;
    }

    // Every row carries the initial absolute coordinates and state IDs.
    private String input(String name) {
        var line = new StringBuilder(name).append(' ').append(at.getY());
        cells.forEach((p, s) -> line.append(' ').append(p.getX()).append(' ').append(p.getY())
            .append(' ').append(p.getZ()).append(' ').append(Block.getId(s)));
        return line.append('|').toString();
    }

    private void placements(BufferedWriter out, DoorBlock door) throws IOException {
        ItemStack stack = new ItemStack(door);
        when(context.getLevel()).thenReturn(level);
        when(context.getItemInHand()).thenReturn(stack);
        disabled = false;
        // All wood/metal variants at three hit coordinates per axis. Also
        // vary full collision, adjacent lower doors, height and support on oak.
        for (int yaw : new int[]{-180, -90, 0, 90}) {
            Direction facing = Direction.fromYRot(yaw);
            when(context.getHorizontalDirection()).thenReturn(facing);
            for (int layout = 0; layout < (door == Blocks.OAK_DOOR ? 32 : 3); layout++) {
                at = new BlockPos(47, layout == 30 ? 318 : layout == 31 ? 319 : 64, 42);
                when(context.getClickedPos()).thenReturn(at);
                BlockPos left = at.relative(facing.getCounterClockWise());
                BlockPos right = at.relative(facing.getClockWise());
                for (int x : new int[]{4, 8, 12}) for (int z : new int[]{4, 8, 12}) {
                    when(context.getClickLocation()).thenReturn(Vec3.atLowerCornerOf(at).add(x / 16., 0, z / 16.));
                    cells.clear();
                    cells.put(at.below(), STONE);
                    if (layout == 1) cells.put(at.east(), POWER);
                    if (layout == 2) cells.put(at.above().east(), POWER);
                    if (layout >= 3 && layout < 18) {
                        var sides = new BlockPos[]{left, left.above(), right, right.above()};
                        for (int i = 0; i < 4; i++) if (((layout - 2) & 1 << i) != 0) cells.put(sides[i], STONE);
                    }
                    var pair = Blocks.IRON_DOOR.defaultBlockState();
                    var slab = Blocks.OAK_SLAB.defaultBlockState();
                    switch (layout) {
                        case 18 -> cells.put(left, pair);
                        case 19 -> cells.put(right, pair);
                        case 20 -> { cells.put(left, pair); cells.put(right, pair); }
                        case 21 -> cells.put(left, pair.setValue(DoorBlock.HALF, DoubleBlockHalf.UPPER));
                        case 22 -> { cells.put(left, pair); cells.put(left.above(), STONE); }
                        case 23 -> { cells.put(right, pair); cells.put(right.above(), STONE); }
                        case 24 -> cells.put(at.above(), STONE);
                        case 25 -> cells.put(at.below(), AIR);
                        case 26 -> cells.put(at.below(), slab);
                        case 27 -> cells.put(at.below(), slab.setValue(SlabBlock.TYPE, SlabType.TOP));
                        case 28 -> cells.put(at.above(), Blocks.WATER.defaultBlockState());
                        case 29 -> cells.put(at, STONE);
                    }
                    String row = input("place " + Block.getId(door.defaultBlockState()) + " " + yaw + " " + x + " " + z);
                    var state = door.getStateForPlacement(context);
                    if (state == null || !read(at).canBeReplaced(context) || !state.canSurvive(level, at)) {
                        out.write(row + "-\n");
                    } else {
                        cells.put(at, state);
                        door.setPlacedBy(level, at, state, player, stack);
                        out.write(row + Block.getId(state) + " " + Block.getId(read(at.above())) + "\n");
                    }
                }
            }
        }
    }

    private void actions(BufferedWriter out, DoorBlock door) throws IOException {
        for (int mask = 0; mask < 16; mask++) {
            var lower = door.defaultBlockState()
                .setValue(DoorBlock.FACING, Direction.fromYRot((mask & 3) * 90))
                .setValue(DoorBlock.HINGE, (mask & 4) == 0 ? DoorHingeSide.LEFT : DoorHingeSide.RIGHT)
                .setValue(DoorBlock.OPEN, (mask & 1) != 0)
                .setValue(DoorBlock.POWERED, (mask & 2) != 0);
            var upper = lower.setValue(DoorBlock.HALF, DoubleBlockHalf.UPPER);
            at = (mask & 8) == 0 ? LOWER : LOWER.above();
            for (String action : new String[]{"hand", "fall", "rise", "other", "vetoFall", "vetoRise", "disabled"}) {
                cells.clear();
                cells.put(LOWER.below(), STONE);
                cells.put(LOWER, lower);
                cells.put(LOWER.above(), upper);
                effects.setLength(0);
                hand = action.equals("hand");
                disabled = action.equals("disabled");
                veto = action.startsWith("veto");
                if (action.equals("rise") || action.equals("vetoRise") || disabled) cells.put(at.east(), POWER);
                if (action.equals("other")) cells.put((at.equals(LOWER) ? at.above() : LOWER).east(), POWER);
                String row = input(action);
                if (hand) {
                    var hit = new BlockHitResult(Vec3.atCenterOf(at), Direction.NORTH, at, false);
                    var result = read(at).useWithoutItem(level, player, hit);
                    if (result != InteractionResult.SUCCESS && result != InteractionResult.PASS)
                        throw new AssertionError("door hand result");
                    effects.append(" used=").append(result == InteractionResult.SUCCESS);
                } else {
                    read(at).handleNeighborChanged(level, at, Blocks.REDSTONE_BLOCK, null, false);
                }
                var bounds = read(at).getCollisionShape(level, at).bounds();
                out.write(row + Block.getId(read(LOWER)) + " " + Block.getId(read(LOWER.above())));
                for (double value : new double[]{bounds.minX, bounds.minY, bounds.minZ, bounds.maxX, bounds.maxY, bounds.maxZ})
                    out.write(" " + Math.round(value * 16));
                out.write(effects + "\n");
            }
        }
    }

    private void shapes(BufferedWriter out, DoorBlock door) throws IOException {
        for (var half : DoubleBlockHalf.values()) {
            at = half == DoubleBlockHalf.LOWER ? LOWER : LOWER.above();
            var state = door.defaultBlockState().setValue(DoorBlock.HALF, half);
            for (Direction face : new Direction[]{Direction.UP, Direction.DOWN, Direction.EAST}) {
                var other = at.relative(face);
                for (var neighbor : new BlockState[]{AIR, STONE, state, state.cycle(DoorBlock.HALF).cycle(DoorBlock.OPEN),
                        Blocks.IRON_DOOR.defaultBlockState().setValue(DoorBlock.HALF, half).cycle(DoorBlock.HALF)}) {
                    cells.clear();
                    cells.put(at, state);
                    cells.put(other, neighbor);
                    var next = state.updateShape(level, level, at, face, other, neighbor, random);
                    out.write(input("shape " + face.ordinal()) + Block.getId(next) + "\n");
                }
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        var config = new GlobalConfiguration();
        config.unsupportedSettings = config.new UnsupportedSettings();
        var trace = new DoorTrace();
        try (var out = Files.newBufferedWriter(Path.of(args[0]));
             var globals = mockStatic(GlobalConfiguration.class);
             var events = mockStatic(CraftEventFactory.class, call -> switch (call.getMethod().getName()) {
                 case "callBinaryRedstoneChange" -> call.callRealMethod();
                 case "callRedstoneChange" -> trace.vote(call.getArgument(1), call.getArgument(2), call.getArgument(3));
                 default -> RETURNS_DEFAULTS.answer(call);
             })) {
            globals.when(GlobalConfiguration::get).thenReturn(config);
            for (Block block : BuiltInRegistries.BLOCK) {
                if (block instanceof DoorBlock door) {
                    trace.placements(out, door);
                    trace.actions(out, door);
                    trace.shapes(out, door);
                }
            }
        }
    }
}
