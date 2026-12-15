import ca.spottedleaf.moonrise.common.util.TickThread;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import it.unimi.dsi.fastutil.longs.Long2ReferenceOpenHashMap;
import java.io.BufferedWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.attribute.EnvironmentAttributeSystem;
import net.minecraft.world.attribute.EnvironmentAttributes;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.material.Fluid;
import net.minecraft.world.level.material.Fluids;
import net.minecraft.world.ticks.LevelChunkTicks;
import net.minecraft.world.ticks.LevelTicks;
import net.minecraft.world.ticks.SavedTick;
import net.minecraft.world.ticks.ScheduledTick;
import net.minecraft.world.ticks.TickPriority;
import static org.mockito.Mockito.*;

/** Use actual Canvas fluid queues, including the Folia onTickAdded hook.
 * Each pair of Y coordinate and fluid identifies a request in the trace. */
public final class FluidOrder {
    private final ServerLevel world = mock(ServerLevel.class);
    private final List<LevelChunkTicks<Fluid>> chunks = new ArrayList<>();
    private final Set<Long> inactive = new HashSet<>();
    private final BufferedWriter out;
    private final ChunkPos origin;
    private LevelTicks<Fluid> ticks;
    private long now, order;

    private FluidOrder(BufferedWriter out, ChunkPos origin) throws IOException {
        this.out = out;
        this.origin = origin;
        out.write("origin " + origin.x() + " " + origin.z() + "\n");
        var region = mock(RegionizedWorldData.class);
        when(world.getCurrentWorldData()).thenReturn(region);
        when(region.getFluidLevelTicks()).thenAnswer(c -> ticks);
        reload();
    }

    private ChunkPos at(int i) {
        return new ChunkPos(origin.x() + i % 5, origin.z() + i / 5);
    }

    private void reload() throws IOException {
        out.write("reload\n");
        ticks = new LevelTicks<>(key -> !inactive.contains(key), world, false);
        for (int i = 0; i < 25; ++i) {
            List<SavedTick<Fluid>> saved = i < chunks.size() ? chunks.get(i).pack(now) : List.of();
            var container = new LevelChunkTicks<>(saved);
            if (i < chunks.size()) chunks.set(i, container);
            else chunks.add(container);
            ticks.addContainer(at(i), container);
            if (!inactive.contains(at(i).pack())) container.unpack(now);
        }
        order = 0;
    }

    private void active(int i, boolean active) throws IOException {
        if (active) {
            inactive.remove(at(i).pack());
            // ServerLevel.startTickingChunk. A later reactivation leaves
            // previously unpacked, overdue entries on their old deadlines.
            chunks.get(i).unpack(now);
        } else inactive.add(at(i).pack());
        out.write("active " + i + " " + active + "\n");
    }

    private void schedule(int i, int id, int delay, int priority) throws IOException {
        Fluid type = switch (id % 4) {
            case 0 -> Fluids.WATER;
            case 1 -> Fluids.FLOWING_WATER;
            case 2 -> Fluids.LAVA;
            default -> Fluids.FLOWING_LAVA;
        };
        schedule(i, id, type, delay, TickPriority.byValue(priority));
    }

    private void schedule(int i, int id, Fluid type, int delay, TickPriority priority) throws IOException {
        var pos = new BlockPos(16 * at(i).x() + 1, id, 16 * at(i).z() + 1);
        out.write("schedule " + i + " " + id + " " + delay + " " + priority.getValue()
            + " " + BuiltInRegistries.FLUID.getKey(type) + "\n");
        ticks.schedule(new ScheduledTick<>(type, pos, now + delay, priority, order++));
    }

