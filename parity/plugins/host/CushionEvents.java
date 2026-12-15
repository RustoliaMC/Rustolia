import io.netty.buffer.Unpooled;
import io.papermc.paper.event.entity.EntityBreakByEntityEvent;
import io.papermc.paper.event.entity.EntityBreakEvent;
import java.util.List;
import net.minecraft.core.Direction;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.CushionItem;
import net.minecraft.world.item.ItemStack;
import org.bukkit.DyeColor;
import org.bukkit.Location;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.damage.CraftDamageSource;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.entity.Cushion;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.EntityDismountEvent;
import org.bukkit.event.entity.EntityMountEvent;
import org.bukkit.event.entity.EntityPlaceEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.util.Vector;

/** A cushion is a BlockAttachedEntity, but neither a Hanging nor a Vehicle. */
final class CushionEvents {
    static final ThreadLocal<Cushion> current = new ThreadLocal<>();

    static Cushion read(LiveHost host, RegistryFriendlyByteBuf input, int rider, boolean live) {
        var world = LiveHost.captured(host).world;
        int id = input.readInt();
        var uuid = input.readUUID();
        var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
        var motion = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
        at.setYaw(input.readFloat());
        at.setPitch(input.readFloat());
        at.checkFinite();
        motion.checkFinite();
        var stack = ItemStack.STREAM_CODEC.decode(input);
        if (input.isReadable()) return null;
        return snapshot(host, rider, live, id, uuid, at, motion, stack);
    }

    static Cushion snapshot(LiveHost host, int rider, boolean live, int id, java.util.UUID uuid,
                             Location at, Vector motion, ItemStack stack) {
        var world = at.getWorld();
        var color = stack.get(DataComponents.CUSHION_COLOR);
        if (id <= 0 || !(stack.getItem() instanceof CushionItem) || color == null
            || live && stack.getCount() != 1 || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            return null;
        var passenger = rider < 0 ? null : host.onlinePlayers().stream()
            .filter(p -> p.getEntityId() == rider && p.getWorld() == world && host.ownsEntity(p))
            .findFirst().orElse(null);
        var title = stack.get(DataComponents.CUSTOM_NAME);
        var name = title == null ? null : io.papermc.paper.adventure.PaperAdventure.asAdventure(title);
        return RustWorld.adapter(Cushion.class, (proxy, method, args) -> switch (method.getName()) {
            case "getEntityId" -> id;
            case "getUniqueId" -> uuid;
            case "getType" -> EntityType.CUSHION;
            case "getWorld" -> world;
            case "getServer" -> org.bukkit.Bukkit.getServer();
            case "isValid", "isInWorld" -> live && current.get() == proxy;
            case "isDead", "isInsideVehicle" -> false;
            case "getVehicle" -> null;
            case "getColor" -> DyeColor.getByWoolData((byte) color.getId());
            case "customName" -> {
                if (args != null) throw new UnsupportedOperationException(method.toString());
                yield name;
            }
            case "getCustomName" -> name == null ? null
                : net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().serialize(name);
            case "getVelocity" -> motion.clone();
            case "getX" -> at.getX();
            case "getY" -> at.getY();
            case "getZ" -> at.getZ();
            case "getYaw" -> at.getYaw();
            case "getPitch" -> at.getPitch();
            case "getLocation" -> {
                if (args == null) yield at.clone();
                var dest = (Location) args[0];
                if (dest == null) yield null;
                dest.setWorld(world);
                dest.setYaw(at.getYaw());
                dest.setPitch(at.getPitch());
                yield dest.set(at.getX(), at.getY(), at.getZ());
            }
            case "getPassenger" -> passenger;
            case "getPassengers" -> passenger == null ? List.of() : List.of(passenger);
            case "isEmpty" -> rider < 0;
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }

    static String dispatch(LiveHost host, Player actor, byte[] data, int length) {
        var world = LiveHost.captured(host).world;
        if (current.get() != null || actor != null && (actor.getWorld() != world || !host.ownsEntity(actor)))
            return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int action = input.readUnsignedByte(), face = input.readUnsignedByte(), hand = input.readUnsignedByte();
            int cancellable = input.readUnsignedByte(), rider = input.readInt();
            int x = input.readInt(), y = input.readInt(), z = input.readInt();
            if (action > 6 || (action < 4) != (actor != null) || face > 5 || hand > 1
                || cancellable > 1 || !host.owns(world, x >> 4, z >> 4) || action <= 1 && rider != -1)
                return "cancel";
            var cushion = read(host, input, rider, action != 0);
            if (cushion == null || action == 2 && !cushion.getPassengers().contains(actor)) return "cancel";
            current.set(cushion);
            org.bukkit.event.Event event = switch (action) {
                case 0 -> new EntityPlaceEvent(cushion, actor, world.getBlockAt(x, y, z),
                    CraftBlock.notchToBlockFace(Direction.from3DDataValue(face)),
                    hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND);
                case 1 -> new EntityMountEvent(actor, cushion);
                case 2 -> new EntityDismountEvent(actor, cushion, cancellable == 1);
                case 3 -> new EntityBreakByEntityEvent(cushion, actor,
                    new CraftDamageSource(LifeEvents.source("player_attack", (CraftPlayer) actor)),
                    EntityBreakEvent.RemoveCause.ENTITY);
                case 4 -> new EntityBreakEvent(cushion, EntityBreakEvent.RemoveCause.PHYSICS);
                case 5 -> new EntityBreakEvent(cushion, EntityBreakEvent.RemoveCause.OBSTRUCTION);
                default -> new EntityBreakEvent(cushion, EntityBreakEvent.RemoveCause.DEFAULT);
            };
            host.manager.callEvent(event);
            return ((org.bukkit.event.Cancellable) event).isCancelled() ? "cancel" : "allow";
        } finally {
            current.remove();
            input.release();
        }
    }
}
