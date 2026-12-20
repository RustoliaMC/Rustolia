import io.netty.buffer.Unpooled;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.Location;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.FishHook;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.ProjectileHitEvent;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.event.player.PlayerFishEvent;
import org.bukkit.event.player.PlayerFishEvent.State;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.util.Vector;

/** The hook is pending during the two cast events and live during retrieval. */
final class FishingEvents {
    static final ThreadLocal<FishHook> current = new ThreadLocal<>();

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (!host.ownsEntity(player) || MobSnapshot.current.get() != null || current.get() != null || HopperEvents.current.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            int id = input.readInt();
            var uuid = input.readUUID();
            var world = player.getWorld();
            var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
            var motion = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
            at.setYaw(input.readFloat());
            at.setPitch(input.readFloat());
            at.checkFinite();
            motion.checkFinite();
            int hand = input.readUnsignedByte(), flags = input.readUnsignedByte();
            int wait = input.readInt(), approach = input.readInt(), kind = input.readUnsignedByte();
            if (id <= 0 || hand > 2 || flags > 3 || kind > 13 || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4)
                || (hand == 2) != (kind >= 1 && kind <= 4 || kind >= 11)) return "cancel";
            var slot = hand == 2 ? null : hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND;
            int xp = kind == 5 ? input.readInt() : 0;
            boolean hooked = kind >= 8 && kind <= 10;
            var item = kind == 5 || kind == 8 || kind == 11 ? new GroundItemView(input, world, kind != 5) : null;
            Entity target;
            if (kind == 9 || kind == 12) {
                int value = input.readInt();
                target = host.onlinePlayers().stream().filter(p -> p.getEntityId() == value
                    && host.ownsEntity(p) && p.getWorld() == world).findFirst().orElse(null);
                if (target == null) return "cancel";
            } else if (kind == 10 || kind == 13) {
                var mob = MobSnapshot.read(host, input.readInt(), input, 0, null, null, world);
                if (mob.isDead()) return "cancel";
                MobSnapshot.current.set(mob);
                target = mob;
            } else {
                target = item == null ? null : item.view;
            }
            if (input.isReadable()) return "cancel";
            if (item != null) {
                var point = item.view.getLocation();
                point.checkFinite();
                if (!host.owns(world, point.getBlockX() >> 4, point.getBlockZ() >> 4)) return "cancel";
                HopperEvents.current.set(item.view);
            }
            var hook = RustWorld.adapter(FishHook.class, (proxy, method, args) -> switch (method.getName()) {
                case "getEntityId" -> id;
                case "getUniqueId" -> uuid;
                case "getType" -> EntityType.FISHING_BOBBER;
                case "getShooter" -> player;
                case "getOwnerUniqueId" -> player.getUniqueId();
                case "getWorld" -> world;
                case "getX" -> at.getX();
                case "getY" -> at.getY();
                case "getZ" -> at.getZ();
                case "getYaw" -> at.getYaw();
                case "getPitch" -> at.getPitch();
                case "getLocation" -> {
                    if (args == null) yield at.clone();
                    var loc = (Location) args[0];
                    if (loc == null) yield null;
                    loc.setWorld(world);
                    loc.setYaw(at.getYaw());
                    loc.setPitch(at.getPitch());
                    yield loc.set(at.getX(), at.getY(), at.getZ());
                }
                case "getVelocity" -> motion.clone();
                case "isInWorld", "isValid" -> kind >= 2 && current.get() == proxy;
                case "isDead" -> false;
                case "isInOpenWater" -> (flags & 1) != 0;
                case "getState" -> hooked ? FishHook.HookState.HOOKED_ENTITY
                    : (flags & 2) != 0 ? FishHook.HookState.BOBBING : FishHook.HookState.UNHOOKED;
                case "getHookedEntity" -> hooked ? target : null;
                case "getWaitTime" -> wait;
                case "getTimeUntilBite" -> approach;
                default -> EntityAdapterDefaults.read(proxy, method, args);
            });
            current.set(hook);
            if (kind >= 11) {
                var hit = new ProjectileHitEvent(hook, target, null, null);
                host.manager.callEvent(hit);
                return hit.isCancelled() || item != null && item.change() != 0 ? "cancel" : "allow 0";
            }
            if (kind == 1) {
                var launch = new ProjectileLaunchEvent(hook);
                host.manager.callEvent(launch);
                return launch.isCancelled() ? "cancel" : "allow 0";
            }
            var state = switch (kind) {
                case 0 -> State.FISHING;
                case 2 -> State.LURED;
                case 3 -> State.BITE;
                case 4 -> State.FAILED_ATTEMPT;
                case 5 -> State.CAUGHT_FISH;
                case 6 -> State.IN_GROUND;
                case 7 -> State.REEL_IN;
                case 8, 9, 10 -> State.CAUGHT_ENTITY;
                default -> throw new IllegalArgumentException("Unexpected fishing phase");
            };
            var event = new PlayerFishEvent(player, target, hook, slot, state);
            event.setExpToDrop(xp);
            host.manager.callEvent(event);
            // FAILED_ATTEMPT is only a notification in FishingHook.
            if (kind == 4) return "allow 0";
            if (event.isCancelled() || item != null && item.change() != 0) return "cancel";
            return "allow " + (kind == 5 ? event.getExpToDrop() : 0);
        } finally {
            current.remove();
            MobSnapshot.current.remove();
            HopperEvents.current.remove();
            input.release();
        }
    }
}
