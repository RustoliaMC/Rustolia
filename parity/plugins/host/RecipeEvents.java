import io.netty.buffer.Unpooled;
import io.papermc.paper.event.inventory.PlayerBundleItemSelectEvent;
import io.papermc.paper.event.inventory.PlayerBundleItemSelectEvent.Direction;
import net.minecraft.core.component.DataComponents;
import org.bukkit.inventory.Inventory;
import io.papermc.paper.event.player.PlayerInventorySlotChangeEvent;
import java.nio.ByteBuffer;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.inventory.InventoryView;
import net.minecraft.core.registries.Registries;
import org.bukkit.Keyed;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerRecipeBookClickEvent;
import org.bukkit.event.player.PlayerRecipeBookSettingsChangeEvent;
import org.bukkit.event.player.PlayerRecipeDiscoverEvent;

final class RecipeEvents {
    // Paper converts the raw slot in its constructor. Use the active menu's
    // exact mapping, including the different hotbar offsets of open containers.
    private record Entry(Player player, InventoryView view) {}
    private static final ThreadLocal<Entry> current = new ThreadLocal<>();

    static InventoryView view(Player player) {
        var entry = current.get();
        if (entry != null && entry.player() == player) return entry.view();
        var repair = RepairEvents.view(player);
        return repair == null ? TradeSelection.view(player) : repair;
    }

    private static InventoryView view(Player player, int slot, int index, Inventory top) {
        return RustWorld.adapter(InventoryView.class, (proxy, method, args) -> switch (method.getName()) {
            case "getPlayer" -> player;
            case "getBottomInventory" -> player.getInventory();
            case "getTopInventory" -> {
                if (top == null) throw new UnsupportedOperationException(method.toString());
                yield top;
            }
            case "convertSlot" -> {
                if ((int) args[0] != slot) throw new UnsupportedOperationException(method.toString());
                yield index;
            }
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }

    private static Direction direction(int count, int previous, int index) {
        if (count < 3) return Direction.UNKNOWN;
        if (previous == -1) return index == 0 ? Direction.FORWARD : Direction.BACKWARD;
        var next = index > previous ? Direction.FORWARD : Direction.BACKWARD;
        return Math.abs(index - previous) == count - 1 ? next.flip() : next;
    }

    static String bundle(LiveHost host, Player player, byte[] data, int length) {
        if (!host.ownsEntity(player) || current.get() != null) return "cancel";
        if (PlayerBundleItemSelectEvent.getHandlerList().getRegisteredListeners().length == 0) return "allow";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int slot = input.readInt(), converted = input.readInt(), size = input.readInt();
            int previous = input.readInt(), index = input.readInt();
            var item = ItemStack.STREAM_CODEC.decode(input);
            var contents = item.get(DataComponents.BUNDLE_CONTENTS);
            if (input.isReadable() || !item.is(net.minecraft.tags.ItemTags.BUNDLES) || contents == null
                || size < 1 || size > 54 || slot < 0 || slot >= size + 41 || converted < 0
                || previous < -1 || previous >= contents.size() || previous == index
                || index < 0 || index >= contents.size()) return "cancel";
            // The bundle codec omits the transient selection.
            if (previous >= 0) {
                var mutable = contents.asMutable();
                mutable.toggleSelectedItem(previous);
                item.set(DataComponents.BUNDLE_CONTENTS, mutable.toImmutable());
            }
            var top = RustWorld.adapter(Inventory.class, (proxy, method, args) -> switch (method.getName()) {
                case "getSize" -> size;
                case "getItem" -> {
                    if (slot >= size || (int) args[0] != slot) throw new UnsupportedOperationException(method.toString());
                    yield CraftItemStack.asBukkitCopy(item);
                }
                default -> throw new UnsupportedOperationException(method.toString());
            });
            var view = view(player, slot, converted, top);
            current.set(new Entry(player, view));
            var before = previous < 0 ? org.bukkit.inventory.ItemStack.empty()
                : CraftItemStack.asBukkitMirror(contents.items().get(previous).create());
            var selected = CraftItemStack.asBukkitMirror(contents.items().get(index).create());
            host.manager.callEvent(new PlayerBundleItemSelectEvent(view, CraftItemStack.asBukkitMirror(item),
                slot, before, selected, previous, index, direction(contents.size(), previous, index)));
            return "allow";
        } finally {
            current.remove();
            input.release();
        }
    }

    static String slot(LiveHost host, Player player, byte[] data, int length) {
        if (!host.ownsEntity(player) || current.get() != null) return "cancel";
        if (PlayerInventorySlotChangeEvent.getHandlerList().getRegisteredListeners().length == 0) return "allow";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int slot = input.readInt(), index = input.readUnsignedByte();
            var before = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            var after = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            if (input.isReadable() || slot < 0 || index > 40) return "cancel";
            current.set(new Entry(player, view(player, slot, index, null)));
            var event = new PlayerInventorySlotChangeEvent(player, slot,
                CraftItemStack.asBukkitCopy(before), CraftItemStack.asBukkitCopy(after));
            host.manager.callEvent(event);
            return event.shouldTriggerAdvancements() ? "allow" : "cancel";
        } finally {
            current.remove();
            input.release();
        }
    }

