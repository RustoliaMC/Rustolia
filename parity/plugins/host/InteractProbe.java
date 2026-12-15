import io.netty.buffer.Unpooled;
import java.util.concurrent.atomic.AtomicInteger;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Blocks;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.block.ChiseledBookshelf;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Player;
import org.bukkit.event.Event.Result;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.block.Action;
import org.bukkit.event.inventory.InventoryMoveItemEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.event.player.PlayerInteractEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

final class InteractProbe {
    private static Block block(LiveHost host, int x, int y, Material type) {
        var world = host.blocks.world;
        var block = mock(Block.class);
        when(world.getBlockAt(x, y, 3)).thenReturn(block);
        when(block.getWorld()).thenReturn(world);
        when(block.getType()).thenReturn(type);
        when(block.getX()).thenReturn(x);
        when(block.getY()).thenReturn(y);
        when(block.getZ()).thenReturn(3);
        when(block.getLocation()).thenAnswer(call -> new Location(world, x, y, 3));
        return block;
    }

    private static void shelf(RegistryFriendlyByteBuf input) {
        input.writeInt(4).writeZero(4);
        input.writeVarInt(1).writeVarInt(Item.getId(Items.BOOK)).writeVarInt(0).writeVarInt(0);
        input.writeByte(0);
    }

    static void run(LiveHost host) {
        var player = mock(Player.class);
        when(player.getWorld()).thenReturn(host.blocks.world);
        doReturn(true).when(host).ownsEntity(player);
        var shelf = block(host, 4, 64, Material.CHISELED_BOOKSHELF);
        when(shelf.getBlockData()).thenReturn(Blocks.CHISELED_BOOKSHELF.defaultBlockState().asBlockData());
        when(shelf.getState()).thenAnswer(call -> InteractEvents.shelf(shelf));
        var anchor = block(host, 6, 64, Material.RESPAWN_ANCHOR);
        when(anchor.getBlockData()).thenReturn(Blocks.RESPAWN_ANCHOR.defaultBlockState().asBlockData());
        var hopper = block(host, 4, 63, Material.HOPPER);
        when(hopper.getBlockData()).thenReturn(Blocks.HOPPER.defaultBlockState().asBlockData());
        var calls = new AtomicInteger();
        var plugin = host.manager.getPlugin("Foundation");
        host.manager.registerEvent(PlayerInteractEvent.class, new Listener() {}, EventPriority.NORMAL, (listener, raw) -> {
            var event = (PlayerInteractEvent) raw;
            if (event.getPlayer() != player || event.getAction() != Action.RIGHT_CLICK_BLOCK) return;
            if (event.getClickedBlock() == shelf) {
                var state = (ChiseledBookshelf) shelf.getState();
                if (state.getLastInteractedSlot() != 4 || state.getInventory().getItem(4).getType() != Material.BOOK
                    || state.getSlot(new Vector(.75, .75, 0)) != 0 || event.getInteractionPoint().getX() != 4.75
                    || event.getHand() != EquipmentSlot.HAND || event.getBlockFace() != BlockFace.NORTH
                    || event.getItem().getAmount() != 4) return;
                if (calls.incrementAndGet() == 1) event.setUseItemInHand(Result.DENY);
                else event.setCancelled(true);
            } else if (event.getClickedBlock() == anchor && event.getHand() == EquipmentSlot.OFF_HAND
                && event.getItem() == null && event.useInteractedBlock() == Result.DENY
                && event.useItemInHand() == Result.DENY) {
                calls.incrementAndGet();
                event.setUseItemInHand(Result.ALLOW);
            }
        }, plugin);
        host.manager.registerEvent(InventoryMoveItemEvent.class, new Listener() {}, EventPriority.NORMAL, (listener, raw) -> {
            var event = (InventoryMoveItemEvent) raw;
            var from = event.getSource();
            if (from.getType() == InventoryType.CHISELED_BOOKSHELF && from.getSize() == 6 && from.getMaxStackSize() == 1
                && from.getHolder() instanceof ChiseledBookshelf holder && holder.getLastInteractedSlot() == 4
                && from.getItem(4).getType() == Material.BOOK) {
                calls.incrementAndGet();
                event.setCancelled(true);
            }
        }, plugin);
        var data = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            data.writeInt(4).writeInt(64).writeInt(3).writeByte(2).writeByte(0).writeByte(0);
            data.writeDouble(.75).writeDouble(.75).writeDouble(0);
            data.writeVarInt(4).writeVarInt(Item.getId(Items.BOOK)).writeVarInt(0).writeVarInt(0);
            shelf(data);
            for (var expected : new String[] {"item", "cancel"}) {
                if (!expected.equals(InteractEvents.dispatch(host, player, data.array(), data.writerIndex()))
                    || InteractEvents.shelf(shelf) != null) throw new AssertionError("Shelf " + expected);
            }
            data.clear().writeInt(6).writeInt(64).writeInt(3).writeByte(1).writeByte(1).writeByte(3);
            data.writeDouble(.5).writeDouble(1).writeDouble(.5).writeByte(0);
            if (!"block".equals(InteractEvents.dispatch(host, player, data.array(), data.writerIndex()))) {
                throw new AssertionError("Anchor decision");
            }
            data.clear().writeByte(0).writeByte(4);
            data.writeByte(6).writeByte(0).writeInt(4).writeInt(64).writeInt(3);
            shelf(data);
            data.writeByte(5).writeByte(0).writeInt(4).writeInt(63).writeInt(3).writeZero(5);
            if (!"cancel".equals(host.environment(39, data.array(), data.writerIndex())) || calls.get() != 4) {
                throw new AssertionError("Shelf hopper decision");
            }
        } finally {
            data.release();
        }
        Bootstrap.realStdoutPrintln("INTERACT PROBE bookshelf, hopper and anchor decisions");
    }
}
