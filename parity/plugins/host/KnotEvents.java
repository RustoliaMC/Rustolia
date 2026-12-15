import io.netty.buffer.Unpooled;
import io.papermc.paper.event.entity.EntityBreakByEntityEvent;
import io.papermc.paper.event.entity.EntityBreakEvent;
import net.minecraft.network.FriendlyByteBuf;
import org.bukkit.Location;
import org.bukkit.block.BlockFace;
import org.bukkit.craftbukkit.damage.CraftDamageSource;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.LeashHitch;
import org.bukkit.entity.Player;
import org.bukkit.event.hanging.HangingBreakByEntityEvent;
import org.bukkit.event.hanging.HangingBreakEvent;
import org.bukkit.event.hanging.HangingPlaceEvent;
import org.bukkit.inventory.EquipmentSlot;

final class KnotEvents {
    static final ThreadLocal<LeashHitch> current = new ThreadLocal<>();

    static LeashHitch read(LiveHost host, FriendlyByteBuf input, boolean live) {
        var world = LiveHost.captured(host).world;
        int id = input.readInt();
        var uuid = input.readUUID();
        int x = input.readInt(), y = input.readInt(), z = input.readInt();
        if (id <= 0 || y < world.getMinHeight() || y >= world.getMaxHeight()
            || !host.owns(world, x >> 4, z >> 4)) throw new IllegalArgumentException("Invalid leash knot");
        var at = new Location(world, x + 0.5, y + 0.375, z + 0.5);
        return RustWorld.adapter(LeashHitch.class, (proxy, method, args) -> switch (method.getName()) {
            case "getEntityId" -> id;
            case "getUniqueId" -> uuid;
            case "getType" -> EntityType.LEASH_KNOT;
            case "getWorld" -> world;
            case "getFacing", "getAttachedFace" -> BlockFace.SELF;
            case "getX" -> at.getX();
            case "getY" -> at.getY();
            case "getZ" -> at.getZ();
            case "getLocation" -> {
                if (args == null) yield at.clone();
                var target = (Location) args[0];
                if (target != null) {
                    target.setWorld(world);
                    target.set(at.getX(), at.getY(), at.getZ());
                    target.setYaw(0);
                    target.setPitch(0);
                }
                yield target;
            }
            case "isValid", "isInWorld" -> live && current.get() == proxy;
            case "isDead" -> !live;
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (current.get() != null || player != null && !host.ownsEntity(player)) return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            int cause = input.readUnsignedByte(), hand = input.readUnsignedByte();
            if (cause > 3 || hand > 1 || (player != null) != (cause == 0 || cause == 3)) return "cancel";
            var knot = read(host, input, true);
            if (input.isReadable() || player != null && player.getWorld() != knot.getWorld()) return "cancel";
            current.set(knot);
            if (cause == 0) {
                var place = new HangingPlaceEvent(knot, player, knot.getLocation().getBlock(), BlockFace.SELF,
                    hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND);
                host.manager.callEvent(place);
                return place.isCancelled() ? "cancel" : "allow";
            }
            HangingBreakEvent hanging;
            EntityBreakEvent breaking;
            if (cause == 3) {
                var source = new CraftDamageSource(LifeEvents.source("player_attack", (org.bukkit.craftbukkit.entity.CraftPlayer)player));
                hanging = new HangingBreakByEntityEvent(knot, player, source, HangingBreakEvent.RemoveCause.ENTITY);
                breaking = new EntityBreakByEntityEvent(knot, player, source, EntityBreakEvent.RemoveCause.ENTITY);
            } else {
                var reason = cause == 1 ? EntityBreakEvent.RemoveCause.PHYSICS : EntityBreakEvent.RemoveCause.OBSTRUCTION;
                hanging = new HangingBreakEvent(knot, HangingBreakEvent.RemoveCause.valueOf(reason.name()));
                breaking = new EntityBreakEvent(knot, reason);
            }
            host.manager.callEvent(hanging);
            breaking.setCancelled(hanging.isCancelled());
            host.manager.callEvent(breaking);
            return breaking.isCancelled() ? "cancel" : "allow";
        } finally {
            current.remove();
            input.release();
        }
    }
}
