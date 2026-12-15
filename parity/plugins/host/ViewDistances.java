import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import org.bukkit.Server;
import org.bukkit.entity.Player;

import static java.lang.foreign.ValueLayout.JAVA_INT;
import static org.mockito.Mockito.*;

/** World getters read the loader settings. Player getters use its last applied radii. */
final class ViewDistances {
    private static final int VIEW = 0, SEND = 1, SIMULATION = 2, CLIENT = 3;
    private final MethodHandle world, player, update;

    ViewDistances(SymbolLookup symbols) {
        var linker = Linker.nativeLinker();
        var read = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT);
        world = linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_distance"), read);
        player = linker.downcallHandle(symbols.findOrThrow("rustolia_live_player_distance"), read);
        update = linker.downcallHandle(symbols.findOrThrow("rustolia_live_distance_set"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
    }

    void attach(Server server) {
        // DedicatedServer reports the raw properties, independent of any world override.
        when(server.getViewDistance()).thenAnswer(call -> (int) world.invokeExact(0, 3));
        when(server.getSimulationDistance()).thenAnswer(call -> (int) world.invokeExact(0, 4));
    }

    @SuppressWarnings({"deprecation", "removal"})
    void attach(Player actor, int id) {
        when(actor.getViewDistance()).thenAnswer(call -> read(player, id, VIEW));
        when(actor.getNoTickViewDistance()).thenAnswer(call -> read(player, id, VIEW));
        when(actor.getSendViewDistance()).thenAnswer(call -> read(player, id, SEND));
        when(actor.getSimulationDistance()).thenAnswer(call -> read(player, id, SIMULATION));
        when(actor.getClientViewDistance()).thenAnswer(call -> read(player, id, CLIENT) - 128);
        doAnswer(call -> set(-1, id, VIEW, call.getArgument(0))).when(actor).setViewDistance(anyInt());
        doAnswer(call -> set(-1, id, VIEW, call.getArgument(0))).when(actor).setNoTickViewDistance(anyInt());
        doAnswer(call -> set(-1, id, SEND, call.getArgument(0))).when(actor).setSendViewDistance(anyInt());
        doAnswer(call -> set(-1, id, SIMULATION, call.getArgument(0))).when(actor).setSimulationDistance(anyInt());
    }

    Object invoke(int dimension, String method, Object[] args) throws Throwable {
        return switch (method) {
            case "getViewDistance", "getNoTickViewDistance" -> read(world, dimension, VIEW);
            case "getSendViewDistance" -> read(world, dimension, SEND);
            case "getSimulationDistance" -> read(world, dimension, SIMULATION);
            case "setViewDistance", "setNoTickViewDistance" -> set(dimension, 0, VIEW, (int) args[0]);
            case "setSendViewDistance" -> set(dimension, 0, SEND, (int) args[0]);
            case "setSimulationDistance" -> set(dimension, 0, SIMULATION, (int) args[0]);
            default -> throw new UnsupportedOperationException(method);
        };
    }

    private static int read(MethodHandle getter, int key, int field) throws Throwable {
        int result = (int) getter.invokeExact(key, field);
        if (result < 0) throw new IllegalStateException("Chunk loader unavailable");
        return result;
    }

    private Object set(int dimension, int id, int kind, int distance) throws Throwable {
        if (dimension != -1 && kind != SEND) {
            if (distance < 2 || distance > 32) {
                String label = kind == VIEW ? "View" : "Simulation";
                throw new IllegalArgumentException(label + " distance " + distance + " is out of range of [2, 32]");
            }
        } else if (kind == VIEW) {
            // FeatureHooks converts to Moonrise's internal load radius before validation.
            int load = distance == -1 ? -1 : distance + 1;
            if (load != -1 && (load < 3 || load > 33)) {
                throw new IllegalArgumentException(Integer.toString(load));
            }
            if (load == -1) distance = -1;
        } else if (distance < -1 || distance > 32) {
            throw new IllegalArgumentException(Integer.toString(distance));
        }
        if ((int) update.invokeExact(dimension, id, kind, distance) != 1) {
            throw new IllegalStateException("Chunk loader unavailable");
        }
        return null;
    }
}
