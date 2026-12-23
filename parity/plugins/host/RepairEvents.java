import com.destroystokyo.paper.event.block.AnvilDamagedEvent;
import io.netty.buffer.Unpooled;
import io.netty.handler.codec.DecoderException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.List;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.SimpleContainer;
import net.minecraft.world.level.block.AnvilBlock;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.craftbukkit.inventory.CraftInventoryAnvil;
import org.bukkit.entity.HumanEntity;
import org.bukkit.entity.Player;
import org.bukkit.event.block.BlockExpEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.AnvilInventory;
import org.bukkit.inventory.view.AnvilView;

/** The anvil damage callback runs after the repair has been paid. */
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

    private static final class RepairData {
        final String name;
        int amount, cost, maximum;
        boolean bypass;

        RepairData(String name, int amount, int cost, int maximum, boolean bypass) {
            this.name = name;
            this.amount = amount;
            this.cost = cost;
            this.maximum = maximum;
            this.bypass = bypass;
        }
    }

    @SuppressWarnings("removal")
    private static AnvilInventory inventory(Player player, Block block, EventMenu.State state, RepairData data) {
        var inputs = new SimpleContainer(2);
        var result = new SimpleContainer(1);
        state.fill(inputs, 0, 2);
        state.fill(result, 2, 1);
        return new CraftInventoryAnvil(block.getLocation(), inputs, result) {
            @Override public List<HumanEntity> getViewers() { return List.of(player); }
            @Override public String getRenameText() { return data.name; }
            @Override public int getRepairCostAmount() { return data.amount; }
            @Override public void setRepairCostAmount(int value) { data.amount = value; }
            @Override public int getRepairCost() { return data.cost; }
            @Override public void setRepairCost(int value) { data.cost = value; }
            @Override public int getMaximumRepairCost() { return data.maximum; }
            @Override public void setMaximumRepairCost(int value) {
                if (value < 0) throw new IllegalArgumentException("Negative maximum repair cost");
                data.maximum = value;
            }
        };
    }

    private static final class View extends EventMenu implements AnvilView {
        private final RepairData repair;

        View(Player player, Block block, EventMenu.State state, RepairData repair) {
            super(player, inventory(player, block, state, repair), InventoryType.ANVIL, 39, state);
            this.repair = repair;
        }

        @Override public AnvilInventory getTopInventory() { return (AnvilInventory) super.getTopInventory(); }
        @Override public String getRenameText() { return repair.name; }
        @Override public int getRepairItemCountCost() { return repair.amount; }
        @Override public void setRepairItemCountCost(int value) { repair.amount = value; }
        @Override public int getRepairCost() { return repair.cost; }
        @Override public void setRepairCost(int value) { repair.cost = value; }
        @Override public int getMaximumRepairCost() { return repair.maximum; }
        @Override public void setMaximumRepairCost(int value) {
            if (value < 0) throw new IllegalArgumentException("Negative maximum repair cost");
            repair.maximum = value;
        }
        @Override public boolean bypassesEnchantmentLevelRestriction() { return repair.bypass; }
        @Override public void bypassEnchantmentLevelRestriction(boolean value) { repair.bypass = value; }
    }

    static AnvilView create(Player player, Block block, EventMenu.State state, String name,
                            int amount, int cost, int maximum, boolean bypass) {
        return new View(player, block, state, new RepairData(name, amount, cost, maximum, bypass));
    }

    private static String change(int original, int value) {
        return original == value ? "-" : Integer.toString(value);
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
            int proposed = input.readUnsignedByte();
            int amount = input.readInt(), cost = input.readInt(), maximum = input.readInt();
            boolean bypass = input.readBoolean();
            int size = input.readInt();
            if (size < -1 || size > input.readableBytes()) return "cancel";
            String name = size < 0 ? null : input.readCharSequence(size, StandardCharsets.UTF_8).toString();
            var snapshot = EventMenu.State.read(input, 3);
            var view = (View) create(player, block, snapshot, name, amount, cost, maximum, bypass);
            var repair = view.repair;
            var event = new AnvilDamagedEvent(view, damaged == null ? null : damaged.asBlockData());
            if (event.getDamageState().ordinal() != proposed) return "cancel";
            current.set(view);
            host.manager.callEvent(event);
            int wear = event.isCancelled() || event.getDamageState() == null ? -1 : event.getDamageState().ordinal();
            return view.edits("damage " + wear + " " + change(amount, repair.amount) + " "
                + change(cost, repair.cost) + " " + change(maximum, repair.maximum) + " "
                + change(bypass ? 1 : 0, repair.bypass ? 1 : 0));
        } catch (IndexOutOfBoundsException | IllegalArgumentException | DecoderException malformed) {
            return "cancel";
        } finally {
            current.remove();
            input.release();
        }
    }
}
