import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.ref.WeakReference;
import java.util.IdentityHashMap;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.UUID;
import java.util.Objects;
import java.util.Set;
import java.util.WeakHashMap;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerHideEntityEvent;
import org.bukkit.event.player.PlayerShowEntityEvent;
import org.bukkit.plugin.Plugin;

import static java.lang.foreign.ValueLayout.*;
import static org.mockito.Mockito.*;

/** Each viewer has a reference set per target. An entry inverts the
 * target's default, independently of the viewer's list/unlist choice. */
final class PlayerVisibility {
    private static final int CAN_SEE = 0, DEFAULT = 1, SET_DEFAULT = 2, INVERT = 3;
    private static final int IS_LISTED = 4, SET_LISTED = 5, SET_ORDER = 6;
    private final LiveHost host;
    private final MethodHandle action, mobAction, observer;
    private final Set<UUID> hiddenMobs = new HashSet<>();
    private final ComponentWriter components;
    private final Map<Plugin, WeakReference<Plugin>> plugins = Collections.synchronizedMap(new WeakHashMap<>());
    private final Map<Integer, Viewer> viewers = new HashMap<>();

    private static final class Viewer {
        final Player player;
        final Map<Integer, Set<WeakReference<Plugin>>> inverted = new HashMap<>();
        final Map<UUID, Set<WeakReference<Plugin>>> mobs = new HashMap<>();

        Viewer(Player player) {
            this.player = player;
        }
    }

