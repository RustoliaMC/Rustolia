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

/** Keep component-bearing originals intact. Reject unsupported changes as a unit. */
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

    // A consumed stack and its optional hand replacement share a single decision line.
    // Leave unchanged originals in Rust, including components this adapter cannot encode.
    static String consume(ItemStack before, org.bukkit.inventory.ItemStack replacement) {
        var changed = CraftItemStack.asNMSCopy(replacement);
        return changedStack(before, changed);
    }

    static String changedStack(ItemStack before, ItemStack changed) {
        if (ItemStack.matches(before, changed)) return "0";
        if (changed.isEmpty()) return "1";
        if (changed.getCount() > changed.getMaxStackSize()) return null;
        String value = Long.toString(((long) Item.getId(changed.getItem()) << 8) | changed.getCount());
        var patch = changed.getComponentsPatch();
        if (patch.isEmpty()) return value;
        if (patch.size() > 16) return null;
        var reply = new RegistryFriendlyByteBuf(Unpooled.buffer(128, 4090), CraftRegistry.getMinecraftRegistry());
        try {
            reply.writeVarInt(patch.size()).writeVarInt(0);
            for (var type : patch.map.keySet()) {
                if (changed.get(type) == null || (type != DataComponents.FOOD
                    && type != DataComponents.CONSUMABLE && type != DataComponents.USE_REMAINDER
                    && type != DataComponents.USE_COOLDOWN && type != DataComponents.USE_EFFECTS
                    && type != DataComponents.POTION_CONTENTS && type != DataComponents.POTION_DURATION_SCALE
                    && type != DataComponents.OMINOUS_BOTTLE_AMPLIFIER && type != DataComponents.SUSPICIOUS_STEW_EFFECTS
                    && type != DataComponents.INSTRUMENT && type != DataComponents.CUSTOM_NAME
                    && type != DataComponents.WRITABLE_BOOK_CONTENT && type != DataComponents.WRITTEN_BOOK_CONTENT
                    && type != DataComponents.LORE
                    && type != DataComponents.ENCHANTMENTS && type != DataComponents.DAMAGE)) return null;
                component(reply, changed, type);
            }
            return value + ":" + ByteBufUtil.hexDump(reply);
        } catch (IndexOutOfBoundsException | EncoderException unsupported) {
            return null;
        } finally {
            reply.release();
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
            // Most edits pass through. Do not impose the reply budget on the
            // original packet's longer, already validated page set.
            if (event.isSigning() == signing && proposed.equals(meta)) return "allow";
            var changed = original.copy();
            if (event.isSigning()) changed.setItem(Items.WRITTEN_BOOK);
            if (!CraftItemStack.setItemMeta(changed, meta)) return "cancel";
            String result = changedStack(ItemStack.EMPTY, changed);
            return result == null || result.length() > 8187 ? "cancel" : "book " + result;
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
            long left = encode(main, event.getMainHandItem());
            long right = encode(off, event.getOffHandItem());
            if (left < 0 || right < 0) return "cancel";
            if (left == 0 && right == 0) return "allow";
            return "swap " + left + " " + right;
        } finally {
            buffer.release();
        }
    }
}
