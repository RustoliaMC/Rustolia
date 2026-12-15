import io.papermc.paper.entity.TeleportFlag;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicLong;
import org.bukkit.Location;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerTeleportEvent.TeleportCause;
import static java.lang.foreign.ValueLayout.*;
import static org.mockito.Mockito.*;

/** CraftEntity.teleportAsync queues the owner work without blocking the
 * requesting thread. As in the Folia implementation, flags do not affect
 * the underlying transfer and the velocity is reset on success. */
final class PlayerTeleports {
    private record Request(Player player, CompletableFuture<Boolean> result) {}
    private static final ThreadLocal<Boolean> completing = new ThreadLocal<>();
    private final ConcurrentHashMap<Long, Request> pending = new ConcurrentHashMap<>();
    private final AtomicLong tickets = new AtomicLong();
    private final LiveHost host;
    private final MethodHandle enqueue;
    private final MemorySegment callback;
    private volatile boolean closed;

    PlayerTeleports(LiveHost host, SymbolLookup symbols, Arena arena) throws ReflectiveOperationException {
        this.host = host;
        var linker = Linker.nativeLinker();
        enqueue = linker.downcallHandle(symbols.findOrThrow("rustolia_live_player_teleport"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE,
                JAVA_FLOAT, JAVA_FLOAT, JAVA_INT, JAVA_LONG, ADDRESS));
        var signature = FunctionDescriptor.ofVoid(JAVA_LONG, JAVA_INT);
        callback = linker.upcallStub(MethodHandles.lookup().findVirtual(PlayerTeleports.class,
            "complete", signature.toMethodType()).bindTo(this), signature, arena);
    }

    static boolean completing() {
        return completing.get() != null;
    }

    private void complete(long token, int success) {
        // Never let an exception escape a native upcall, even if a listener
        // attached a continuation which schedules a second transfer.
        var request = pending.remove(token);
        if (request == null) return;
        boolean nested = completing();
        try {
            boolean placed = success == 1 && !closed && host.ownsEntity(request.player());
            if (placed) completing.set(true);
            else completing.remove();
            request.result().complete(placed);
        } catch (Throwable failure) {
            request.result().completeExceptionally(failure);
        } finally {
            if (nested) completing.set(true);
            else completing.remove();
        }
    }

    private CompletableFuture<Boolean> schedule(Player player, int id, Location location, TeleportCause cause) {
        if (location == null) throw new IllegalArgumentException("location cannot be null");
        Location to = location.clone();
        if (to.getWorld() == null) throw new IllegalArgumentException("Target world cannot be null");
        to.checkFinite();
        var result = new CompletableFuture<Boolean>();
        long token = tickets.incrementAndGet();
        if (closed || !player.isOnline()) return CompletableFuture.completedFuture(false);
        pending.put(token, new Request(player, result));
        try {
            if (closed) {
                complete(token, 0);
                return result;
            }
            int index = host.worlds.index(to.getWorld());
            int reason = (cause == null ? TeleportCause.UNKNOWN : cause).ordinal();
            int status = (int) enqueue.invokeExact(id, index, to.getX(), to.getY(), to.getZ(),
                to.getYaw(), to.getPitch(), reason, token, callback);
            if (status != 1) complete(token, 0);
        } catch (Throwable failure) {
            if (pending.remove(token) != null) result.completeExceptionally(failure);
        }
        return result;
    }

    void attach(Player actor, int id) {
        org.mockito.stubbing.Answer<Boolean> synchronous = call -> {
            var target = call.getArgument(0);
            if (target == null) throw new IllegalArgumentException("location cannot be null");
            var at = target instanceof Location location ? location : ((org.bukkit.entity.Entity) target).getLocation();
            if (at.getWorld() == null) throw new IllegalArgumentException("Target world cannot be null");
            at.checkFinite();
            throw new UnsupportedOperationException("Use teleportAsync for region-threaded worlds");
        };
        doAnswer(synchronous).when(actor).teleport(nullable(Location.class));
        doAnswer(synchronous).when(actor).teleport(nullable(Location.class), nullable(TeleportCause.class));
        doAnswer(synchronous).when(actor).teleport(nullable(Location.class), any(TeleportFlag[].class));
        doAnswer(synchronous).when(actor).teleport(nullable(Location.class), nullable(TeleportCause.class), any(TeleportFlag[].class));
        doAnswer(synchronous).when(actor).teleport(nullable(org.bukkit.entity.Entity.class));
        doAnswer(synchronous).when(actor).teleport(nullable(org.bukkit.entity.Entity.class), nullable(TeleportCause.class));
        when(actor.teleportAsync(nullable(Location.class)))
            .thenAnswer(c -> schedule(actor, id, c.getArgument(0), TeleportCause.PLUGIN));
        when(actor.teleportAsync(nullable(Location.class), nullable(TeleportCause.class)))
            .thenAnswer(c -> schedule(actor, id, c.getArgument(0), c.getArgument(1)));
        when(actor.teleportAsync(nullable(Location.class), any(TeleportFlag[].class)))
            .thenAnswer(c -> schedule(actor, id, c.getArgument(0), TeleportCause.PLUGIN));
        when(actor.teleportAsync(nullable(Location.class), nullable(TeleportCause.class), any(TeleportFlag[].class)))
            .thenAnswer(c -> schedule(actor, id, c.getArgument(0), c.getArgument(1)));
    }

    void close() {
        closed = true;
        pending.forEach((token, request) -> complete(token, 0));
    }
}
