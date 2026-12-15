import ca.spottedleaf.moonrise.common.util.TickThread;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import java.io.IOException;
import java.io.BufferedWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.context.BlockPlaceContext;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.ObserverBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.redstone.CollectingNeighborUpdater;
import net.minecraft.world.level.redstone.NeighborUpdater;
import net.minecraft.world.ticks.LevelChunkTicks;
import net.minecraft.world.ticks.LevelTicks;
import net.minecraft.world.ticks.ScheduledTick;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockRedstoneEvent;
import static org.mockito.Mockito.*;

/** Sparse four-chunk level. Real ObserverBlock, RedstoneLampBlock, collecting
 * updater and LevelTicks. The fixture supplies loaded cells and listener votes. */
public final class ObserverTrace {
    private static final BlockPos AT = new BlockPos(48, 100, 48);
    private final Map<BlockPos, BlockState> cells = new LinkedHashMap<>();
    private final List<LevelChunkTicks<Block>> containers = new ArrayList<>();
    private final List<String> events = new ArrayList<>();
    private final RegionizedWorldData region = mock(RegionizedWorldData.class);
    private final LevelChunk loaded = mock(LevelChunk.class);
    private final RandomSource random = RandomSource.create(709);
    private final BufferedWriter out;
    private final ServerLevel level;
    private final CollectingNeighborUpdater neighbors;
    private LevelTicks<Block> ticks;
    private long now, order;
    private boolean disabled;
    private int veto, proposals;

