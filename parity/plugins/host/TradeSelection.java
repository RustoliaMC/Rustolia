import java.util.List;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Player;
import org.bukkit.entity.AbstractVillager;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.event.inventory.TradeSelectEvent;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.MerchantInventory;
import org.bukkit.inventory.MerchantRecipe;
import org.bukkit.inventory.view.MerchantView;

/** The requested trade and the three merchant slots before placement of payments. */
final class TradeSelection {
    private record Snapshot(Player player, AbstractVillager trader, int index, MerchantRecipe recipe, MerchantView view) {}
    private static final ThreadLocal<Snapshot> current = new ThreadLocal<>();

    static MerchantView view(Player player) {
        var snapshot = current.get();
        return snapshot != null && snapshot.player() == player ? snapshot.view() : null;
    }

    static MerchantRecipe recipe(Object actor, int index) {
        var snapshot = current.get();
        if (snapshot == null || snapshot.trader() != actor || snapshot.index() != index)
            throw new UnsupportedOperationException("Only the requested recipe is captured");
        return new MerchantRecipe(snapshot.recipe());
    }

    private static ItemStack item(ItemStack[] slots, int index) {
        return slots[index] == null ? null : slots[index].clone();
    }

    static String call(LiveHost host, Player player, AbstractVillager trader, MerchantRecipe recipe, RegistryFriendlyByteBuf input) {
        int index = input.readInt(), previous = input.readInt();
        if (index < 0 || current.get() != null) return "cancel";
        var slots = new ItemStack[3];
        for (int slot = 0; slot < slots.length; slot++) {
            var stack = net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            if (!stack.isEmpty()) slots[slot] = CraftItemStack.asBukkitCopy(stack);
        }
        if (input.isReadable()) return "cancel";
        var inventory = RustWorld.adapter(MerchantInventory.class, (proxy, method, args) -> switch (method.getName()) {
            case "getMerchant" -> trader;
            case "getSelectedRecipeIndex" -> previous;
            case "getType" -> InventoryType.MERCHANT;
            case "getSize" -> slots.length;
            case "getItem" -> item(slots, (int) args[0]);
            case "getContents", "getStorageContents" -> new ItemStack[]{item(slots, 0), item(slots, 1), item(slots, 2)};
            case "getViewers" -> List.of(player);
            default -> throw new UnsupportedOperationException(method.toString());
        });
        var view = RustWorld.adapter(MerchantView.class, (proxy, method, args) -> switch (method.getName()) {
            case "getMerchant" -> trader;
            case "getPlayer" -> player;
            case "getType" -> InventoryType.MERCHANT;
            case "getTopInventory" -> inventory;
            case "getBottomInventory" -> player.getInventory();
            default -> throw new UnsupportedOperationException(method.toString());
        });
        current.set(new Snapshot(player, trader, index, recipe, view));
        try {
            var event = new TradeSelectEvent(view, index);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "trade 3";
        } finally {
            current.remove();
        }
    }
}
