import io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent;
import io.papermc.paper.event.world.border.WorldBorderBoundsChangeFinishEvent;
import io.papermc.paper.event.world.border.WorldBorderCenterChangeEvent;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemoryLayout;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SegmentAllocator;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.nio.ByteBuffer;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.WorldBorder;
import static java.lang.foreign.ValueLayout.*;

/** A mounted border has one identity. Commands and API edits use the same
 * event path. Interpolation, collision, packets and saving stay in Rust. */
final class LiveWorldBorder implements WorldBorder {
    private final World world;
    private final int dimension;
    private final MethodHandle read, write;

    LiveWorldBorder(SymbolLookup symbols, World world, int dimension) {
        this.world = world;
        this.dimension = dimension;
        var linker = Linker.nativeLinker();
        var layout = MemoryLayout.structLayout(JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE,
            JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT);
        read = linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_border"), FunctionDescriptor.of(layout, JAVA_INT));
        write = linker.downcallHandle(symbols.findOrThrow("rustolia_live_set_world_border"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_LONG));
    }

    private record Snapshot(double x, double z, double size, double damage, double buffer,
                            int warning, int distance, int limit) {}
    private record Move(double size, long ticks, boolean timed) {}

    private Snapshot snapshot() {
        try (var arena = Arena.ofConfined()) {
            var data = (MemorySegment) read.invokeExact((SegmentAllocator) arena, dimension);
            if (data.get(JAVA_INT, 52) != 1) throw new IllegalStateException("World border unavailable");
            return new Snapshot(data.get(JAVA_DOUBLE, 0), data.get(JAVA_DOUBLE, 8), data.get(JAVA_DOUBLE, 16),
                data.get(JAVA_DOUBLE, 24), data.get(JAVA_DOUBLE, 32), data.get(JAVA_INT, 40),
                data.get(JAVA_INT, 44), data.get(JAVA_INT, 48));
        } catch (RuntimeException | Error failure) {
            throw failure;
        } catch (Throwable failure) {
            throw new IllegalStateException(failure);
        }
    }

    private static void requireOwner() {
        if (!Bukkit.isGlobalTickThread()) throw new IllegalStateException("World border edits require the global region");
    }

    private void commit(int field, double a, double b, long value) {
        requireOwner();
        try {
            if ((int) write.invokeExact(dimension, field, a, b, value) != 1)
                throw new IllegalStateException("World border edit rejected");
        } catch (RuntimeException | Error failure) {
            throw failure;
        } catch (Throwable failure) {
            throw new IllegalStateException(failure);
        }
    }

    @Override public World getWorld() { return world; }
    @Override public double getMaxSize() { return net.minecraft.world.level.border.WorldBorder.MAX_SIZE; }
    @Override public double getMaxCenterCoordinate() { return net.minecraft.world.level.border.WorldBorder.MAX_CENTER_COORDINATE; }
    @Override public double getDamageBuffer() { return snapshot().buffer(); }
    @Override public double getDamageAmount() { return snapshot().damage(); }
    @Override public double getSize() { return snapshot().size(); }
    @Override public int getWarningDistance() { return snapshot().distance(); }
    @Override public int getWarningTimeTicks() { return snapshot().warning(); }
    @Override public void setDamageAmount(double damage) { commit(3, damage, 0, 0); }
    @Override public void setDamageBuffer(double blocks) { commit(4, blocks, 0, 0); }
    @Override public void setWarningDistance(int distance) { commit(6, 0, 0, distance); }
    @Override public void setWarningTimeTicks(int ticks) {
        if (ticks < 0) throw new IllegalArgumentException("Negative warning time");
        commit(5, 0, 0, ticks);
    }

    @Override public void reset() {
        var settings = net.minecraft.world.level.border.WorldBorder.Settings.DEFAULT;
        setCenter(settings.centerX(), settings.centerZ());
        setDamageAmount(settings.damagePerBlock());
        setDamageBuffer(settings.safeZone());
        setWarningDistance(settings.warningBlocks());
        setWarningTimeTicks(settings.warningTime());
        setSize(settings.size());
    }

