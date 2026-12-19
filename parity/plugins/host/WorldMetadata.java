import com.google.common.base.Preconditions;
import io.papermc.paper.world.PaperWorldClock;
import io.papermc.paper.world.WorldClock;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemoryLayout;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SegmentAllocator;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import net.minecraft.core.registries.Registries;
import net.minecraft.world.clock.WorldClocks;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.SpawnCategory;
import org.bukkit.event.weather.ThunderChangeEvent;
import org.bukkit.event.weather.WeatherChangeEvent;
import org.bukkit.event.world.ClockTimeSkipEvent;
import org.bukkit.event.world.SpawnChangeEvent;
import org.bukkit.event.world.TimeSkipEvent;
import static java.lang.foreign.ValueLayout.*;

/** The live clock manager and the local level data have distinct lifetimes.
 * No native lock is held while a plugin handles a time skip. */
final class WorldMetadata {
    private final MethodHandle metadata, setSpawn, clock, weather;

    WorldMetadata(SymbolLookup symbols) {
        var linker = Linker.nativeLinker();
        var layout = MemoryLayout.structLayout(JAVA_LONG, JAVA_LONG, JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_INT,
            JAVA_FLOAT, JAVA_FLOAT, JAVA_INT);
        metadata = linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_metadata"),
            FunctionDescriptor.of(layout, JAVA_INT));
        var spawnLayout = MemoryLayout.structLayout(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_FLOAT, JAVA_FLOAT, JAVA_INT);
        setSpawn = linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_set_spawn"),
            FunctionDescriptor.of(spawnLayout, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_FLOAT, JAVA_FLOAT));
        weather = linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_weather"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_INT));
        clock = linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_clock"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_LONG));
    }

    static final class Settings {
        volatile Boolean monsters;
        volatile Boolean animals;
        volatile boolean hardcore;
        volatile boolean keepSpawnInMemory;

        private final Map<SpawnCategory, Integer> limits = new ConcurrentHashMap<>();
        private final Map<SpawnCategory, Integer> intervals = new ConcurrentHashMap<>();

        Object spawn(String method, SpawnCategory category, int value) {
            Preconditions.checkArgument(category != null, "SpawnCategory cannot be null");
            int defaultLimit = switch (category) {
                case MONSTER -> 70;
                case ANIMAL -> 10;
                case AMBIENT -> 15;
                case WATER_ANIMAL, WATER_UNDERGROUND_CREATURE, AXOLOTL -> 5;
                case WATER_AMBIENT -> 20;
                default -> throw new IllegalArgumentException("No spawn limit for " + category);
            };
            return switch (method) {
                case "getSpawnLimit" -> limits.getOrDefault(category, defaultLimit);
                case "getTicksPerSpawns" -> (long) intervals.getOrDefault(category,
                    category == SpawnCategory.ANIMAL ? 400 : 1);
                case "setSpawnLimit", "setTicksPerSpawns" -> {
                    var overrides = method.equals("setSpawnLimit") ? limits : intervals;
                    if (value < 0) overrides.remove(category);
                    else overrides.put(category, value);
                    yield null;
                }
                default -> throw new IllegalArgumentException(method);
            };
        }
    }

    private record Level(long seed, UUID uid, Location spawn, int flags) {}

    private static Location spawnLocation(World world, MemorySegment data, long offset) {
        return new Location(world, data.get(JAVA_INT, offset), data.get(JAVA_INT, offset + 4),
            data.get(JAVA_INT, offset + 8), data.get(JAVA_FLOAT, offset + 12), data.get(JAVA_FLOAT, offset + 16));
    }

    private Level read(World world, int index) throws Throwable {
        try (var arena = Arena.ofConfined()) {
            var data = (MemorySegment) metadata.invokeExact((SegmentAllocator) arena, index);
            int flags = data.get(JAVA_INT, 44);
            if ((flags & 1) == 0) throw new IllegalStateException("Level data unavailable");
            var uid = (flags & 4) == 0 ? null : new UUID(data.get(JAVA_LONG, 8), data.get(JAVA_LONG, 16));
            return new Level(data.get(JAVA_LONG, 0), uid, spawnLocation(world, data, 24), flags);
        }
    }

    UUID uid(World world, int index) throws Throwable {
        return read(world, index).uid();
    }

    private boolean setSpawnLocation(World world, int index, Object[] args) throws Throwable {
        if (args.length == 1) {
            var location = (Location) args[0];
            Preconditions.checkArgument(location != null, "location");
            if (!world.equals(location.getWorld())) return false;
            return setSpawnLocation(world, index, location.getBlockX(), location.getBlockY(), location.getBlockZ(),
                location.getYaw(), location.getPitch());
        }
        return setSpawnLocation(world, index, (int) args[0], (int) args[1], (int) args[2],
            args.length == 4 ? (float) args[3] : 0.0f, 0.0f);
    }

    private boolean setSpawnLocation(World world, int index, int x, int y, int z, float yaw, float pitch) throws Throwable {
        if (!Bukkit.isGlobalTickThread()) throw new IllegalStateException("World spawn changes require the global region");
        Location previous;
        try (var arena = Arena.ofConfined()) {
            var data = (MemorySegment) setSpawn.invokeExact((SegmentAllocator) arena, index, x, y, z, yaw, pitch);
            if (data.get(JAVA_INT, 20) == 0) return false;
            previous = spawnLocation(world, data, 0);
        }
        new SpawnChangeEvent(world, previous).callEvent();
        return true;
    }

    static String changeWeather(LiveHost host, byte[] data) {
        var level = host.worlds.level(data[0]);
        if (level == null || data[2] < 0 || data[2] > 1 || data[3] < 0 || data[3] > 1) return "cancel";
        var cause = switch (data[1]) {
            case 0 -> WeatherChangeEvent.Cause.NATURAL;
            case 1 -> WeatherChangeEvent.Cause.COMMAND;
            case 2 -> WeatherChangeEvent.Cause.SLEEP;
            default -> throw new IllegalArgumentException("Invalid weather cause");
        };
        return changeWeather(level.world, data[2] != 0, data[3] != 0, cause) ? "allow" : "cancel";
    }

    private static boolean changeWeather(World world, boolean thunder, boolean enabled, WeatherChangeEvent.Cause cause) {
        if (thunder) return new ThunderChangeEvent(world, enabled, ThunderChangeEvent.Cause.valueOf(cause.name())).callEvent();
        return new WeatherChangeEvent(world, enabled, cause).callEvent();
    }

    private int weather(int dimension, int field, int value) throws Throwable {
        long response = (long) weather.invokeExact(dimension, field, value);
        if (response == Long.MIN_VALUE) throw new IllegalStateException("World weather unavailable");
        return (int) response;
    }

    Object weather(World world, int dimension, String method, Object[] args) throws Throwable {
        switch (method) {
            case "isDayTime" -> { return weather(dimension, 4, 0) != 0; }
            case "hasStorm" -> { return (weather(dimension, 0, 0) & 1) != 0; }
            case "isThundering" -> { return (weather(dimension, 0, 0) & 2) != 0; }
            case "isClearWeather" -> { return weather(dimension, 0, 0) == 0; }
            case "getWeatherDuration" -> { return weather(dimension, 1, 0); }
            case "getThunderDuration" -> { return weather(dimension, 2, 0); }
            case "getClearWeatherDuration" -> { return weather(dimension, 3, 0); }
        }
        if (!Bukkit.isGlobalTickThread()) throw new IllegalStateException("World weather changes require the global region");
        switch (method) {
            case "setWeatherDuration" -> weather(dimension, 7, (int) args[0]);
            case "setThunderDuration" -> weather(dimension, 8, (int) args[0]);
            case "setClearWeatherDuration" -> weather(dimension, 9, (int) args[0]);
            case "setStorm", "setThundering" -> {
                boolean thunder = method.equals("setThundering");
                boolean enabled = (boolean) args[0];
                boolean current = (weather(dimension, 0, 0) & (thunder ? 2 : 1)) != 0;
                boolean allow = current == enabled || changeWeather(world, thunder, enabled, WeatherChangeEvent.Cause.PLUGIN);
                // CraftWorld resets the duration and clear timer even on veto.
                weather(dimension, thunder ? 6 : 5, allow ? (enabled ? 1 : 0) : -1);
            }
            default -> throw new UnsupportedOperationException(method);
        }
        return null;
    }

    private static WorldClock clockFor(int dimension) {
        if (dimension == 1) return null;
        return PaperWorldClock.minecraftHolderToBukkit(CraftRegistry.getMinecraftRegistry(Registries.WORLD_CLOCK)
            .getOrThrow(dimension == 2 ? WorldClocks.THE_END : WorldClocks.OVERWORLD));
    }

    private long invoke(int index, int key, int operation, long before, long value) throws Throwable {
        long result = (long) clock.invokeExact(index, key, operation, before, value);
        if (result == Long.MIN_VALUE) throw new IllegalStateException("World clock unavailable");
        return result;
    }

    private static int key(WorldClock clock) {
        if (clock == null) throw new IllegalArgumentException("Clock cannot be null");
        var holder = PaperWorldClock.bukkitToMinecraftHolder(clock);
        if (holder.is(WorldClocks.OVERWORLD)) return 0;
        if (holder.is(WorldClocks.THE_END)) return 2;
        throw new IllegalArgumentException("Unknown world clock");
    }

    Object call(World world, int index, String method, Object[] args) throws Throwable {
        switch (method) {
            case "getUID" -> {
                var uid = uid(world, index);
                if (uid == null) throw new UnsupportedOperationException("World has no saved Paper UUID");
                return uid;
            }
            case "getSeed" -> {
                var level = read(world, index);
                if ((level.flags() & 2) == 0) throw new UnsupportedOperationException("World has no saved seed");
                return level.seed();
            }
            case "getSpawnLocation" -> { return read(world, index).spawn(); }
            case "setSpawnLocation" -> { return setSpawnLocation(world, index, args); }
            case "getDefaultClock" -> { return clockFor(index); }
            case "getGameTime" -> { return invoke(index, 0, 0, 0, 0); }
            case "getTime", "getFullTime" -> {
                int target = args == null ? index : key((WorldClock) args[0]);
                long current = target == 1 ? 0 : invoke(index, target, 1, 0, 0);
                return method.equals("getTime") ? Math.floorMod(current, 24_000L) : current;
            }
            case "isClockPaused" -> { return invoke(index, key((WorldClock) args[0]), 2, 0, 0) != 0; }
            case "getClockRate" -> { return Float.intBitsToFloat((int) invoke(index, key((WorldClock) args[0]), 3, 0, 0)); }
        }
        if (!Bukkit.isGlobalTickThread()) throw new IllegalStateException("World time changes require the global region");
        if (method.equals("setClockRate")) {
            int target = key((WorldClock) args[0]);
            float rate = (float) args[1];
            if (!Float.isFinite(rate) || rate <= 0) throw new IllegalArgumentException("Invalid clock rate " + rate);
            invoke(index, target, 6, 0, Float.floatToIntBits(rate));
            return null;
        }
        if (method.equals("setClockPaused")) {
            invoke(index, key((WorldClock) args[0]), 5, 0, (boolean) args[1] ? 1 : 0);
            return null;
        }
        int target = args.length == 1 ? index : key((WorldClock) args[0]);
        if (target == 1) throw new IllegalArgumentException("No default clock in this dimension");
        long current = invoke(index, target, 1, 0, 0);
        long ticks = (long) args[args.length - 1];
        if (method.equals("setTime")) ticks = current + Math.floorMod(ticks - current, 24_000L);
        if (ticks < 0) throw new IllegalArgumentException("Negative world time " + ticks);
        var type = clockFor(target);
        var reason = ClockTimeSkipEvent.SkipReason.CUSTOM;
        var event = (read(world, index).flags() & 8) != 0
            ? new ClockTimeSkipEvent(type, reason, ticks - current)
            : new TimeSkipEvent(world, type, reason, ticks - current);
        if (event.callEvent()) invoke(index, target, 4, current, event.getSkipAmount());
        return null;
    }
}
