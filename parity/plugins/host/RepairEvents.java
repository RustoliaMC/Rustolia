import com.destroystokyo.paper.event.block.AnvilDamagedEvent;
import io.netty.buffer.Unpooled;
import io.netty.handler.codec.DecoderException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.List;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.inventory.AnvilMenu;
import net.minecraft.world.level.block.AnvilBlock;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Player;
import org.bukkit.event.block.BlockExpEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.AnvilInventory;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.view.AnvilView;

/** Views are scoped to onTake. Only the event outcome can change native state. */
final class RepairEvents {
    private static final ThreadLocal<AnvilView> current = new ThreadLocal<>();

    static AnvilView view(Player player) {
        var view = current.get();
        return view != null && view.getPlayer() == player ? view : null;
    }

    static String grindstone(LiveHost host, byte[] data, int length) {
        var input = ByteBuffer.wrap(data, 0, length);
        int x = input.getInt(), y = input.getInt(), z = input.getInt();
        var world = LiveHost.captured(host).world;
        if (y < world.getMinHeight() || y >= world.getMaxHeight()
            || !host.owns(world, x >> 4, z >> 4)) return "cancel";
        var block = world.getBlockAt(x, y, z);
        if (block.getType() != Material.GRINDSTONE) return "cancel";
        var event = new BlockExpEvent(block, input.getInt());
        host.manager.callEvent(event);
        return "xp " + event.getExpToDrop();
    }

    private static ItemStack item(ItemStack[] slots, int index) {
        return slots[index] == null ? null : slots[index].clone();
    }

    private static int convert(int slot) {
        if (slot < 0 || slot >= 39) throw new IndexOutOfBoundsException(slot);
        if (slot < 3) return slot;
        return slot < 30 ? slot + 6 : slot - 30;
    }

    private static AnvilView create(Player player, Block block, ItemStack[] slots, String name, int amount) {
        var inventory = RustWorld.adapter(AnvilInventory.class, (proxy, method, args) -> switch (method.getName()) {
            case "getType" -> InventoryType.ANVIL;
            case "getLocation" -> block.getLocation();
            case "getViewers" -> List.of(player);
            case "getHolder" -> null;
            case "getSize" -> slots.length;
            case "getMaxStackSize" -> net.minecraft.world.Container.MAX_STACK;
            case "getItem" -> item(slots, (int) args[0]);
            case "getFirstItem" -> item(slots, 0);
            case "getSecondItem" -> item(slots, 1);
            case "getResult" -> item(slots, 2);
            case "getContents", "getStorageContents" -> new ItemStack[]{item(slots, 0), item(slots, 1), item(slots, 2)};
            case "isEmpty" -> slots[0] == null && slots[1] == null && slots[2] == null;
            case "getRenameText" -> name;
            case "getRepairCostAmount" -> amount;
            case "getRepairCost" -> AnvilMenu.DEFAULT_DENIED_COST;
            case "getMaximumRepairCost" -> 40;
            default -> throw new UnsupportedOperationException(method.toString());
        });
        return RustWorld.adapter(AnvilView.class, (proxy, method, args) -> switch (method.getName()) {
            case "getType" -> InventoryType.ANVIL;
            case "getPlayer" -> player;
            case "getTopInventory" -> inventory;
            case "getBottomInventory" -> player.getInventory();
            case "getRenameText" -> name;
            case "getRepairItemCountCost" -> amount;
            case "getRepairCost" -> AnvilMenu.DEFAULT_DENIED_COST;
            case "getMaximumRepairCost" -> 40;
            case "bypassesEnchantmentLevelRestriction" -> false;
            case "countSlots" -> 39;
            case "convertSlot" -> convert((int) args[0]);
            case "getInventory" -> {
                int raw = (int) args[0];
                yield raw < 0 ? null : raw < 3 ? inventory : player.getInventory();
            }
            case "getItem" -> {
                int raw = (int) args[0];
                yield raw < 0 ? null : raw < 3 ? item(slots, raw) : player.getInventory().getItem(convert(raw));
            }
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }

    static String anvil(LiveHost host, Player player, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int x = input.readInt(), y = input.readInt(), z = input.readInt();
            var world = LiveHost.captured(host).world;
            if (player.getWorld() != world || y < world.getMinHeight() || y >= world.getMaxHeight()
                || !host.owns(world, x >> 4, z >> 4)) return "cancel";
            var block = world.getBlockAt(x, y, z);
            var state = ((CraftBlockData) block.getBlockData()).getState();
            if (!(state.getBlock() instanceof AnvilBlock)) return "cancel";
            var damaged = AnvilBlock.damage(state);
            int proposed = input.readUnsignedByte(), amount = input.readInt(), size = input.readInt();
            if (amount < 0 || size < -1 || size > input.readableBytes()) return "cancel";
            String name = size < 0 ? null : input.readCharSequence(size, StandardCharsets.UTF_8).toString();
            var slots = new ItemStack[3];
            for (int i = 0; i < slots.length; i++) {
                var stack = net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
                if (!stack.isEmpty()) slots[i] = CraftItemStack.asBukkitCopy(stack);
            }
            if (input.isReadable()) return "cancel";
            var view = create(player, block, slots, name, amount);
            var event = new AnvilDamagedEvent(view, damaged == null ? null : damaged.asBlockData());
            if (event.getDamageState().ordinal() != proposed) return "cancel";
            current.set(view);
            host.manager.callEvent(event);
            return event.isCancelled() || event.getDamageState() == null
                ? "cancel" : "damage " + event.getDamageState().ordinal();
        } catch (IndexOutOfBoundsException | IllegalArgumentException | DecoderException malformed) {
            return "cancel";
        } finally {
            current.remove();
            input.release();
        }
    }
}
