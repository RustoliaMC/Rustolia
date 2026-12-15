import ca.spottedleaf.moonrise.common.util.TickThread;
import io.papermc.paper.configuration.WorldConfiguration;
import java.io.BufferedWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.attribute.EnvironmentAttributeSystem;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.FrostedIceBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.redstone.CollectingNeighborUpdater;
import net.minecraft.world.level.redstone.NeighborUpdater;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.BlockFadeEvent;
import static org.mockito.Mockito.*;

/** Pinned FrostedIceBlock and the collecting neighbor stack in a sparse
 * Overworld. Record all scheduling attempts before queue deduplication. */
public final class FrostTrace {
    private static final BlockPos AT = new BlockPos(47, 70, 47);
    private final Map<BlockPos, BlockState> cells = new LinkedHashMap<>();
    private final List<String> edits = new ArrayList<>(), delays = new ArrayList<>(), fades = new ArrayList<>();
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final CollectingNeighborUpdater updates = new CollectingNeighborUpdater(level, 10000);
    private final RandomSource random = RandomSource.create(0);
    private int light, cancel;

    private FrostTrace() {
        var paper = mock(WorldConfiguration.class);
        paper.environment = paper.new Environment();
        var ice = paper.environment.frostedIce = paper.environment.new FrostedIce();
        ice.delay = ice.new Delay();
        when(level.paperConfig()).thenReturn(paper);
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        when(level.environmentAttributes()).thenReturn(EnvironmentAttributeSystem.builder().build());
        when(level.dimension()).thenReturn(Level.OVERWORLD);
        when(level.getRandom()).thenReturn(random);
        when(level.getMaxLocalRawBrightness(AT)).thenAnswer(call -> light);
        when(level.getBlockState(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)));
        when(level.getBlockStateIfLoaded(any(BlockPos.class))).thenAnswer(call -> read(call.getArgument(0)));
        when(level.setBlockAndUpdate(any(BlockPos.class), any(BlockState.class))).thenCallRealMethod();
        when(level.setBlock(any(BlockPos.class), any(BlockState.class), anyInt())).thenAnswer(call -> {
            BlockPos pos = call.<BlockPos>getArgument(0).immutable();
            BlockState next = call.getArgument(1);
            int flags = call.getArgument(2);
            var old = cells.put(pos, next);
            if (old == next) return false;
            edits.add(entry(pos, next));
            // LevelChunk.setBlockState runs onPlace on same-block age changes.
            if (next.is(Blocks.FROSTED_ICE)) next.onPlace(level, pos, old, false);
            if ((flags & Block.UPDATE_NEIGHBORS) != 0)
                updates.updateNeighborsAtExceptFromFacing(pos, old.getBlock(), null, null);
            return true;
        });
        doAnswer(call -> {
            BlockPos pos = call.getArgument(0);
            delays.add(pos.asLong() + " " + call.<Integer>getArgument(2));
            return null;
        }).when(level).scheduleTick(any(BlockPos.class), eq(Blocks.FROSTED_ICE), anyInt());
    }

    private BlockState read(BlockPos pos) {
        return cells.getOrDefault(pos, Blocks.AIR.defaultBlockState());
    }

    private static BlockState ice(int age) {
        return Blocks.FROSTED_ICE.defaultBlockState().setValue(FrostedIceBlock.AGE, age);
    }

    private static String entry(BlockPos pos, BlockState state) {
        return pos.asLong() + " " + Block.getId(state);
    }

    private void run(BufferedWriter out, String mode, int seed, int brightness, int veto) throws Exception {
        light = brightness;
        cancel = veto;
        random.setSeed(seed);
        edits.clear();
        delays.clear();
        fades.clear();
        var line = new StringBuilder(mode + " " + seed + " " + light + " " + cancel + " " + cells.size());
        cells.forEach((pos, state) -> line.append(' ').append(entry(pos, state)));
        switch (mode) {
            case "place" -> ice(0).onPlace(level, AT, Blocks.WATER.defaultBlockState(), false);
            case "tick" -> read(AT).tick(level, AT, random);
            case "remove" -> updates.updateNeighborsAtExceptFromFacing(AT, Blocks.FROSTED_ICE, null, null);
            default -> throw new AssertionError(mode);
        }
        for (var part : List.of(fades, edits, delays)) {
            line.append(' ').append(part.size());
            for (String pair : part) line.append(' ').append(pair);
        }
        out.write(line.append(' ').append(random.nextLong()).toString());
        out.newLine();
        cells.clear();
    }

    private void cases(BufferedWriter out) throws Exception {
        for (int seed = 0; seed < 128; seed++) run(out, "place", seed, 0, 0);
        for (int age = 0; age <= 3; age++) {
            int threshold = 11 - age - ice(age).getLightDampening();
            for (int count = 0; count <= 6; count++) {
                for (int b : new int[]{threshold, threshold + 1, 15}) {
                    for (int seed : new int[]{0, 2}) {
                        cells.put(AT, ice(age));
                        for (int i = 0; i < count; i++) cells.put(AT.relative(Direction.values()[i]), ice(i % 3));
                        run(out, "tick", seed, b, 0);
                    }
                }
            }
        }
        // A thin strip collapses depth first. An intact ring and lattice
        // retain enough support for Direction.values() to age the neighbors.
        for (String mode : List.of("tick", "remove")) {
            for (int layout = 0; layout < 4; layout++) {
                for (int veto = 0; veto <= 2; veto++) {
                    if (layout == 0) {
                        for (int x = -4; x <= 4; x++) cells.put(AT.offset(x, 0, 0), ice(1));
                    } else {
                        int h = layout == 1 ? 0 : 1;
                        for (int y = -h; y <= h; y++)
                            for (int z = -1; z <= 1; z++)
                                for (int x = -1; x <= 1; x++)
                                    cells.put(AT.offset(x, y, z), ice(layout == 3 ? 3 : 1));
                    }
                    if (mode.equals("remove")) cells.remove(AT);
                    else cells.put(AT, ice(3));
                    run(out, mode, 0, 15, veto);
                }
            }
        }
        cells.put(AT, ice(2));
        run(out, "tick", 0, 15, 1);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        var trace = new FrostTrace();
        var fade = mock(BlockFadeEvent.class);
        when(fade.isCancelled()).thenAnswer(call -> trace.cancel == trace.fades.size());
        try (var out = Files.newBufferedWriter(Path.of(args[0]));
             var threads = mockStatic(TickThread.class, call ->
                 call.getMethod().getName().equals("isTickThreadFor") ? true : RETURNS_DEFAULTS.answer(call));
             var physics = mockStatic(NeighborUpdater.class, call -> {
                 // Pass through BlockPhysicsEvent without cancellation.
                 if (!call.getMethod().getName().equals("executeUpdate")) return call.callRealMethod();
                 BlockState state = call.getArgument(1);
                 state.handleNeighborChanged(call.getArgument(0), call.getArgument(2),
                     call.getArgument(3), call.getArgument(4), call.getArgument(5));
                 return null;
             });
             var events = mockStatic(CraftEventFactory.class, call -> {
                 if (!call.getMethod().getName().equals("callBlockFadeEvent")) throw new AssertionError(call.getMethod());
                 trace.fades.add(entry(call.getArgument(1), call.getArgument(2)));
                 return fade;
             })) {
            trace.cases(out);
        }
    }
}