    PlayerVisibility(LiveHost host, SymbolLookup symbols) {
        this.host = host;
        action = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_visibility"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        mobAction = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_mob_visibility"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_LONG, JAVA_INT));
        observer = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_tracked_by"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_LONG));
        components = new ComponentWriter(symbols, "rustolia_live_list_component", 1024 * 1024);
    }

    private boolean call(int viewer, int target, int kind, int value) {
        try {
            return (int) action.invokeExact(viewer, target, kind, value) == 1;
        } catch (Throwable error) {
            throw new IllegalStateException(error);
        }
    }

    boolean tracks(Player viewer, int id, UUID uuid) {
        if (viewer == null) throw new IllegalArgumentException("Player cannot be null");
        int viewerId = viewer.getEntityId();
        synchronized (viewers) {
            var login = viewers.get(viewerId);
            if (login == null || login.player != viewer) return false;
            try {
                return (int) observer.invokeExact(viewerId, id,
                    uuid.getMostSignificantBits(), uuid.getLeastSignificantBits()) == 1;
            } catch (Throwable error) {
                throw new IllegalStateException(error);
            }
        }
    }

    Set<Player> trackedBy(int id, UUID uuid, boolean immutable) {
        Set<Player> paired = new HashSet<>();
        for (var viewer : host.onlinePlayers()) {
            if (tracks(viewer, id, uuid)) paired.add(viewer);
        }
        return immutable ? Set.copyOf(paired) : paired;
    }

    boolean setOrder(int id, int order) {
        if (order < 0) throw new IllegalArgumentException("order cannot be negative");
        return call(id, id, SET_ORDER, order);
    }

    @SuppressWarnings("deprecation")
    void attach(Player player, int id) {
        when(player.getTrackedBy()).thenAnswer(c -> trackedBy(id, player.getUniqueId(), true));
        when(player.getTrackedPlayers()).thenAnswer(c -> trackedBy(id, player.getUniqueId(), false));
        when(player.isTrackedBy(nullable(Player.class))).thenAnswer(c -> tracks(c.getArgument(0), id, player.getUniqueId()));
        when(player.isVisibleByDefault()).thenAnswer(c -> call(id, id, DEFAULT, 0));
        doAnswer(c -> {
            reset(player, id, c.getArgument(0));
            return null;
        }).when(player).setVisibleByDefault(anyBoolean());
        doAnswer(c -> canSee(player, id, c.getArgument(0))).when(player).canSee(nullable(Player.class));
        doAnswer(c -> canSee(player, id, c.getArgument(0))).when(player).canSee(nullable(Entity.class));
        doAnswer(c -> change(player, id, null, c.getArgument(0), false)).when(player).hidePlayer(nullable(Player.class));
        doAnswer(c -> change(player, id, null, c.getArgument(0), true)).when(player).showPlayer(nullable(Player.class));
        doCallRealMethod().when(player).hidePlayer(nullable(Plugin.class), nullable(Player.class));
        doCallRealMethod().when(player).showPlayer(nullable(Plugin.class), nullable(Player.class));
        doAnswer(c -> change(player, id, plugin(c.getArgument(0), false), c.getArgument(1), false))
            .when(player).hideEntity(nullable(Plugin.class), nullable(Entity.class));
        doAnswer(c -> change(player, id, plugin(c.getArgument(0), true), c.getArgument(1), true))
            .when(player).showEntity(nullable(Plugin.class), nullable(Entity.class));
        doAnswer(c -> list(id, c.getArgument(0), null)).when(player).isListed(nullable(Player.class));
        doAnswer(c -> list(id, c.getArgument(0), true)).when(player).listPlayer(nullable(Player.class));
        doAnswer(c -> list(id, c.getArgument(0), false)).when(player).unlistPlayer(nullable(Player.class));
        new PlayerListDisplay(id, this, components).attach(player);
        synchronized (viewers) {
            viewers.put(id, new Viewer(player));
            for (var uuid : hiddenMobs) mark(id, uuid, false);
        }
    }

    void detach(int id) {
        synchronized (viewers) {
            viewers.remove(id);
            for (var viewer : viewers.values()) viewer.inverted.remove(id);
        }
    }

    private WeakReference<Plugin> plugin(Plugin plugin, boolean show) {
        if (plugin == null) throw new IllegalArgumentException("Plugin cannot be null");
        // showEntity remains legal from onDisable.
        if (!show && !plugin.isEnabled())
            throw new IllegalArgumentException("Plugin (" + plugin.getName() + ") cannot be disabled");
        return plugins.computeIfAbsent(plugin, WeakReference::new);
    }

    private boolean canSee(Player player, int id, Entity target) {
        if (target == player) return true;
        if (Objects.requireNonNull(target) instanceof org.bukkit.entity.Mob) {
            var uuid = target.getUniqueId();
            synchronized (viewers) {
                var viewer = viewers.get(id);
                return viewer != null && viewer.player == player
                    && hiddenMobs.contains(uuid) == viewer.mobs.containsKey(uuid);
            }
        }
        if (!(target instanceof Player other)) return host.ownsEntity(target);
        int key = other.getEntityId();
        synchronized (viewers) {
            var subject = viewers.get(key);
            var viewer = viewers.get(id);
            return viewer != null && viewer.player == player && subject != null && subject.player == other
                && call(id, key, CAN_SEE, 0);
        }
    }

    private boolean list(int id, Player other, Boolean listed) {
        int target = Objects.requireNonNull(other, "hidden entity cannot be null").getEntityId();
        synchronized (viewers) {
            var subject = viewers.get(target);
            if (subject == null || subject.player != other) return false;
            if (listed == null) return call(id, target, IS_LISTED, 0);
            if (listed && !call(id, target, CAN_SEE, 0)) throw new IllegalStateException("Player cannot see other player");
            return call(id, target, SET_LISTED, listed ? 1 : 0);
        }
    }

    private Void change(Player player, int id, WeakReference<Plugin> reference, Entity entity, boolean show) {
        if (entity == null) throw new IllegalArgumentException(show ? "Entity show cannot be null" : "Entity hidden cannot be null");
        if (entity instanceof org.bukkit.entity.Mob mob) {
            changeMob(player, id, reference, mob, show);
            return null;
        }
        if (entity == player || !(entity instanceof Player other)) return null;
        int target = other.getEntityId();
        synchronized (viewers) {
            var viewer = viewers.get(id);
            var subject = viewers.get(target);
            if (viewer == null || viewer.player != player || subject == null || subject.player != other) return null;
            var set = viewer.inverted.get(target);
            if (show != call(id, target, DEFAULT, 0)) {
                if (set != null) {
                    set.add(reference);
                    return null;
                }
                if (!call(id, target, INVERT, 1)) return null;
                viewer.inverted.computeIfAbsent(target, ignored -> new HashSet<>()).add(reference);
            } else {
                if (set == null || !set.contains(reference)) return null;
                if (set.size() > 1) {
                    set.remove(reference);
                    return null;
                }
                if (!call(id, target, INVERT, 0)) return null;
                viewer.inverted.remove(target);
            }
        }
        notify(player, other, show);
        return null;
    }

    private void reset(Player subject, int target, boolean visible) {
        if (!host.ownsEntity(subject)) throw new IllegalStateException("Not on entity owner");
        var changed = Collections.newSetFromMap(new IdentityHashMap<Player, Boolean>());
        synchronized (viewers) {
            var login = viewers.get(target);
            if (login == null || login.player != subject || call(target, target, DEFAULT, 0) == visible) return;
            if (!call(target, target, SET_DEFAULT, visible ? 1 : 0)) return;
            for (var viewer : viewers.values()) {
                if (viewer.player != subject && viewer.inverted.remove(target) == null)
                    changed.add(viewer.player);
            }
        }
        // Listeners may recursively update a player's visibility or kick a
        // player. Do not hold any lock through plugin code.
        for (Player viewer : host.onlinePlayers()) {
            if (changed.contains(viewer)) notify(viewer, subject, visible);
        }
    }

    private boolean mark(int id, UUID uuid, boolean visible) {
        try {
            return (int) mobAction.invokeExact(id, uuid.getMostSignificantBits(),
                uuid.getLeastSignificantBits(), visible ? 1 : 0) == 1;
        } catch (Throwable error) {
            throw new IllegalStateException(error);
        }
    }

    boolean mobDefault(UUID uuid) {
        synchronized (viewers) {
            return !hiddenMobs.contains(uuid);
        }
    }

    void setMobDefault(org.bukkit.entity.Mob mob, boolean visible) {
        if (!host.ownsEntity(mob)) throw new IllegalStateException("Not on entity owner");
        var uuid = mob.getUniqueId();
        var changed = Collections.newSetFromMap(new IdentityHashMap<Player, Boolean>());
        synchronized (viewers) {
            if (!(visible ? hiddenMobs.remove(uuid) : hiddenMobs.add(uuid))) return;
            for (var entry : viewers.entrySet()) {
                var viewer = entry.getValue();
                if (viewer.mobs.remove(uuid) == null && mark(entry.getKey(), uuid, visible)) {
                    changed.add(viewer.player);
                }
            }
        }
        for (var viewer : host.onlinePlayers()) {
            if (changed.contains(viewer)) notify(viewer, mob, visible);
        }
    }

    private void changeMob(Player player, int id, WeakReference<Plugin> reference,
                           org.bukkit.entity.Mob mob, boolean show) {
        var uuid = mob.getUniqueId();
        synchronized (viewers) {
            var viewer = viewers.get(id);
            if (viewer == null || viewer.player != player) return;
            var set = viewer.mobs.get(uuid);
            if (show == hiddenMobs.contains(uuid)) {
                if (set != null) {
                    set.add(reference);
                    return;
                }
                if (!mark(id, uuid, show)) return;
                viewer.mobs.computeIfAbsent(uuid, ignored -> new HashSet<>()).add(reference);
            } else {
                if (set == null || !set.contains(reference)) return;
                if (set.size() > 1) {
                    set.remove(reference);
                    return;
                }
                if (!mark(id, uuid, show)) return;
                viewer.mobs.remove(uuid);
            }
        }
        notify(player, mob, show);
    }

    private void notify(Player viewer, Entity target, boolean visible) {
        if (visible) host.manager.callEvent(new PlayerShowEntityEvent(viewer, target));
        else host.manager.callEvent(new PlayerHideEntityEvent(viewer, target));
    }
}
