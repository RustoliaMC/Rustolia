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
import org.bukkit.block.Hopper;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.inventory.InventoryMoveItemEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.event.inventory.InventoryPickupItemEvent;
import org.bukkit.inventory.DoubleChestInventory;
import static org.mockito.Mockito.*;

/** Exercise the owner callback independently of the hopper tick clock. */
final class HopperProbe {
    private static void block(LiveHost host, int x, int y, Material type) {
        var world = host.blocks.world;
        var block = mock(Block.class);
        when(world.getBlockAt(x, y, 2)).thenReturn(block);
        when(block.getWorld()).thenReturn(world);
        when(block.getType()).thenReturn(type);
        var state = type == Material.HOPPER ? Blocks.HOPPER.defaultBlockState() : Blocks.CHEST.defaultBlockState();
        when(block.getBlockData()).thenReturn(state.asBlockData());
        when(block.getX()).thenReturn(x);
        when(block.getY()).thenReturn(y);
        when(block.getZ()).thenReturn(2);
        when(block.getLocation()).thenAnswer(call -> new Location(world, x, y, 2));
    }

    private static void inventory(RegistryFriendlyByteBuf bytes, int y, int slot) {
        int count = y == 64 ? 5 : y == 65 ? 54 : 27;
        bytes.writeByte(count).writeBoolean(count == 54).writeInt(1).writeInt(y).writeInt(2);
        if (count == 54) bytes.writeInt(2).writeInt(y).writeInt(2);
        for (int i = 0; i < count; i++) {
            if (i == slot) {
                bytes.writeVarInt(1).writeVarInt(Item.getId(Items.STONE)).writeVarInt(0).writeVarInt(0);
            } else bytes.writeByte(0);
        }
    }

    private static void pickup(LiveHost host, RegistryFriendlyByteBuf bytes) {
        var calls = new AtomicInteger();
        host.manager.registerEvent(InventoryPickupItemEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (InventoryPickupItemEvent) raw;
                var item = event.getItem();
                if (!host.isPrimaryThread() || !host.ownsEntity(item) || !item.isValid()
                    || item.getEntityId() != 17 || item.getPickupDelay() != 35 || item.getItemStack().getAmount() != 4
                    || !(event.getInventory().getHolder() instanceof Hopper hopper) || hopper.getY() != 64
                    || event.getInventory().getItem(3).getType() != Material.STONE) return;
                switch (calls.incrementAndGet()) {
                    case 1 -> event.setCancelled(true);
                    case 3 -> item.getItemStack().setAmount(3);
                }
            }, host.manager.getPlugin("Foundation"));
        bytes.clear();
        inventory(bytes, 64, 3);
        bytes.writeInt(17).writeLong(1).writeLong(2);
        int coordinate = bytes.writerIndex();
        bytes.writeDouble(1.5).writeDouble(65).writeDouble(2.5);
        bytes.writeDouble(0).writeDouble(-0.1).writeDouble(0);
        bytes.writeShort(35).writeBoolean(false).writeBoolean(false);
        bytes.writeVarInt(4).writeVarInt(Item.getId(Items.EMERALD)).writeVarInt(0).writeVarInt(0);
        for (String expected : new String[] {"cancel", "allow", "cancel"}) {
            if (!expected.equals(host.environment(43, bytes.array(), bytes.writerIndex()))
                || HopperEvents.current.get() != null) throw new AssertionError("Hopper item decision " + expected);
        }
        bytes.setDouble(coordinate, 16.01);
        if (!"cancel".equals(host.environment(43, bytes.array(), bytes.writerIndex())) || calls.get() != 3) {
            throw new AssertionError("Hopper pickup outside owner");
        }
    }

    static void run(LiveHost host) {
        block(host, 1, 64, Material.HOPPER);
        block(host, 1, 63, Material.CHEST);
        block(host, 1, 65, Material.CHEST);
        block(host, 2, 65, Material.CHEST);
        var calls = new AtomicInteger();
        var mirrors = new AtomicInteger();
        host.manager.registerEvent(InventoryMoveItemEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (InventoryMoveItemEvent) raw;
                var source = event.getSource();
                boolean push = event.getInitiator() == source;
                if (!host.isPrimaryThread() || event.getInitiator().getType() != InventoryType.HOPPER
                    || !(event.getInitiator().getHolder() instanceof Hopper hopper) || hopper.getY() != 64
                    || !event.getDestination().isEmpty() || source.getItem(push ? 0 : 29).getAmount() != 1) return;
                if (!push && (!(source instanceof DoubleChestInventory chest) || chest.getLocation().getX() != 1.5
                    || chest.getLeftSide().getLocation().getX() != 1 || chest.getRightSide().getItem(2).getType() != Material.STONE
                    || chest.getContents().length != 54)) return;
                if (calls.get() == 0) {
                    calls.incrementAndGet();
                    return;
                }
                if (event.getItem().getType() != Material.STONE) return;
                switch (calls.incrementAndGet()) {
                    case 3 -> event.setCancelled(true);
                    case 4, 5 -> event.setItem(CraftItemStack.asBukkitCopy(
                        new net.minecraft.world.item.ItemStack(Items.DIAMOND, calls.get() - 3)));
                    case 6, 7, 8 -> {
                        event.getItem().setType(Material.DIAMOND);
                        if (source.getItem(push ? 0 : 29).getType() == Material.DIAMOND) mirrors.incrementAndGet();
                        if (calls.get() != 6) event.setItem(CraftItemStack.asBukkitCopy(
                            new net.minecraft.world.item.ItemStack(Items.EMERALD)));
                        if (calls.get() == 8) event.setCancelled(true);
                    }
                }
            }, host.manager.getPlugin("Foundation"));
        long replacement = ((long) Item.getId(Items.DIAMOND) << 8) | 1;
        long emerald = ((long) Item.getId(Items.EMERALD) << 8) | 1;
        String mirror = "mirror " + replacement + " ";
        var bytes = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            for (String expected : new String[] {"skip", "allow", "cancel", "replace " + replacement, "cancel",
                    mirror + "0 false", mirror + emerald + " false", mirror + "0 true"}) {
                boolean push = calls.get() < 3 || calls.get() == 5;
                int slot = push ? 0 : 29;
                bytes.clear().writeBoolean(push).writeByte(slot);
                inventory(bytes, push ? 64 : 65, slot);
                inventory(bytes, push ? 63 : 64, -1);
                var reply = host.environment(39, bytes.array(), bytes.writerIndex());
                if (!expected.equals(reply)) throw new AssertionError("Hopper expected " + expected + " got " + reply);
            }
            bytes.setInt(4, 16);
            if (!"cancel".equals(host.environment(39, bytes.array(), bytes.writerIndex()))
                || calls.get() != 8 || mirrors.get() != 3) {
                throw new AssertionError("Hopper owner scope or source mirror");
            }
            pickup(host, bytes);
        } finally {
            bytes.release();
        }
        Bootstrap.realStdoutPrintln("HOPPER PROBE push, pull, double chest, skip, veto and replacement");
    }
}
