import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.item.ItemStack;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.inventory.CraftItemType;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerBucketEmptyEvent;
import org.bukkit.event.player.PlayerBucketEvent;
import org.bukkit.event.player.PlayerBucketFillEvent;
import org.bukkit.inventory.EquipmentSlot;

/** CraftEventFactory's bucket fields on owner-scoped, read-only blocks.
 * Listener changes to the result are applied by the native inventory code. */
final class BucketEvents {
    static long dispatch(PaperPluginManagerImpl manager, Player player, Block target, Block clicked,
                         int faceId, int handFlags, int heldId, int resultId) {
        // A cow supplies no hit direction. CraftBlock maps null to SELF.
        var face = CraftBlock.notchToBlockFace(faceId == -1 ? null : Direction.from3DDataValue(faceId));
        var hand = (handFlags & 1) != 0 ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND;
        var bucket = CraftItemType.minecraftToBukkit(BuiltInRegistries.ITEM.byId(heldId));
        var before = new ItemStack(BuiltInRegistries.ITEM.byId(resultId));
        var result = CraftItemStack.asBukkitCopy(before);
        PlayerBucketEvent event = bucket == Material.BUCKET
            ? new PlayerBucketFillEvent(player, target, clicked, face, bucket, result, hand)
            : new PlayerBucketEmptyEvent(player, target, clicked, face, bucket, result, hand);
        event.setCancelled((handFlags & 2) != 0);
        manager.callEvent(event);
        return event.isCancelled() ? -1 : ItemChanges.encode(before, event.getItemStack());
    }
}