    static String settings(LiveHost host, Player player, byte[] data, int length) {
        if (length != 3 || data.length < length || !host.ownsEntity(player)) return "cancel";
        var kinds = PlayerRecipeBookSettingsChangeEvent.RecipeBookType.values();
        int kind = Byte.toUnsignedInt(data[0]), flags = Byte.toUnsignedInt((byte) (data[1] | data[2]));
        if (kind >= kinds.length || flags > 1) return "cancel";
        host.manager.callEvent(new PlayerRecipeBookSettingsChangeEvent(player, kinds[kind], data[1] == 1, data[2] == 1));
        return "allow";
    }

    @SuppressWarnings("removal") // Canvas still forwards clicks to registered Bukkit listeners.
    static int discover(LiveHost host, Player player, org.bukkit.NamespacedKey key, boolean notify) {
        var event = new PlayerRecipeDiscoverEvent(player, key, notify);
        host.manager.callEvent(event);
        return event.isCancelled() ? -1 : event.shouldShowNotification() ? 1 : 0;
    }

    static String recipe(LiveHost host, Player player, byte[] data, int length) {
        if (length != 5 || data.length < length || !host.ownsEntity(player)) return "cancel";
        var registry = CraftRegistry.getMinecraftRegistry(Registries.RECIPE);
        var recipe = registry.get(ByteBuffer.wrap(data).getInt()).orElse(null);
        int flags = Byte.toUnsignedInt(data[4]);
        if (recipe == null || flags > 3) return "cancel";
        var key = CraftNamespacedKey.fromMinecraft(recipe.key().identifier());
        boolean selected = (flags & 1) != 0;
        if ((flags & 2) != 0) {
            int decision = discover(host, player, key, selected);
            return decision < 0 ? "cancel" : "notify " + (decision == 1);
        }

        var paper = new com.destroystokyo.paper.event.player.PlayerRecipeBookClickEvent(player, key, selected);
        host.manager.callEvent(paper);
        if (paper.isCancelled() || paper.getRecipe() == null) return "cancel";
        key = paper.getRecipe();
        boolean makeAll = paper.isMakeAll();
        // Legacy listeners see the recipe selected by Paper, including redirects.
        if (PlayerRecipeBookClickEvent.getHandlerList().getRegisteredListeners().length > 0) {
            var current = registry.getValue(CraftNamespacedKey.toMinecraft(key));
            if (current == null) return "cancel";
            var legacy = new PlayerRecipeBookClickEvent(player, current.toBukkitRecipe(key), makeAll);
            host.manager.callEvent(legacy);
            if (!(legacy.getRecipe() instanceof Keyed result)) return "cancel";
            key = result.getKey();
            makeAll = legacy.isShiftClick();
        }
        return "recipe " + key + " " + makeAll;
    }
}
