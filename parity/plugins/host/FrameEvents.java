import io.netty.buffer.Unpooled;
import io.papermc.paper.event.entity.EntityBreakByEntityEvent;
import io.papermc.paper.event.entity.EntityBreakEvent;
import io.papermc.paper.event.player.PlayerItemFrameChangeEvent;
import io.papermc.paper.event.player.PlayerItemFrameChangeEvent.ItemFrameChangeAction;
import java.util.UUID;
import net.minecraft.core.Direction;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.entity.decoration.GlowItemFrame;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import org.bukkit.Location;
import org.bukkit.Rotation;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.damage.CraftDamageSource;
import org.bukkit.craftbukkit.entity.CraftGlowItemFrame;
import org.bukkit.craftbukkit.entity.CraftItemFrame;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.event.hanging.HangingBreakByEntityEvent;
import org.bukkit.event.hanging.HangingBreakEvent;
import org.bukkit.event.hanging.HangingPlaceEvent;
import org.bukkit.inventory.EquipmentSlot;
import static org.mockito.Mockito.*;

/** ItemFrame uses separate paths for removing the item and breaking the frame. */
final class FrameEvents {
    static final ThreadLocal<CraftItemFrame> current = new ThreadLocal<>();

    static String dispatch(LiveHost host, Player sender, byte[] data, int length) {
        var world = LiveHost.captured(host).world;
        if (current.get() != null || !(sender instanceof CraftPlayer player)
            || player.getWorld() != world || !host.ownsEntity(player)) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int action = input.readUnsignedByte(), face = input.readUnsignedByte(), glow = input.readUnsignedByte();
            int rotation = input.readUnsignedByte(), hand = input.readUnsignedByte(), id = input.readInt();
            var uuid = input.readUUID();
            int x = input.readInt(), y = input.readInt(), z = input.readInt();
            float damage = input.readFloat();
            var item = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            boolean occupied = action == 2 || action == 3;
            if (input.isReadable() || action > 4 || face > 5 || glow > 1 || hand > 1 || rotation > 7
                || id <= 0 || id == player.getEntityId() || !Float.isFinite(damage)
                || item.isEmpty() != (action == 4) || occupied && item.getCount() != 1
                || y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4))
                return "cancel";
            var direction = Direction.from3DDataValue(face);
            var at = new Location(world, x + .5 - direction.getStepX() * .46875,
                y + .5 - direction.getStepY() * .46875, z + .5 - direction.getStepZ() * .46875,
                face < 2 ? 0 : direction.get2DDataValue() * 90, -90 * direction.getStepY());
            var actor = snapshot(id, uuid, at, direction, glow == 1, rotation, occupied ? item : ItemStack.EMPTY, action != 0);
            current.set(actor);
            if (action == 0) {
                if (!item.is(glow == 1 ? Items.GLOW_ITEM_FRAME : Items.ITEM_FRAME)) return "cancel";
                var place = new HangingPlaceEvent(actor, player, world.getBlockAt(x, y, z), actor.getFacing(),
                    hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND, CraftItemStack.asBukkitCopy(item));
                host.manager.callEvent(place);
                return place.isCancelled() ? "cancel" : "allow";
            }
            if (action == 4) {
                var source = new CraftDamageSource(LifeEvents.source("player_attack", player));
                var hanging = new HangingBreakByEntityEvent(actor, player, source, HangingBreakEvent.RemoveCause.ENTITY);
                host.manager.callEvent(hanging);
                var breaking = new EntityBreakByEntityEvent(actor, player, source, EntityBreakEvent.RemoveCause.ENTITY);
                breaking.setCancelled(hanging.isCancelled());
                host.manager.callEvent(breaking);
                return breaking.isCancelled() ? "cancel" : "allow";
            }
            if (action == 2 && CraftEventFactory.handleNonLivingEntityDamageEvent(
                actor.getHandle(), LifeEvents.source("player_attack", player), damage, false)) return "cancel";
            var change = new PlayerItemFrameChangeEvent(player, actor, CraftItemStack.asBukkitCopy(item),
                action == 1 ? ItemFrameChangeAction.PLACE : action == 2 ? ItemFrameChangeAction.REMOVE : ItemFrameChangeAction.ROTATE);
            host.manager.callEvent(change);
            if (change.isCancelled()) return "cancel";
            long result = ItemChanges.encode(item, change.getItemStack());
            return result < 0 ? "cancel" : "item " + result;
        } finally {
            current.remove();
            input.release();
        }
    }

    static CraftItemFrame snapshot(int id, UUID uuid, Location at, Direction face, boolean glow,
                                            int rotation, ItemStack item, boolean placed) {
        ItemFrame handle = glow ? mock(GlowItemFrame.class, withSettings().stubOnly())
            : mock(ItemFrame.class, withSettings().stubOnly());
        CraftItemFrame frame = glow ? mock(CraftGlowItemFrame.class, withSettings().stubOnly())
            : mock(CraftItemFrame.class, withSettings().stubOnly());
        when(handle.getBukkitEntity()).thenReturn(frame);
        when(handle.getId()).thenReturn(id);
        when(handle.getUUID()).thenReturn(uuid);
        when(handle.getDirection()).thenReturn(face);
        when(handle.getRotation()).thenReturn(rotation);
        when(handle.getItem()).thenReturn(item);
        when(frame.getHandle()).thenReturn(handle);
        when(frame.getEntityId()).thenReturn(id);
        when(frame.getUniqueId()).thenReturn(uuid);
        when(frame.getType()).thenReturn(glow ? EntityType.GLOW_ITEM_FRAME : EntityType.ITEM_FRAME);
        when(frame.getWorld()).thenReturn(at.getWorld());
        when(frame.getLocation()).thenAnswer(call -> at.clone());
        when(frame.getX()).thenReturn(at.getX());
        when(frame.getY()).thenReturn(at.getY());
        when(frame.getZ()).thenReturn(at.getZ());
        when(frame.getYaw()).thenReturn(at.getYaw());
        when(frame.getPitch()).thenReturn(at.getPitch());
        when(frame.isValid()).thenAnswer(call -> placed && current.get() == frame);
        when(frame.isInWorld()).thenAnswer(call -> placed && current.get() == frame);
        when(frame.isVisible()).thenReturn(true);
        when(frame.getItemDropChance()).thenReturn(1.0F);
        when(frame.getFacing()).thenReturn(CraftBlock.notchToBlockFace(face));
        when(frame.getAttachedFace()).thenReturn(CraftBlock.notchToBlockFace(face.getOpposite()));
        when(frame.getItem()).thenAnswer(call -> CraftItemStack.asBukkitCopy(item));
        when(frame.getRotation()).thenReturn(Rotation.values()[rotation]);
        return frame;
    }
}
