import io.netty.buffer.Unpooled;
import java.util.ArrayList;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.EndPortalFrameBlock;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Player;
import org.bukkit.event.block.BlockMultiPlaceEvent;
import org.bukkit.inventory.EquipmentSlot;

/** A listener sees the filled frame and new portal blocks through live
 * lookups while getReplacedBlockStates retains each original snapshot. */
final class EyeEvents {
    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (!host.ownsEntity(player)) return "cancel";
        var world = player.getWorld();
        var level = host.worlds.level(host.worlds.index(world));
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int hand = input.readUnsignedByte(), count = input.readUnsignedByte();
            if (hand > 1 || count < 2 || count > 10 || input.readableBytes() <= count * 16) return "cancel";
            var replaced = new ArrayList<org.bukkit.block.BlockState>(count);
            for (int i = 0; i < count; i++) {
                int x = input.readInt(), y = input.readInt(), z = input.readInt(), id = input.readInt();
                if (y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4))
                    return "cancel";
                var old = Block.stateById(id);
                if (Block.getId(old) != id) return "cancel";
                var block = world.getBlockAt(x, y, z);
                var next = ((CraftBlockData) block.getBlockData()).getState();
                if (i == 0) {
                    if (!old.is(Blocks.END_PORTAL_FRAME) || old.getValue(EndPortalFrameBlock.HAS_EYE)
                        || old.setValue(EndPortalFrameBlock.HAS_EYE, true) != next) return "cancel";
                } else if (!next.is(Blocks.END_PORTAL)) return "cancel";
                replaced.add(level.snapshot(block, old));
            }
            var eye = ItemStack.STREAM_CODEC.decode(input);
            if (input.isReadable() || !eye.is(Items.ENDER_EYE)) return "cancel";
            var event = new BlockMultiPlaceEvent(replaced, replaced.getFirst().getBlock(),
                CraftItemStack.asBukkitCopy(eye), player, true,
                hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND);
            host.manager.callEvent(event);
            return event.isCancelled() || !event.canBuild()
                || !ItemStack.matches(eye, CraftItemStack.asNMSCopy(event.getItemInHand())) ? "cancel" : "allow";
        } finally {
            input.release();
        }
    }
}
