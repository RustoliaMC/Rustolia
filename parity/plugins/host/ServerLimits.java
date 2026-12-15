import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import org.bukkit.Server;
import org.bukkit.craftbukkit.util.CraftSpawnCategory;
import org.bukkit.entity.SpawnCategory;
import static java.lang.foreign.ValueLayout.JAVA_INT;
import static java.lang.foreign.ValueLayout.JAVA_LONG;
import static org.mockito.Mockito.*;

/** Server defaults and world overrides share the actual admission and spawning state. */
final class ServerLimits {
    private final RustScheduler scheduler;
    private final MethodHandle access;

    ServerLimits(RustScheduler scheduler, SymbolLookup symbols) {
        this.scheduler = scheduler;
        access = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_server_limit"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
    }

    private static int code(SpawnCategory category) {
        if (category == null) throw new IllegalArgumentException("SpawnCategory cannot be null");
        if (!CraftSpawnCategory.isValidForLimits(category))
            throw new IllegalArgumentException("SpawnCategory." + category + " does not have a spawn limit.");
        return switch (category) {
            case MONSTER -> 0;
            case ANIMAL -> 1;
            case AXOLOTL -> 2;
            case WATER_UNDERGROUND_CREATURE -> 3;
            case WATER_ANIMAL -> 4;
            case WATER_AMBIENT -> 5;
            case AMBIENT -> 6;
            default -> throw new IllegalArgumentException("Unsupported category " + category);
        };
    }

    private int call(int dimension, int op, int category, int value) throws Throwable {
        long result = (long) access.invokeExact(dimension, op, category, value);
        if (result == Long.MIN_VALUE) throw new IllegalStateException("Server limits unavailable");
        return Math.toIntExact(result);
    }

    @SuppressWarnings({"deprecation", "removal"})
    void attach(Server server) {
        when(server.getMaxPlayers()).thenAnswer(c -> call(-1, 0, 0, 0));
        doAnswer(c -> {
            int count = c.getArgument(0);
            if (count < 0) throw new IllegalArgumentException("maxPlayers must be >= 0");
            call(-1, 1, 0, count);
            return null;
        }).when(server).setMaxPlayers(anyInt());
        when(server.getSpawnLimit(nullable(SpawnCategory.class)))
            .thenAnswer(c -> call(-1, 2, code(c.getArgument(0)), 0));
        when(server.getTicksPerSpawns(nullable(SpawnCategory.class)))
            .thenAnswer(c -> call(-1, 4, code(c.getArgument(0)), 0));
        when(server.getMonsterSpawnLimit()).thenCallRealMethod();
        when(server.getAnimalSpawnLimit()).thenCallRealMethod();
        when(server.getWaterAnimalSpawnLimit()).thenCallRealMethod();
        when(server.getWaterAmbientSpawnLimit()).thenCallRealMethod();
        when(server.getWaterUndergroundCreatureSpawnLimit()).thenCallRealMethod();
        when(server.getAmbientSpawnLimit()).thenCallRealMethod();
        when(server.getTicksPerMonsterSpawns()).thenCallRealMethod();
        when(server.getTicksPerAnimalSpawns()).thenCallRealMethod();
        when(server.getTicksPerWaterSpawns()).thenCallRealMethod();
        when(server.getTicksPerWaterAmbientSpawns()).thenCallRealMethod();
        when(server.getTicksPerWaterUndergroundCreatureSpawns()).thenCallRealMethod();
        when(server.getTicksPerAmbientSpawns()).thenCallRealMethod();
    }

    Object invoke(int dimension, String method, Object[] args) throws Throwable {
        boolean edit = method.startsWith("set");
        if (edit && !scheduler.isGlobal())
            throw new IllegalStateException("Cannot modify server settings off of the global region");
        int category = code((SpawnCategory) args[0]);
        return switch (method) {
            case "getSpawnLimit" -> call(dimension, 2, category, 0);
            case "getTicksPerSpawns" -> (long) call(dimension, 4, category, 0);
            case "setSpawnLimit", "setTicksPerSpawns" -> {
                call(dimension, method.equals("setSpawnLimit") ? 3 : 5, category, (int) args[1]);
                yield null;
            }
            default -> throw new UnsupportedOperationException(method);
        };
    }
}
