import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import io.netty.handler.codec.DecoderException;
import io.netty.handler.codec.EncoderException;
import io.papermc.paper.event.player.PlayerInsertLecternBookEvent;
import io.papermc.paper.event.player.PlayerLecternPageChangeEvent;
import io.papermc.paper.event.player.PlayerLecternPageChangeEvent.PageChangeDirection;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import org.bukkit.block.Block;
import org.bukkit.block.Lectern;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerTakeLecternBookEvent;
import org.bukkit.inventory.LecternInventory;

/** LecternMenu buttons and LecternBlock.placeBook share a scoped, read-only
 * view of the original block. The inserted book is a separate proposal. */
final class LecternEvents {
    private static final ThreadLocal<LecternInventory> current = new ThreadLocal<>();

    static boolean validLength(int length) {
        return length > 4 * Integer.BYTES + 1 && length <= 256 * 1024;
    }

    static Lectern snapshot(Block block) {
        var inventory = current.get();
        if (inventory == null) return null;
        var at = inventory.getLocation();
        if (at.getWorld() != block.getWorld() || at.getBlockX() != block.getX()
            || at.getBlockY() != block.getY() || at.getBlockZ() != block.getZ()) return null;
        return inventory.getHolder();
    }

    private static boolean supported(ItemStack book) {
        return !book.isEmpty() && book.getCount() <= book.getMaxStackSize()
            && ((book.is(Items.WRITABLE_BOOK) && book.has(DataComponents.WRITABLE_BOOK_CONTENT))
                || (book.is(Items.WRITTEN_BOOK) && book.has(DataComponents.WRITTEN_BOOK_CONTENT)));
    }

    static String dispatch(LiveHost host, Player player, int action, byte[] data, int length) {
        if (!validLength(length) || data.length < length || current.get() != null || !host.ownsEntity(player)) {
            return "cancel";
        }
        var bytes = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            var world = player.getWorld();
            int x = bytes.readInt(), y = bytes.readInt(), z = bytes.readInt();
            int button = bytes.readUnsignedByte(), page = bytes.readInt();
            boolean insert = action == 48;
            if (button > 3 || action != (button == 0 ? 48 : button == 3 ? 46 : 47)
                || (insert && page != 0) || page < -1 || y < world.getMinHeight() || y >= world.getMaxHeight()
                || !host.owns(world, x >> 4, z >> 4)) return "cancel";
            var block = world.getBlockAt(x, y, z);
            if (block == null || block.getWorld() != world || block.getX() != x
                || block.getY() != y || block.getZ() != z
                || !(block.getBlockData() instanceof org.bukkit.block.data.type.Lectern state)
                || state.hasBook() == insert) return "cancel";
            var book = ItemStack.STREAM_CODEC.decode(bytes);
            if (bytes.isReadable() || !supported(book) || (insert && book.getCount() != 1)) return "cancel";
            var inventory = HopperEvents.lectern(block, insert ? ItemStack.EMPTY : book, page);
            current.set(inventory);
            if (insert) {
                var event = new PlayerInsertLecternBookEvent(player, block, CraftItemStack.asBukkitCopy(book));
                host.manager.callEvent(event);
                if (event.isCancelled()) return "cancel";
                var changed = CraftItemStack.asNMSCopy(event.getBook());
                return ItemStack.matches(book, changed) ? "allow" : replacement(changed);
            }
            if (button == 3) {
                var event = new PlayerTakeLecternBookEvent(player, inventory, inventory.getHolder());
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            var event = new PlayerLecternPageChangeEvent(player, inventory, inventory.getHolder(), inventory.getBook(),
                button == 1 ? PageChangeDirection.LEFT : PageChangeDirection.RIGHT, page, button == 1 ? page - 1 : page + 1);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "page " + event.getNewPage();
        } catch (IndexOutOfBoundsException | IllegalArgumentException | DecoderException malformed) {
            return "cancel";
        } finally {
            current.remove();
            bytes.release();
        }
    }

    private static String replacement(ItemStack book) {
        if (!supported(book) || book.getCount() != 1) return "cancel";
        // Bound the hex decision to a single response. Rust validates the
        // delimited patch, including literal pages, before replacing anything.
        var output = new RegistryFriendlyByteBuf(Unpooled.buffer(128, 4090), CraftRegistry.getMinecraftRegistry());
        try {
            var patch = book.getComponentsPatch();
            output.writeVarInt(patch.size()).writeVarInt(0);
            for (var type : patch.map.keySet()) {
                if (book.get(type) == null || (type != DataComponents.WRITABLE_BOOK_CONTENT
                    && type != DataComponents.WRITTEN_BOOK_CONTENT && type != DataComponents.CUSTOM_NAME)) return "cancel";
                ItemChanges.component(output, book, type);
            }
            return (book.is(Items.WRITTEN_BOOK) ? "written " : "writable ") + ByteBufUtil.hexDump(output);
        } catch (IndexOutOfBoundsException | IllegalArgumentException | EncoderException unsupported) {
            return "cancel";
        } finally {
            output.release();
        }
    }
}
