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
import org.bukkit.permissions.Permission;
import org.bukkit.permissions.PermissionAttachment;
import org.bukkit.plugin.Plugin;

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

    private static final class PermissionState {
        private final CraftPlayer player;
        private final PermissibleBase original;
        private boolean subscribedAsOp;

        PermissionState(CraftPlayer player) {
            this.player = player;
            subscribedAsOp = player.isOp();
            original = current();
            original.recalculatePermissions();
        }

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

        synchronized void refresh() {
            boolean op = player.isOp();
            if (op != subscribedAsOp) recalculate(op);
        }

        synchronized void recalculate() {
            recalculate(player.isOp());
        }

        private void recalculate(boolean op) {
            subscribedAsOp = op;
            current().recalculatePermissions();
        }
    }

    // PermissibleBase subscribes the player to the initial operator defaults.
    void attach(CraftPlayer player, int id, UUID uuid) {
        var existing = permissions.get(id);
        if (existing != null && existing.player == player) {
            return;
        }
        doAnswer(call -> access(id, uuid, -1)).when(player).isOp();
        var state = new PermissionState(player);
        permissions.put(id, state);
        org.mockito.stubbing.Answer<Object> query = call -> {
            refresh(player);
            return call.callRealMethod();
        };
        doAnswer(query).when(player).hasPermission(nullable(String.class));
        doAnswer(query).when(player).hasPermission(nullable(Permission.class));
        doAnswer(query).when(player).isPermissionSet(nullable(String.class));
        doAnswer(query).when(player).isPermissionSet(nullable(Permission.class));
        doAnswer(query).when(player).getEffectivePermissions();
        doCallRealMethod().when(player).recalculatePermissions();
        doCallRealMethod().when(player).addAttachment(nullable(Plugin.class));
        doCallRealMethod().when(player).addAttachment(nullable(Plugin.class), nullable(String.class), anyBoolean());
        doCallRealMethod().when(player).addAttachment(nullable(Plugin.class), anyInt());
        doCallRealMethod().when(player).addAttachment(nullable(Plugin.class), nullable(String.class), anyBoolean(), anyInt());
        doCallRealMethod().when(player).removeAttachment(nullable(PermissionAttachment.class));
        doAnswer(call -> {
            boolean grant = call.getArgument(0);
            if (grant != player.isOp()) {
                access(id, uuid, grant ? 1 : 0);
                state.recalculate();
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
        if (state != null && state.player == player) state.refresh();
    }

    private Player online(UUID uuid) {
        for (var player : host.onlinePlayers()) if (player.getUniqueId().equals(uuid)) return player;
        return null;
    }

    private OfflinePlayer profile(UUID uuid, String name) {
        var online = online(uuid);
        if (online != null) return online;
        var offline = mock(OfflinePlayer.class, withSettings().stubOnly());
        doReturn(uuid).when(offline).getUniqueId();
        doReturn(name).when(offline).getName();
        doAnswer(call -> online(uuid) != null).when(offline).isOnline();
        doAnswer(call -> online(uuid)).when(offline).getPlayer();
        doAnswer(call -> access(-1, uuid, -1)).when(offline).isOp();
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
