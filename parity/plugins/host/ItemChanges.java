import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import io.netty.handler.codec.EncoderException;
import io.papermc.paper.event.player.PlayerMapFilledEvent;
import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import net.minecraft.core.component.DataComponentType;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.codec.ByteBufCodecs;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerSwapHandItemsEvent;
import org.bukkit.event.player.PlayerEditBookEvent;
import org.bukkit.inventory.meta.BookMeta;

/** Encode item replacements for event decisions. */
final class ItemChanges {
    static long encode(ItemStack before, org.bukkit.inventory.ItemStack replacement) {
        var changed = CraftItemStack.asNMSCopy(replacement);
        if (ItemStack.matches(before, changed)) return 0;
        if (changed.isEmpty()) return 1;
        if (!changed.getComponentsPatch().isEmpty() || changed.getCount() > changed.getMaxStackSize()) return -1;
        return ((long) Item.getId(changed.getItem()) << 8) | changed.getCount();
    }

    static <T> void component(RegistryFriendlyByteBuf reply, ItemStack stack, DataComponentType<T> type) {
        DataComponentType.STREAM_CODEC.encode(reply, type);
        StreamCodec<RegistryFriendlyByteBuf, T> codec = type.streamCodec().cast();
        codec.apply(ByteBufCodecs.registryFriendlyLengthPrefixed(4090)).encode(reply, stack.get(type));
    }

    static String consume(ItemStack before, org.bukkit.inventory.ItemStack replacement) {
        return changedStack(before, CraftItemStack.asNMSCopy(replacement));
    }

    private static String changedStack(ItemStack before, ItemStack changed) {
        if (ItemStack.matches(before, changed)) return "0";
        if (changed.isEmpty()) return "1";
        if (changed.getCount() > changed.getMaxStackSize()) return null;
        try {
            return "stack:" + ByteBufUtil.hexDump(PlayerInventoryView.stackPayload(changed));
        } catch (IllegalArgumentException | EncoderException unsupported) {
            return null;
        }
    }

    static String editBook(PaperPluginManagerImpl manager, Player player, byte[] input, int length) {
        var buffer = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(input, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            int slot = buffer.readUnsignedByte();
            var original = ItemStack.STREAM_CODEC.decode(buffer);
            var proposal = ItemStack.STREAM_CODEC.decode(buffer);
            boolean signing = proposal.is(Items.WRITTEN_BOOK);
            if (buffer.isReadable() || (slot > 8 && slot != 40) || !original.is(Items.WRITABLE_BOOK)
                || (!signing && !proposal.is(Items.WRITABLE_BOOK)) || original.getCount() != 1
                || proposal.getCount() != 1) return "cancel";
            var previous = (BookMeta) CraftItemStack.getItemMeta(original);
            var proposed = (BookMeta) CraftItemStack.getItemMeta(proposal);
            var event = new PlayerEditBookEvent(player, slot == 40 ? -1 : slot, previous, proposed, signing);
            manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            var meta = event.getNewBookMeta();
            if (event.isSigning() == signing && proposed.equals(meta)) return "allow";
            var changed = original.copy();
            if (event.isSigning()) changed.setItem(Items.WRITTEN_BOOK);
            if (!CraftItemStack.setItemMeta(changed, meta)) return "cancel";
            String result = changedStack(ItemStack.EMPTY, changed);
            return result == null ? "cancel" : "book " + result;
        } finally {
            buffer.release();
        }
    }

    static String fillMap(PaperPluginManagerImpl manager, Player player, byte[] input, int length) {
        var registry = CraftRegistry.getMinecraftRegistry();
        var buffer = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(input, 0, length), registry);
        try {
            var original = ItemStack.STREAM_CODEC.decode(buffer);
            var created = ItemStack.STREAM_CODEC.decode(buffer);
            var id = created.get(DataComponents.MAP_ID);
            if (buffer.isReadable() || !original.is(Items.MAP) || !created.is(Items.FILLED_MAP)
                || created.getCount() != 1 || id == null) throw new IllegalStateException("Bad map input");
            var event = new PlayerMapFilledEvent(player, CraftItemStack.asBukkitCopy(original),
                CraftItemStack.asBukkitCopy(created));
            manager.callEvent(event);
            var changed = CraftItemStack.asNMSCopy(event.getCreatedMap());
            if (ItemStack.matches(created, changed) || !changed.is(Items.FILLED_MAP)
                || !id.equals(changed.get(DataComponents.MAP_ID)) || changed.getCount() > changed.getMaxStackSize()) {
                return "allow";
            }
            // One bounded decision line. Rust validates the whole component
            // patch using the same delimited codec as creative slot edits.
            var reply = new RegistryFriendlyByteBuf(Unpooled.buffer(128, 4090), registry);
            try {
                // The full patch encoder initializes the server's outbound
                // item obfuscation service. This host has no MinecraftServer.
                var patch = changed.getComponentsPatch();
                reply.writeVarInt(patch.size()).writeVarInt(0);
                for (var type : patch.map.keySet()) {
                    if (changed.get(type) == null || (type != DataComponents.MAP_ID
                        && type != DataComponents.CUSTOM_NAME && type != DataComponents.REPAIR_COST
                        && type != DataComponents.ENCHANTMENTS)) return "allow";
                    component(reply, changed, type);
                }
                return "map " + changed.getCount() + " " + ByteBufUtil.hexDump(reply);
            } catch (IndexOutOfBoundsException | EncoderException unsupported) {
                return "allow";
            } finally {
                reply.release();
            }
        } finally {
            buffer.release();
        }
    }

    static String swap(PaperPluginManagerImpl manager, Player player, byte[] input, int length) {
        var buffer = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(input, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            var main = ItemStack.OPTIONAL_STREAM_CODEC.decode(buffer);
            var off = ItemStack.OPTIONAL_STREAM_CODEC.decode(buffer);
            if (buffer.isReadable()) throw new IllegalStateException("Extra hand data");
            var event = new PlayerSwapHandItemsEvent(player,
                CraftItemStack.asBukkitCopy(main), CraftItemStack.asBukkitCopy(off));
            manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            String left = changedStack(main, CraftItemStack.asNMSCopy(event.getMainHandItem()));
            String right = changedStack(off, CraftItemStack.asNMSCopy(event.getOffHandItem()));
            if (left == null || right == null) return "cancel";
            if (left.equals("0") && right.equals("0")) return "allow";
            return "swap " + left + " " + right;
        } finally {
            buffer.release();
        }
    }
}