    private void advance(int cap) throws IOException {
        var row = new StringBuilder("tick ").append(cap).append('|');
        ticks.tick(++now, cap, (pos, fluid) -> row.append(pos.getY()).append('@')
            .append(BuiltInRegistries.FLUID.getKey(fluid)).append(' '));
        row.append('|');
        for (var chunk : chunks) {
            for (var tick : chunk.pack(now)) {
                row.append(tick.pos().getY()).append('@').append(BuiltInRegistries.FLUID.getKey(tick.type()))
                    .append(':').append(tick.delay())
                    .append(':').append(tick.priority().getValue()).append(' ');
            }
        }
        out.write(row.append('\n').toString());
    }

    private void transfer(int offset) throws IOException {
        var west = new LevelTicks<Fluid>(key -> true, world, false);
        var east = new LevelTicks<Fluid>(key -> true, world, false);
        var children = new Long2ReferenceOpenHashMap<LevelTicks<Fluid>>();
        for (int z = 0; z < 5; ++z) {
            children.put(at(5 * z).pack(), west);
            children.put(at(5 * z + 4).pack(), east);
            for (int x = 1; x < 4; ++x) ticks.removeContainer(at(5 * z + x));
        }
        ticks.split(0, children);
        ticks = new LevelTicks<>(key -> !inactive.contains(key), world, false);
        west.merge(ticks, offset);
        east.merge(ticks, offset);
        now += offset;
        out.write("transfer " + offset + "\n");
    }

