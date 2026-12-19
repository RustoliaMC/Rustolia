import java.lang.reflect.Field;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.HashSet;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.OfflinePlayer;
import org.bukkit.entity.Player;
import org.bukkit.craftbukkit.entity.CraftHumanEntity;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.permissions.PermissibleBase;

import static java.lang.foreign.ValueLayout.*;
import static org.mockito.Mockito.*;

/** CraftPlayer's permission parent reads the same ServerOpList as the
 * login gate and native commands. Never infer membership from the level. */
final class PlayerOperators {
    private record Batch(int id, boolean op) {}
    private final ThreadLocal<Batch> batch = new ThreadLocal<>();
    private final LiveHost host;
    private final MethodHandle operator, list;
    private static final Field PERM = permissionField();
    private final ConcurrentHashMap<Integer, PermissionState> permissions = new ConcurrentHashMap<>();

    PlayerOperators(LiveHost host, SymbolLookup symbols) {
        this.host = host;
        var linker = Linker.nativeLinker();
        operator = linker.downcallHandle(symbols.findOrThrow("rustolia_live_operator"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_LONG, JAVA_INT));
        list = linker.downcallHandle(symbols.findOrThrow("rustolia_live_operators"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT));
    }

    void begin(Player player) {
        batch.set(new Batch(player.getEntityId(), player.isOp()));
    }

    void end() {
        batch.remove();
    }

    private boolean access(int id, UUID uuid, int action) {
        var active = batch.get();
        if (action == -1 && active != null && active.id == id) return active.op;
        try {
            int result = (int) operator.invokeExact(id, uuid.getMostSignificantBits(),
                uuid.getLeastSignificantBits(), action);
            if (result == -2) throw new UnsupportedOperationException("Server has no operator list");
            if (result < 0) throw new IllegalStateException("Unable to access operator list for " + uuid);
            return result == 1;
        } catch (RuntimeException | Error failure) {
            throw failure;
        } catch (Throwable failure) {
            throw new IllegalStateException(failure);
        }
    }

    private static Field permissionField() {
        try {
            var field = CraftHumanEntity.class.getDeclaredField("perm");
            field.setAccessible(true);
            return field;
        } catch (ReflectiveOperationException failure) {
            throw new ExceptionInInitializerError(failure);
        }
    }

    private record PermissionState(CraftPlayer player, Permissions original) {
        PermissibleBase current() {
            try {
                return (PermissibleBase) PERM.get(player);
            } catch (IllegalAccessException failure) {
                throw new IllegalStateException(failure);
            }
        }

        void retire() {
            var active = current();
            if (active != null && active != original) active.clearPermissions();
            original.clearPermissions();
        }
    }

    // PermissibleBase subscribes the player to the initial operator defaults.
    void attach(CraftPlayer player, int id, UUID uuid) {
        var existing = permissions.get(id);
        if (existing != null && existing.player == player) {
            return;
        }
        when(player.isOp()).thenAnswer(call -> access(id, uuid, -1));
        var original = new Permissions(player);
        try {
            PERM.set(player, original);
        } catch (IllegalAccessException failure) {
            throw new IllegalStateException(failure);
        }
        var state = new PermissionState(player, original);
        permissions.put(id, state);
        doAnswer(call -> {
            boolean grant = call.getArgument(0);
            if (grant != player.isOp()) {
                access(id, uuid, grant ? 1 : 0);
                state.current().recalculatePermissions();
            }
            return null;
        }).when(player).setOp(anyBoolean());
    }

    void detach(int id) {
        var state = permissions.remove(id);
        if (state != null) state.retire();
    }

    // Native operator edits publish the command tree on the player owner.
    void refresh(Player player) {
        var state = permissions.get(player.getEntityId());
        if (state != null) state.original.refresh(state.current());
    }

    private static final class Permissions extends PermissibleBase {
        private boolean subscribedAsOp;

        Permissions(Player player) {
            super(player);
        }

        @Override public synchronized void recalculatePermissions() {
            subscribedAsOp = isOp();
            super.recalculatePermissions();
        }

        synchronized void refresh(PermissibleBase active) {
            boolean op = isOp();
            if (op != subscribedAsOp) {
                subscribedAsOp = op;
                active.recalculatePermissions();
            }
        }
    }

    private Player online(UUID uuid) {
        for (var player : host.onlinePlayers()) if (player.getUniqueId().equals(uuid)) return player;
        return null;
    }

    private OfflinePlayer profile(UUID uuid, String name) {
        var online = online(uuid);
        if (online != null) return online;
        var offline = mock(OfflinePlayer.class, withSettings().stubOnly());
        when(offline.getUniqueId()).thenReturn(uuid);
        when(offline.getName()).thenReturn(name);
        when(offline.isOnline()).thenAnswer(call -> online(uuid) != null);
        when(offline.getPlayer()).thenAnswer(call -> online(uuid));
        when(offline.isOp()).thenAnswer(call -> access(-1, uuid, -1));
        doAnswer(call -> {
            boolean grant = call.getArgument(0);
            var current = online(uuid);
            if (current != null) current.setOp(grant);
            else if (grant != offline.isOp()) access(-1, uuid, grant ? 1 : 0);
            return null;
        }).when(offline).setOp(anyBoolean());
        return offline;
    }

    Set<OfflinePlayer> list() throws Throwable {
        int length = Math.toIntExact((long) list.invokeExact(-1));
        if (length < 0 || length > Integer.MAX_VALUE - 7)
            throw new IllegalStateException("Operator snapshot unavailable");
        var bytes = ByteBuffer.allocate((length + 7) & ~7);
        for (int i = 0; i < length; i += 8) bytes.putLong((long) list.invokeExact(i));
        bytes.flip().limit(length);
        var result = new HashSet<OfflinePlayer>();
        while (bytes.hasRemaining()) {
            var uuid = new UUID(bytes.getLong(), bytes.getLong());
            int n = bytes.getInt();
            String name = StandardCharsets.UTF_8.decode(bytes.slice(bytes.position(), n)).toString();
            bytes.position(bytes.position() + n);
            result.add(profile(uuid, name));
        }
        return result;
    }
}