    @Override public boolean isInside(Location at) {
        if (at == null) throw new IllegalArgumentException("location cannot be null");
        if (at.getWorld() != world) return false;
        var state = snapshot();
        double half = state.size() / 2;
        int limit = state.limit();
        int x = at.getBlockX(), z = at.getBlockZ();
        return x >= Math.max(-limit, state.x() - half) && x < Math.min(limit, state.x() + half)
            && z >= Math.max(-limit, state.z() - half) && z < Math.min(limit, state.z() + half);
    }

    @Override public Location getCenter() {
        var state = snapshot();
        return new Location(world, state.x(), 0, state.z());
    }

    @Override public void setCenter(Location at) { setCenter(at.getX(), at.getZ()); }

    @Override public void setCenter(double x, double z) {
        if (!(Math.abs(x) <= getMaxCenterCoordinate() && Math.abs(z) <= getMaxCenterCoordinate()))
            throw new IllegalArgumentException("Invalid world border center");
        requireOwner();
        var approved = center(getCenter(), x, z);
        if (approved != null) commit(0, approved.getX(), approved.getZ(), 0);
    }

    private Location center(Location old, double x, double z) {
        var event = new WorldBorderCenterChangeEvent(world, this, old, new Location(world, x, 0, z));
        if (!event.callEvent()) return null;
        var result = event.getNewCenter();
        return Math.abs(result.getX()) <= getMaxCenterCoordinate() && Math.abs(result.getZ()) <= getMaxCenterCoordinate()
            ? result : null;
    }

    @Override public void setSize(double size) { changeSize(size, 0); }

    @Override public void changeSize(double size, long ticks) {
        if (!(size >= 1 && size <= getMaxSize())) throw new IllegalArgumentException("Invalid world border size");
        if (ticks < 0 || ticks > Integer.MAX_VALUE) throw new IllegalArgumentException("Invalid world border duration");
        requireOwner();
        double from = getSize();
        var edit = bounds(from, size, ticks);
        if (edit != null) commit(edit.timed() ? 2 : 1, from, edit.size(), edit.ticks());
    }

    private Move bounds(double from, double to, long ticks) {
        boolean timed = ticks > 0;
        var type = timed && from != to ? WorldBorderBoundsChangeEvent.Type.STARTED_MOVE
            : WorldBorderBoundsChangeEvent.Type.INSTANT_MOVE;
        var event = new WorldBorderBoundsChangeEvent(world, this, type, from, to, ticks);
        if (!event.callEvent()) return null;
        // setSize delegates to lerpSizeBetween when an instant event becomes
        // timed. The latter raises a second editable and cancellable event.
        if (!timed && event.getType() == WorldBorderBoundsChangeEvent.Type.STARTED_MOVE && event.getDurationTicks() > 0) {
            timed = true;
            type = from == event.getNewSize() ? WorldBorderBoundsChangeEvent.Type.INSTANT_MOVE
                : WorldBorderBoundsChangeEvent.Type.STARTED_MOVE;
            event = new WorldBorderBoundsChangeEvent(world, this, type, from, event.getNewSize(), event.getDurationTicks());
            if (!event.callEvent()) return null;
        }
        double size = event.getNewSize();
        return size >= 1 && size <= getMaxSize() ? new Move(size, event.getDurationTicks(), timed) : null;
    }

    static String dispatch(LiveHost host, byte[] data, int length) {
        var input = ByteBuffer.wrap(data, 0, length);
        var level = host.worlds.level(input.get());
        if (level == null) return "cancel";
        var border = level.border;
        int action = input.get();
        if (action == 0 && length == 34) {
            var old = new Location(level.world, input.getDouble(), 0, input.getDouble());
            var center = border.center(old, input.getDouble(), input.getDouble());
            return center == null ? "cancel" : "center " + center.getX() + " " + center.getZ();
        }
        if (length != 26) return "cancel";
        double from = input.getDouble(), to = input.getDouble();
        long ticks = input.getLong();
        if (action == 2) {
            new WorldBorderBoundsChangeFinishEvent(level.world, border, from, to, ticks).callEvent();
            return "allow";
        }
        if (action != 1) return "cancel";
        var move = border.bounds(from, to, ticks);
        return move == null ? "cancel" : "bounds " + move.size() + " " + move.ticks() + " " + move.timed();
    }
}
