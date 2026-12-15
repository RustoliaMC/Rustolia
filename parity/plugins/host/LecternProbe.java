import io.netty.buffer.Unpooled;
import io.papermc.paper.event.player.PlayerInsertLecternBookEvent;
import io.papermc.paper.event.player.PlayerLecternPageChangeEvent;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.network.Filterable;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.component.WritableBookContent;
import net.minecraft.world.level.block.Blocks;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Player;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.event.player.PlayerTakeLecternBookEvent;
import static org.mockito.Mockito.*;

final class LecternProbe {
    static void run(LiveHost host) {
        var world = host.blocks.world;
        var player = mock(Player.class);
        when(player.getWorld()).thenReturn(world);
        doReturn(true).when(host).ownsEntity(player);
        var block = mock(Block.class);
        when(world.getBlockAt(5, 64, 2)).thenReturn(block);
        when(block.getWorld()).thenReturn(world);
        when(block.getX()).thenReturn(5);
        when(block.getY()).thenReturn(64);
        when(block.getZ()).thenReturn(2);
        when(block.getLocation()).thenReturn(new Location(world, 5, 64, 2));
        var state = (org.bukkit.block.data.type.Lectern) Blocks.LECTERN.defaultBlockState().asBlockData();
        when(block.getBlockData()).thenReturn(state);
        when(block.getState()).thenAnswer(call -> LecternEvents.snapshot(block));
        var calls = new AtomicInteger();
        var plugin = host.manager.getPlugin("Foundation");
        host.manager.registerEvent(PlayerInsertLecternBookEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerInsertLecternBookEvent) raw;
                if (event.getPlayer() != player || event.getBlock() != block
                    || !event.getLectern().getInventory().isEmpty() || event.getBook().getAmount() != 1) return;
                if (calls.incrementAndGet() == 1) event.setCancelled(true);
                else {
                    var book = new ItemStack(Items.WRITABLE_BOOK);
                    book.set(DataComponents.WRITABLE_BOOK_CONTENT, new WritableBookContent(List.of(Filterable.passThrough("Leaf"))));
                    event.setBook(CraftItemStack.asBukkitCopy(book));
                }
            }, plugin);
        host.manager.registerEvent(PlayerLecternPageChangeEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerLecternPageChangeEvent) raw;
                boolean left = event.getPageChangeDirection() == PlayerLecternPageChangeEvent.PageChangeDirection.LEFT;
                if (event.getPlayer() != player || event.getOldPage() != 0 || event.getNewPage() != (left ? -1 : 1)
                    || event.getLectern().getPage() != 0 || event.getInventory().getType() != InventoryType.LECTERN
                    || event.getBook().getType() != Material.WRITABLE_BOOK) return;
                calls.incrementAndGet();
                if (left) event.setCancelled(true);
                else event.setNewPage(12);
            }, plugin);
        host.manager.registerEvent(PlayerTakeLecternBookEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerTakeLecternBookEvent) raw;
                if (event.getPlayer() != player || event.getLectern().getBlock() != block
                    || event.getInventory().getMaxStackSize() != 1 || event.getBook().getType() != Material.WRITABLE_BOOK) return;
                event.setCancelled(calls.incrementAndGet() == 5);
            }, plugin);

        var input = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            input.writeInt(5).writeInt(64).writeInt(2).writeByte(0).writeInt(0);
            input.writeVarInt(1).writeVarInt(Item.getId(Items.WRITABLE_BOOK)).writeVarInt(0).writeVarInt(0);
            int[] buttons = {0, 0, 1, 2, 3, 3};
            String[] replies = {"cancel", "writable ", "cancel", "page 12", "cancel", "allow"};
            for (int i = 0; i < buttons.length; i++) {
                int button = buttons[i];
                state.setHasBook(button != 0);
                input.setByte(12, button);
                int action = button == 0 ? 48 : button == 3 ? 46 : 47;
                var result = LecternEvents.dispatch(host, player, action, input.array(), input.writerIndex());
                if (!(i == 1 ? result.startsWith(replies[i]) : result.equals(replies[i]))
                    || calls.get() != i + 1 || LecternEvents.snapshot(block) != null) throw new AssertionError("Lectern " + result);
            }
            input.setInt(0, 16);
            if (!"cancel".equals(LecternEvents.dispatch(host, player, 46, input.array(), input.writerIndex()))
                || calls.get() != 6) throw new AssertionError("Lectern owner");
        } finally {
            input.release();
        }
        Bootstrap.realStdoutPrintln("LECTERN PROBE insertion, page edits and take veto");
    }
}
