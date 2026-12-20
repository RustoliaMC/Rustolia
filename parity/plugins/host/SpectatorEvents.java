import com.destroystokyo.paper.event.player.PlayerStartSpectatingEntityEvent;
import com.destroystokyo.paper.event.player.PlayerStopSpectatingEntityEvent;
import io.netty.buffer.Unpooled;
import net.minecraft.network.FriendlyByteBuf;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Mob;
import org.bukkit.entity.Player;

final class SpectatorEvents {
    // ServerPlayer sets its camera before sending the event and restores
    // the original camera on cancellation. Keep that view local to dispatch.
    private record Camera(Player player, Entity target) {}
    private static final ThreadLocal<Camera> active = new ThreadLocal<>();
    private static final ThreadLocal<Entity> previousTarget = new ThreadLocal<>();

    static boolean owns(Entity entity) {
        if (entity == null || entity instanceof Player) return false;
        var camera = active.get();
        return camera != null && (camera.target() == entity || previousTarget.get() == entity);
    }

    // Camera targets can be non-Mob entities. Keep the same immutable
    // identity and pose when the native target is a vehicle or projectile.
    private static Entity snapshot(LiveHost host, Player player, int id, FriendlyByteBuf input) {
        var key = net.minecraft.core.registries.BuiltInRegistries.ENTITY_TYPE
            .get(input.getInt(input.readerIndex() + 16)).orElseThrow().key().identifier();
        var type = org.bukkit.Registry.ENTITY_TYPE.get(org.bukkit.craftbukkit.util.CraftNamespacedKey.fromMinecraft(key));
        if (type == null || type.getEntityClass() == null) return null;
        if (Mob.class.isAssignableFrom(type.getEntityClass()) && MobSnapshot.current.get() == null)
            return MobSnapshot.read(host, id, input, 0, null, null, player.getWorld());
        var uuid = input.readUUID();
        input.skipBytes(4);
        var where = new org.bukkit.Location(player.getWorld(), input.readDouble(), input.readDouble(), input.readDouble());
        var velocity = new org.bukkit.util.Vector(input.readDouble(), input.readDouble(), input.readDouble());
        where.setYaw(input.readFloat());
        where.setPitch(input.readFloat());
        float health = input.readFloat();
        where.checkFinite();
        velocity.checkFinite();
        if (!host.owns(where.getWorld(), where.getBlockX() >> 4, where.getBlockZ() >> 4)) return null;
        return RustWorld.adapter(type.getEntityClass(), (proxy, method, args) -> switch (method.getName()) {
            case "getEntityId" -> id;
            case "getUniqueId" -> uuid;
            case "getPersistentDataContainer", "getPersistentDataView" ->
                EntityAdapterDefaults.eventPersistentData(host, (Entity) proxy);
            case "getType" -> type;
            case "getWorld" -> where.getWorld();
            case "getServer" -> player.getServer();
            case "getName" -> type.name();
            case "getX" -> where.getX();
            case "getY" -> where.getY();
            case "getZ" -> where.getZ();
            case "getYaw" -> where.getYaw();
            case "getPitch" -> where.getPitch();
            case "getVelocity" -> velocity.clone();
            case "getHealth" -> (double) health;
            case "isDead" -> false;
            case "isInWorld", "isValid" -> owns((Entity) proxy);
            case "getLocation" -> {
                if (args == null) yield where.clone();
                var copy = (org.bukkit.Location) args[0];
                if (copy == null) yield null;
                copy.setWorld(where.getWorld());
                copy.setYaw(where.getYaw());
                copy.setPitch(where.getPitch());
                yield copy.set(where.getX(), where.getY(), where.getZ());
            }
            default -> EntityAdapterDefaults.read(proxy, method, args);
        });
    }

    static Entity pending(Player player) {
        var camera = active.get();
        return camera != null && camera.player() == player ? camera.target() : null;
    }

    private static Entity read(LiveHost host, Player player, FriendlyByteBuf input, int tag) {
        int id = input.readInt();
        if (tag == 1) {
            if (player.getEntityId() == id) return player;
            return host.onlinePlayers().stream().filter(target -> target.getEntityId() == id).findFirst().orElse(null);
        }
        if (tag != 2) throw new IllegalArgumentException("Invalid spectator target");
        var target = input.readSlice(MobSnapshot.LENGTH);
        if (MobSnapshot.current.get() != null && MobSnapshot.current.get().getEntityId() == id)
            return MobSnapshot.current.get();
        if (MobSnapshot.target.get() != null && MobSnapshot.target.get().getEntityId() == id)
            return MobSnapshot.target.get();
        try {
            return snapshot(host, player, id, new FriendlyByteBuf(target));
        } catch (IllegalArgumentException missing) {
            // A previous camera can already be outside this region.
            return null;
        }
    }

    static Entity target(LiveHost host, Player player, byte[] bytes) {
        if (bytes == null) return null;
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(bytes));
        try {
            var camera = read(host, player, input, input.readUnsignedByte());
            return camera == player ? null : camera;
        } finally {
            input.release();
        }
    }

    static String dispatch(LiveHost host, Player player, byte[] bytes, int length) {
        if (active.get() != null || MobSnapshot.current.get() != null || MobSnapshot.target.get() != null)
            return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(bytes, 0, length));
        try {
            var previous = read(host, player, input, input.readUnsignedByte());
            int tag = input.readUnsignedByte();
            var next = tag == 0 ? player : read(host, player, input, tag);
            if (input.isReadable()) return "cancel";
            if (next == null) return tag == 2 ? "allow" : "cancel";
            if (previous == null && next == player) return "allow";
            if (previous instanceof Mob mob) MobSnapshot.current.set(mob);
            if (next instanceof Mob mob) MobSnapshot.target.set(mob);
            previousTarget.set(previous);
            active.set(new Camera(player, next));
            if (next == player) {
                var stop = new PlayerStopSpectatingEntityEvent(player, previous);
                host.manager.callEvent(stop);
                return stop.isCancelled() ? "cancel" : "allow";
            }
            var start = new PlayerStartSpectatingEntityEvent(player, previous == null ? player : previous, next);
            host.manager.callEvent(start);
            return start.isCancelled() ? "cancel" : "allow";
        } finally {
            active.remove();
            previousTarget.remove();
            MobSnapshot.current.remove();
            MobSnapshot.target.remove();
            input.release();
        }
    }
}
