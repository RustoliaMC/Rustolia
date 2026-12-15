import io.netty.buffer.Unpooled;
import io.papermc.paper.event.player.PlayerPickBlockEvent;
import io.papermc.paper.event.player.PlayerPickEntityEvent;
import io.papermc.paper.event.player.PlayerPickItemEvent;
import net.minecraft.core.Direction;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;

/** The pin resolves item contents and slots before firing either subclass. */
final class PickEvents {
    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        var world = LiveHost.captured(host).world;
        if (!host.ownsEntity(player) || player.getWorld() != world || MobSnapshot.current.get() != null
            || BoatEvents.current.get() != null || FrameEvents.current.get() != null
            || KnotEvents.current.get() != null || CushionEvents.current.get() != null
            || DecorationEvents.current.get() != null
            || CrystalEvents.current.get() != null || StandEvents.current.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int flags = input.readUnsignedByte(), target = input.readInt(), source = input.readInt();
            if (flags > 1 || target < 0 || target > 8 || source < -1 || source > 35) return "cancel";
            var item = CraftItemStack.asBukkitCopy(ItemStack.STREAM_CODEC.decode(input));
            int kind = input.readUnsignedByte();
            PlayerPickItemEvent event;
            if (kind == 0) {
                int x = input.readInt(), y = input.readInt(), z = input.readInt();
                if (y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4))
                    return "cancel";
                event = new PlayerPickBlockEvent(player, world.getBlockAt(x, y, z), item, flags != 0, target, source);
            } else {
                var actor = entity(host, world, input, kind);
                if (actor == null || actor.getWorld() != world || !host.ownsEntity(actor) || actor.isDead()) return "cancel";
                event = new PlayerPickEntityEvent(player, actor, item, flags != 0, target, source);
            }
            if (input.isReadable()) return "cancel";
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "pick " + event.getTargetSlot() + " " + event.getSourceSlot();
        } finally {
            DecorationEvents.current.remove();
            KnotEvents.current.remove();
            CushionEvents.current.remove();
            StandEvents.current.remove();
            CrystalEvents.current.remove();
            FrameEvents.current.remove();
            BoatEvents.current.remove();
            MobSnapshot.current.remove();
            input.release();
        }
    }

    private static Entity entity(LiveHost host, World world, RegistryFriendlyByteBuf input, int kind) {
        switch (kind) {
            case 1 -> {
                var mob = MobSnapshot.read(host, input.readInt(), input, 0, null, null, world);
                MobSnapshot.current.set(mob);
                return mob;
            }
            case 2 -> {
                var vehicle = BoatEvents.contact(host, input);
                BoatEvents.current.set(vehicle);
                return vehicle;
            }
            case 3 -> {
                int glow = input.readUnsignedByte(), face = input.readUnsignedByte(), rotation = input.readUnsignedByte();
                int id = input.readInt();
                var uuid = input.readUUID();
                int x = input.readInt(), y = input.readInt(), z = input.readInt();
                var item = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
                if (id <= 0 || face > 5 || rotation > 7 || glow > 1 || !host.owns(world, x >> 4, z >> 4)) return null;
                var direction = Direction.from3DDataValue(face);
                var at = new Location(world, x + .5 - direction.getStepX() * .46875,
                    y + .5 - direction.getStepY() * .46875, z + .5 - direction.getStepZ() * .46875,
                    face < 2 ? 0 : direction.get2DDataValue() * 90, -90 * direction.getStepY());
                var frame = FrameEvents.snapshot(id, uuid, at, direction, glow == 1, rotation, item, true);
                FrameEvents.current.set(frame);
                return frame;
            }
            case 4 -> {
                var crystal = CrystalEvents.read(host, world, input.readSlice(CrystalEvents.LENGTH).nioBuffer(), true, false);
                CrystalEvents.current.set(crystal);
                return crystal;
            }
            case 5 -> {
                var stand = StandEvents.target(host, world, input.readInt(), input);
                StandEvents.current.set(stand);
                return stand;
            }
            case 6 -> {
                var knot = KnotEvents.read(host, input, true);
                KnotEvents.current.set(knot);
                return knot;
            }
            case 7 -> {
                var cushion = CushionEvents.read(host, input, input.readInt(), true);
                CushionEvents.current.set(cushion);
                return cushion;
            }
            case 8 -> {
                return DecorationEvents.target(host, input.readInt(), input);
            }
            default -> { return null; }
        }
    }
}
