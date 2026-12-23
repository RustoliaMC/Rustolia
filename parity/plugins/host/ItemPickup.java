import io.netty.buffer.Unpooled;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.EntityPickupItemEvent;
import org.bukkit.event.player.PlayerAttemptPickupItemEvent;
import org.bukkit.event.player.PlayerPickupItemEvent;

/** ItemEntity.playerTouch dispatch order. The attempted stack is the whole
 * stack. The legacy and entity events see the amount the inventory can hold. */
final class ItemPickup {
    @SuppressWarnings("deprecation")
    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        var bytes = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int remaining = bytes.readUnsignedByte();
            var drop = new GroundItemView(bytes, GroundItemView.eventWorld(host, bytes), true);
            var item = drop.view;
            int size = drop.original.getCount();
            if (bytes.isReadable() || remaining > size) throw new IllegalStateException("Invalid pickup");
            var attempt = new PlayerAttemptPickupItemEvent(player, item, remaining);
            host.manager.callEvent(attempt);
            if (attempt.isCancelled()) return drop.reply("cancel", attempt.getFlyAtPlayer(), 0);
            if (remaining == size || item.getPickupDelay() > 0) return drop.reply("pickup", false, 0);
            drop.temporaryCount(size - remaining);
            var legacy = new PlayerPickupItemEvent(player, item, remaining);
            legacy.setCancelled(!player.getCanPickupItems());
            host.manager.callEvent(legacy);
            if (legacy.isCancelled()) return drop.reply("cancel", legacy.getFlyAtPlayer(), 0);
            var event = new EntityPickupItemEvent(player, item, remaining);
            event.setCancelled(!player.getCanPickupItems());
            host.manager.callEvent(event);
            if (event.isCancelled()) return drop.reply("cancel", false, 0);
            drop.temporaryCount(size);
            long change = drop.change();
            if (change < 0 || change == 1) return drop.reply("cancel", false, 0);
            return drop.reply("pickup", legacy.getFlyAtPlayer(), change);
        } finally {
            bytes.release();
        }
    }
}