    private ObserverTrace(BufferedWriter out) {
        this.out = out;
        level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(this::answer));
        neighbors = new CollectingNeighborUpdater(level, 1_000_000);
        when(region.getBlockLevelTicks()).thenAnswer(c -> ticks);
    }

    private Object answer(org.mockito.invocation.InvocationOnMock c) throws Throwable {
        return switch (c.getMethod().getName()) {
            case "getBlockState", "getBlockStateIfLoaded" -> get(c.getArgument(0));
            case "getChunkIfLoaded" -> loaded;
            case "getCurrentWorldData" -> region;
            case "getRandom" -> random;
            case "getBlockTicks" -> ticks;
            case "enabledFeatures" -> FeatureFlags.DEFAULT_FLAGS;
            case "signalsDisabled" -> disabled;
            case "getDirectSignal", "getDirectSignalTo", "getSignal", "hasSignal",
                 "hasNeighborSignal", "getBestNeighborSignal" -> c.callRealMethod();
            case "scheduleTick" -> {
                BlockPos pos = c.getArgument(0);
                Block type = c.getArgument(1);
                ticks.schedule(new ScheduledTick<>(type, pos, now + (int)c.getArgument(2), order++));
                yield null;
            }
            case "neighborShapeChanged" -> {
                neighbors.shapeUpdate(c.getArgument(0), c.getArgument(3), c.getArgument(1),
                    c.getArgument(2), c.getArgument(4), c.getArgument(5));
                yield null;
            }
            case "neighborChanged" -> {
                neighbors.neighborChanged(c.getArgument(0), c.getArgument(1), c.getArgument(2));
                yield null;
            }
            case "updateNeighborsAtExceptFromFacing" -> {
                neighbors.updateNeighborsAtExceptFromFacing(c.getArgument(0), c.getArgument(1),
                    c.getArgument(2), c.getArgument(3));
                yield null;
            }
            case "setBlock" -> {
                BlockPos pos = c.getArgument(0);
                BlockState next = c.getArgument(1);
                int flags = c.getArgument(2);
                BlockState old = cells.put(pos.immutable(), next);
                if (old == next) yield false;
                if (!old.is(next.getBlock())) {
                    old.affectNeighborsAfterRemoval(level, pos, false);
                    next.onPlace(level, pos, old, false);
                }
                if (get(pos) == next) {
                    if ((flags & Block.UPDATE_NEIGHBORS) != 0)
                        neighbors.updateNeighborsAtExceptFromFacing(pos, old.getBlock(), null, null);
                    if ((flags & Block.UPDATE_KNOWN_SHAPE) == 0)
                        next.updateNeighbourShapes(level, pos, flags & ~Block.UPDATE_NEIGHBORS);
                }
                yield true;
            }
            default -> RETURNS_DEFAULTS.answer(c);
        };
    }

    private BlockState get(BlockPos pos) {
        return cells.getOrDefault(pos, Blocks.AIR.defaultBlockState());
    }

    private static String key(BlockPos pos) {
        return pos.getX() + "," + pos.getY() + "," + pos.getZ();
    }

    private BlockRedstoneEvent vote(BlockPos p, int old, int next) {
        ++proposals;
        var event = new BlockRedstoneEvent(null, old, next);
        if (p.equals(AT) && veto == next) event.setNewCurrent(7);
        events.add(key(p) + ":" + old + ":" + next + ":" + event.getNewCurrent());
        return event;
    }

    private void begin(int veto) throws IOException {
        this.veto = veto;
        now = order = 0;
        ticks = new LevelTicks<>(k -> true, level, true);
        containers.clear();
        for (int x = 2; x <= 3; ++x) for (int z = 2; z <= 3; ++z) {
            var queue = new LevelChunkTicks<Block>();
            containers.add(queue);
            ticks.addContainer(new ChunkPos(x,z), queue);
        }
        out.write("case " + veto);
        for (var cell : cells.entrySet())
            out.write(" " + key(cell.getKey()) + ":" + Block.getId(cell.getValue()));
        out.newLine();
    }

    private void frame(String action) throws IOException {
        out.write(action + "|");
        for (var state : cells.values()) out.write(Block.getId(state) + " ");
        out.write("|");
        var pending = containers.stream().flatMap(LevelChunkTicks::getAll)
            .sorted(Comparator.comparingLong(ScheduledTick::subTickOrder)).toList();
        for (var tick : pending) {
            String type = tick.type() == Blocks.OBSERVER ? "observer" : "redstone_lamp";
            out.write(key(tick.pos()) + ":" + type + ":" + (tick.triggerTick() - now) + " ");
        }
        out.write("|" + String.join(" ", events));
        out.newLine();
        events.clear();
    }

    private void advance(int count) throws IOException {
        for (int i = 0; i < count; ++i) {
            ticks.tick(++now, 65_536, (p, block) -> {
                if (get(p).is(block)) get(p).tick(level, p, random);
            });
            frame("tick");
        }
    }

    private void shape(BlockPos pos) throws IOException {
        get(pos).updateNeighbourShapes(level, pos, Block.UPDATE_CLIENTS);
        frame("shape " + key(pos));
    }

    private void edit(BlockState state) throws IOException {
        level.setBlock(AT, state, Block.UPDATE_ALL);
        frame("edit " + Block.getId(state));
    }

    private static BlockState observer(Direction d) {
        return Blocks.OBSERVER.defaultBlockState().setValue(ObserverBlock.FACING, d);
    }

    private void scenarios(Direction d) throws IOException {
        BlockPos input = AT.relative(d);
        Direction front = d.getOpposite();
        for (int mode = 0; mode < 8; ++mode) {
            cells.clear();
            cells.put(AT, observer(d));
            BlockPos lamp = AT.relative(front);
            if (mode == 1) {
                cells.put(lamp, observer(d));
                cells.put(AT.relative(front, 2), observer(d));
                lamp = AT.relative(front, 3);
            } else if (mode == 2) {
                cells.put(lamp, Blocks.STONE.defaultBlockState());
                lamp = AT.relative(front, 2);
            } else if (mode == 7) {
                cells.put(input, observer(front));
            }
            cells.put(lamp, Blocks.REDSTONE_LAMP.defaultBlockState());
            begin(mode == 3 ? 15 : mode == 4 ? 0 : -1);
            for (var side : Direction.values()) if (side != d) shape(AT.relative(side));
            shape(input);
            advance(1);
            shape(input); // Already scheduled.
            advance(1);
            shape(input); // Powered, or vetoed.
            if (mode == 5 || mode == 6) {
                edit(Blocks.AIR.defaultBlockState());
                var powered = observer(d).setValue(ObserverBlock.POWERED, true);
                if (mode == 6) edit(powered); // Old falling edge is still pending.
                advance(3);
                if (mode == 5) edit(powered); // Stale tick drained. onPlace clears POWERED.
            }
            advance(14);
        }
    }

    private void branch() throws IOException {
        cells.clear();
        for (var d : Direction.values()) {
            cells.put(AT.relative(d), observer(d.getOpposite()));
            cells.put(AT.relative(d, 2), Blocks.REDSTONE_LAMP.defaultBlockState());
        }
        begin(-1);
        shape(AT);
        advance(10);
    }

    private void placements() throws IOException {
        var context = mock(BlockPlaceContext.class, withSettings().stubOnly());
        var player = mock(Player.class, withSettings().stubOnly());
        when(context.getPlayer()).thenReturn(player);
        when(context.getNearestLookingDirection()).thenCallRealMethod();
        for (int yaw = -360; yaw <= 360; yaw += 15) {
            when(player.getViewYRot(1F)).thenReturn((float)yaw);
            for (int pitch = -90; pitch <= 90; pitch += 15) {
                when(player.getViewXRot(1F)).thenReturn((float)pitch);
                out.write("place " + yaw + " " + pitch + " "
                    + Block.getId(Blocks.OBSERVER.getStateForPlacement(context)));
                out.newLine();
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        try (var out = Files.newBufferedWriter(Path.of(args[0]))) {
            var trace = new ObserverTrace(out);
            trace.placements();
            try (var threads = mockStatic(TickThread.class, c ->
                     c.getMethod().getName().equals("isTickThreadFor") ? true : RETURNS_DEFAULTS.answer(c));
                 var physics = mockStatic(NeighborUpdater.class, c -> {
                     if (!c.getMethod().getName().equals("executeUpdate")) return c.callRealMethod();
                     BlockState state = c.getArgument(1);
                     state.handleNeighborChanged(c.getArgument(0), c.getArgument(2), c.getArgument(3),
                         c.getArgument(4), c.getArgument(5));
                     return null;
                 });
                 var factory = mockStatic(CraftEventFactory.class, c -> switch (c.getMethod().getName()) {
                     case "callBinaryRedstoneChange" -> c.callRealMethod();
                     case "callRedstoneChange" -> trace.vote(c.getArgument(1), c.getArgument(2), c.getArgument(3));
                     default -> RETURNS_DEFAULTS.answer(c);
                 })) {
                for (boolean disabled : new boolean[]{false, true}) {
                    trace.disabled = disabled;
                    out.write("disabled " + disabled);
                    out.newLine();
                    for (var d : Direction.values()) trace.scenarios(d);
                    trace.branch();
                }
                if (trace.proposals < 200) throw new AssertionError("Missing observer edges");
            }
        }
    }
}
