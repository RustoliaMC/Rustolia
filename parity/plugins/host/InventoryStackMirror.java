import io.papermc.paper.datacomponent.DataComponentType;
import java.util.function.Consumer;
import java.util.function.Supplier;
import java.util.function.Predicate;
import net.minecraft.world.item.ItemStack;
import org.bukkit.Material;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.inventory.meta.ItemMeta;
import org.bukkit.persistence.PersistentDataContainer;

/** Kept by a slot while its native value still matches the last read or write. */
final class InventoryStackMirror extends org.bukkit.inventory.ItemStack {
    @FunctionalInterface
    interface Commit {
        boolean replace(ItemStack expected, ItemStack replacement);
    }

    private ItemStack expected;
    private Commit commit;

    InventoryStackMirror(org.bukkit.inventory.ItemStack initial, Commit commit) {
        super(initial);
        this.expected = CraftItemStack.asNMSCopy(initial);
        this.commit = commit;
    }

    boolean matches(org.bukkit.inventory.ItemStack current) {
        return commit != null && ItemStack.matches(expected, CraftItemStack.asNMSCopy(current));
    }

    void detach() {
        commit = null;
    }

    private <T> T change(Supplier<T> mutate) {
        if (commit == null) return mutate.get();
        var craft = CraftItemStack.getCraftStack(this);
        var before = craft.handle == null ? null : craft.handle.copy();
        try {
            T result = mutate.get();
            var after = CraftItemStack.asNMSCopy(this);
            if (!ItemStack.matches(expected, after)) {
                if (!commit.replace(expected, after) || after.isEmpty()) detach();
                expected = after;
            }
            return result;
        } catch (RuntimeException | Error failure) {
            craft.handle = before;
            throw failure;
        }
    }

    private void change(Runnable mutate) {
        change(() -> {
            mutate.run();
            return null;
        });
    }

    @Override public void setAmount(int amount) { change(() -> super.setAmount(amount)); }
    @Override public void setType(Material type) { change(() -> super.setType(type)); }
    @Override public void setDurability(short damage) { change(() -> super.setDurability(damage)); }
    @Override public boolean setItemMeta(ItemMeta meta) { return change(() -> { return super.setItemMeta(meta); }); }
    @Override public void addUnsafeEnchantment(Enchantment enchantment, int level) {
        change(() -> super.addUnsafeEnchantment(enchantment, level));
    }
    @Override public int removeEnchantment(Enchantment enchantment) {
        return change(() -> { return super.removeEnchantment(enchantment); });
    }
    @Override public void removeEnchantments() { change(super::removeEnchantments); }
    @Override public boolean editPersistentDataContainer(Consumer<PersistentDataContainer> consumer) {
        return change(() -> { return super.editPersistentDataContainer(consumer); });
    }
    @Override public <T> void setData(DataComponentType.Valued<T> type, T value) {
        change(() -> super.setData(type, value));
    }
    @Override public void setData(DataComponentType.NonValued type) { change(() -> super.setData(type)); }
    @Override public void unsetData(DataComponentType type) { change(() -> super.unsetData(type)); }
    @Override public void resetData(DataComponentType type) { change(() -> super.resetData(type)); }

    @Override public void copyDataFrom(org.bukkit.inventory.ItemStack source, Predicate<DataComponentType> filter) {
        change(() -> super.copyDataFrom(source, filter));
    }

    static org.bukkit.inventory.ItemStack bind(InventoryStackMirror[] slots, int slot,
            org.bukkit.inventory.ItemStack stack, Commit commit) {
        var previous = slots[slot];
        if (previous != null) {
            if (previous.matches(stack)) return previous;
            previous.detach();
            slots[slot] = null;
        }
        if (stack == null || stack.isEmpty()) return stack;
        var mirror = new InventoryStackMirror(stack, commit);
        slots[slot] = mirror;
        return mirror;
    }

    static void invalidate(InventoryStackMirror[] slots, int slot) {
        var previous = slots[slot];
        if (previous != null) previous.detach();
        slots[slot] = null;
    }
}
