import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.trading.MerchantOffers;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.inventory.CraftMerchantRecipe;
import org.bukkit.entity.AbstractVillager;
import org.bukkit.entity.Player;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.event.inventory.TradeSelectEvent;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.MerchantInventory;
import org.bukkit.inventory.MerchantRecipe;
import org.bukkit.inventory.view.MerchantView;

/** The selection event runs before moving the customer's payments. */
final class TradeSelection {
    private record Snapshot(Player player, AbstractVillager trader, Top top, View view) {}
    private static final ThreadLocal<Snapshot> current = new ThreadLocal<>();

    static MerchantView view(Player player) {
        var snapshot = current.get();
        return snapshot != null && snapshot.player() == player ? snapshot.view() : null;
    }

    static Object recipe(Object actor, String method, Object[] args) {
        var snapshot = current.get();
        if (snapshot == null || snapshot.trader() != actor) {
            throw new UnsupportedOperationException("Merchant recipes require an active trade view");
        }
        var offers = snapshot.top().offers;
        return switch (method) {
            case "getRecipe" -> offers.get((int) args[0]);
            case "getRecipes" -> List.copyOf(offers);
            case "getRecipeCount" -> offers.size();
            case "setRecipe" -> {
                offers.set((int) args[0], new MerchantRecipe((MerchantRecipe) args[1]));
                yield null;
            }
            case "setRecipes" -> {
                var replacements = new ArrayList<MerchantRecipe>();
                for (var recipe : (List<?>) args[0]) {
                    if (replacements.size() == 255) throw new IllegalArgumentException("Too many merchant recipes");
                    replacements.add(new MerchantRecipe((MerchantRecipe) recipe));
                }
                offers.clear();
                offers.addAll(replacements);
                yield null;
            }
            default -> throw new AssertionError(method);
        };
    }

    private static final class Top extends EventMenu.Top implements MerchantInventory {
        final AbstractVillager trader;
        final int hint;
        final List<MerchantRecipe> offers;
        MerchantRecipe selected;

        Top(Player player, AbstractVillager trader, int hint, int active, List<MerchantRecipe> offers,
            EventMenu.State snapshot) {
            super(player, 3, InventoryType.MERCHANT);
            this.trader = trader;
            this.hint = hint;
            this.offers = offers;
            selected = active < 0 ? null : offers.get(active);
            for (int i = 0; i < 3; i++) getInventory().setItem(i, snapshot.top()[i].copy());
        }

        @Override public AbstractVillager getMerchant() { return trader; }
        @Override public InventoryHolder getHolder() { return trader; }
        @Override public List<org.bukkit.entity.HumanEntity> getViewers() {
            return trader.getTrader() == null ? List.of() : List.of(trader.getTrader());
        }
        @Override public int getSelectedRecipeIndex() { return hint; }
        @Override public MerchantRecipe getSelectedRecipe() { return selected; }
        @Override public void setItem(int index, org.bukkit.inventory.ItemStack stack) {
            super.setItem(index, stack);
            if (index < 2) refresh();
        }

        void refresh() {
            var recipes = new MerchantOffers();
            for (var recipe : offers) recipes.add(CraftMerchantRecipe.fromBukkit(recipe).toMinecraft());
            var first = getInventory().getItem(0);
            var second = getInventory().getItem(1);
            if (first.isEmpty()) {
                first = second;
                second = net.minecraft.world.item.ItemStack.EMPTY;
            }
            var offer = first.isEmpty() ? null : recipes.getRecipeFor(first, second, hint);
            var original = offer;
            if (!first.isEmpty() && (offer == null || offer.isOutOfStock())) {
                offer = recipes.getRecipeFor(second, first, hint);
            }
            if (offer != null && !offer.isOutOfStock()) {
                selected = offers.get(recipes.indexOf(offer));
                getInventory().setItem(2, offer.assemble());
            } else {
                selected = original == null ? null : offers.get(recipes.indexOf(original));
                getInventory().setItem(2, net.minecraft.world.item.ItemStack.EMPTY);
            }
        }
    }

    private static final class View extends EventMenu implements MerchantView {
        View(Player player, TradeSelection.Top top, EventMenu.State state) {
            super(player, top, InventoryType.MERCHANT, 39, state);
        }

        @Override public TradeSelection.Top getTopInventory() { return (TradeSelection.Top) super.getTopInventory(); }
        @Override public AbstractVillager getMerchant() { return getTopInventory().trader; }
        @Override public void updateRecipes() { getTopInventory().refresh(); }
    }

    private static String encoded(MerchantRecipe recipe) {
        var output = Unpooled.buffer(128, PluginMenus.LIMIT);
        try {
            writeOffer(output, recipe);
            return ByteBufUtil.hexDump(output);
        } finally {
            output.release();
        }
    }

    static void writeOffer(io.netty.buffer.ByteBuf output, MerchantRecipe recipe) {
        var ingredients = recipe.getIngredients();
        if (ingredients.isEmpty() || ingredients.size() > 2) throw new IllegalArgumentException("Invalid merchant recipe");
        output.writeInt(recipe.getUses()).writeInt(recipe.getMaxUses())
            .writeInt(recipe.getVillagerExperience()).writeInt(recipe.getDemand())
            .writeInt(recipe.getSpecialPrice()).writeFloat(recipe.getPriceMultiplier())
            .writeByte((recipe.hasExperienceReward() ? 1 : 0) | (recipe.shouldIgnoreDiscounts() ? 2 : 0));
        output.writeBytes(PlayerInventoryView.stackPayload(CraftItemStack.asNMSCopy(ingredients.get(0))));
        output.writeBytes(PlayerInventoryView.stackPayload(CraftItemStack.asNMSCopy(
            ingredients.size() == 2 ? ingredients.get(1) : null)));
        output.writeBytes(PlayerInventoryView.stackPayload(CraftItemStack.asNMSCopy(recipe.getResult())));
    }

    static String call(LiveHost host, Player player, AbstractVillager trader, RegistryFriendlyByteBuf input) {
        int index = input.readInt(), previous = input.readInt(), active = input.readInt();
        int count = input.readUnsignedByte();
        if (index < 0 || index >= count || previous < 0 || active < -1 || active >= count || current.get() != null)
            return "cancel";
        var recipes = new ArrayList<MerchantRecipe>(count);
        for (int i = 0; i < count; i++) recipes.add(VillagerEvents.recipe(input));
        // Keep full encoded originals so in-place MerchantRecipe edits are visible.
        var before = recipes.stream().map(TradeSelection::encoded).toList();
        var state = EventMenu.State.read(input, 3);
        var top = new Top(player, trader, previous, active, recipes, state);
        var view = new View(player, top, state);
        current.set(new Snapshot(player, trader, top, view));
        try {
            var event = new TradeSelectEvent(view, index);
            host.manager.callEvent(event);
            String edits = view.edits(event.isCancelled() ? "trade 4" : "trade 3");
            var after = recipes.stream().map(TradeSelection::encoded).toList();
            if (before.equals(after)) return edits;
            String reply = edits + "|" + String.join(" ", after);
            return reply.length() <= 524288 ? reply : "cancel";
        } finally {
            current.remove();
        }
    }
}