    private void run() throws IOException {
        // Reverse registration, tied deadlines and duplicate requests
        // while the original is pending and again after a zero-cap step.
        for (int i = 24; i >= 0; --i) {
            schedule(i, i + 1, 1, i % 3 - 1);
            schedule(i, i + 26, 2, -2);
        }
        advance(7);
        for (int i = 0; i < 12; ++i) schedule(i, i + 26, 3, -3);
        advance(0);
        for (int i = 0; i < 13; ++i) schedule(i, i + 26, 5, 3);
        advance(11);
        advance(65536);

        // Repacking loses the cross-chunk sequence. Equal sub-tick orders
        // expose the nextTickForContainer table and Java heap tie rules.
        for (int i = 0; i < 25; ++i) {
            schedule(i, 51 + i, 1, 0);
            schedule(i, 76 + i, 1, 0);
        }
        reload();
        advance(8);
        advance(15);
        advance(12);
        advance(65536);

        // Vary the head deadline independently of priority. Mix saved and
        // newly scheduled work while repeatedly stopping mid-container.
        for (int i = 0; i < 21; ++i) {
            schedule(i, 101 + i, 1, i % 4);
            schedule(i, 126 + i, i % 3 + 2, -3);
            schedule(i, 151 + i, i % 4 + 1, -1);
        }
        reload();
        advance(2);
        for (int i = 20; i >= 0; --i) schedule(i, 176 + i, 1, -1);
        for (int cap : new int[]{1, 4, 6, 2, 11, 3, 8, 23, 65536}) advance(cap);

        // Both containers stay registered while the ticking predicate
        // excludes them. Delays go negative, including a fresh request.
        // Resume under a cap, then repack a partially drained backlog.
        reload();
        schedule(0, 221, 2, 2);
        schedule(0, 222, 3, -3);
        schedule(0, 223, 3, -3);
        schedule(4, 224, 3, -1);
        schedule(4, 225, 3, 0);
        schedule(4, 226, 6, -1);
        schedule(12, 227, 2, -2);
        advance(65536);
        active(0, false);
        active(4, false);
        advance(65536);
        advance(65536);
        schedule(0, 228, 1, -3);
        advance(65536);
        schedule(12, 229, 1, -1);
        active(0, true);
        active(4, true);
        advance(0);
        advance(2);
        advance(1);
        reload();
        advance(3);
        advance(65536);

        // Move both sides of the view through Folia's split and merge
        // callbacks into a region whose redstone clock is ahead of ours.
        for (int i = 0; i < 10; ++i) {
            int chunk = 5 * (i / 2) + (i % 2) * 4;
            schedule(chunk, 201 + i, 2, 0);
            schedule(chunk, 211 + i, 3, i % 3 - 2);
        }
        reload();
        advance(65536);
        transfer(337);
        advance(7);
        advance(5);
        advance(65536);

        // Reload without starting the two saved containers or an empty
        // third chunk. Pending entries block duplicates, but only requests
        // made after registration count down. Transfer both kinds together.
        schedule(0, 230, 3, 2);
        schedule(4, 231, 1, 0);
        active(0, false);
        active(4, false);
        active(20, false);
        reload();
        advance(65536);
        schedule(0, 230, 1, -3);
        schedule(0, 232, 2, -1);
        schedule(4, 233, 1, -2);
        schedule(20, 234, 2, 0);
        advance(65536);
        transfer(-71);
        advance(65536);
        advance(65536);
        active(0, true);
        active(4, true);
        active(20, true);
        advance(1);
        advance(1);
        advance(65536);

        // Align the actual water and both lava delays. Give source and
        // flowing variants the same position. Their requests coexist, but
        // repeating the exact fluid cannot replace the original priority.
        reload();
        var environment = mock(EnvironmentAttributeSystem.class);
        when(world.environmentAttributes()).thenReturn(environment);
        when(environment.getDimensionValue(EnvironmentAttributes.FAST_LAVA)).thenReturn(false);
        int lava = Fluids.LAVA.getTickDelay(world);
        when(environment.getDimensionValue(EnvironmentAttributes.FAST_LAVA)).thenReturn(true);
        int fast = Fluids.FLOWING_LAVA.getTickDelay(world);
        int water = Fluids.WATER.getTickDelay(world);
        schedule(4, 235, Fluids.LAVA, lava, TickPriority.NORMAL);
        schedule(0, 236, Fluids.FLOWING_LAVA, lava, TickPriority.NORMAL);
        for (int t = 0; t < lava - fast; ++t) advance(65536);
        schedule(20, 237, Fluids.FLOWING_LAVA, fast, TickPriority.NORMAL);
        schedule(4, 235, Fluids.FLOWING_LAVA, fast, TickPriority.NORMAL);
        for (int t = 0; t < fast - water; ++t) advance(65536);
        for (int i : new int[]{0, 4, 24}) {
            schedule(i, 238 + i, Fluids.WATER, water, TickPriority.NORMAL);
            schedule(i, 238 + i, Fluids.FLOWING_WATER, water, TickPriority.NORMAL);
        }
        for (int t = 1; t < water; ++t) advance(65536);
        schedule(24, 262, Fluids.WATER, 1, TickPriority.VERY_HIGH);
        advance(1);
        reload();
        schedule(24, 262, Fluids.WATER, 1, TickPriority.VERY_HIGH);
        schedule(9, 263, Fluids.WATER, 1, TickPriority.HIGH);
        advance(1);
        advance(2);
        advance(65536);
        // Two saved heads tie in one fastutil bucket. Their first
        // activations run in reverse coordinate order. Reentry before
        // the next frame must not change the original registration.
        int other = origin.x() == 0 ? 11 : 9;
        schedule(6, 264, 1, 0);
        schedule(other, 265, 1, 0);
        active(6, false);
        active(other, false);
        reload();
        active(other, true);
        active(other, false);
        active(6, true);
        active(other, true);
        // Suspend both so the zero-cap frame ages their live deadlines
        // without removing and reinserting either key in the table.
        active(6, false);
        active(other, false);
        advance(0);
        active(other, true);
        active(6, true);
        advance(1);
        advance(65536);
        if (ticks.count() != 0) throw new AssertionError("Ticks left behind");
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        try (var out = Files.newBufferedWriter(Path.of(args[0]));
             var threads = mockStatic(TickThread.class)) {
            // The first grid includes the zero key. In the second grid
            // buckets 62, 62 and 63 force a probe across the end of the
            // 64-slot table after the 25th chunk triggers growth.
            new FluidOrder(out, new ChunkPos(0, 0)).run();
            new FluidOrder(out, new ChunkPos(3, -2)).run();
        }
    }
}
