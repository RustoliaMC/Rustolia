import com.google.gson.JsonArray;
import com.google.gson.JsonNull;
import com.google.gson.JsonObject;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.chat.Component;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.Container;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.inventory.*;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.crafting.*;
import static org.mockito.Mockito.*;

/** Real ServerPlaceRecipe and containers. Replace the live level's result
 * callback with the same recipe lookup and wire codec on the captured grid. */
final class PlacementTrace {
    static void run(RecipeManager manager, CraftingComponents components, Path path) throws IOException {
        var player = mock(Player.class);
        var inv = new Inventory(player, new EntityEquipment());
        when(player.getInventory()).thenReturn(inv);
        try (var out = Files.newBufferedWriter(path)) {
            class Trace {
                AbstractCraftingMenu previous;
                JsonArray packets;

                void preview(AbstractCraftingMenu menu, RecipeHolder<CraftingRecipe> preferred) {
                    var grid = menu.craftSlots.asCraftInput();
                    var result = manager.getRecipeFor(RecipeType.CRAFTING, grid, null, preferred)
                        .map(recipe -> recipe.value().assemble(grid)).orElse(ItemStack.EMPTY);
                    packets.add(components.preview(menu.containerId, menu.incrementStateId(), result));
                }

                JsonArray slots(Container container) {
                    var items = new JsonArray();
                    for (int i = 0; i < container.getContainerSize(); i++) {
                        var item = container.getItem(i);
                        items.add(item.isEmpty() ? JsonNull.INSTANCE : components.saved(item));
                    }
                    return items;
                }

                void place(AbstractCraftingMenu menu, String name, boolean max) throws IOException {
                    var recipe = manager.recipes.byType(RecipeType.CRAFTING).stream()
                        .filter(r -> r.id().identifier().toString().equals("minecraft:" + name)).findFirst().orElseThrow();
                    var row = new JsonObject();
                    row.addProperty("fresh", previous != menu);
                    previous = menu;
                    row.addProperty("id", menu.containerId);
                    row.addProperty("recipe", recipe.id().identifier().toString());
                    row.addProperty("max", max);
                    row.add("before", slots(inv));
                    packets = new JsonArray();
                    var result = menu.handlePlacement(max, false, recipe, null, inv);
                    row.addProperty("ghost", result == RecipeBookMenu.PostPlaceAction.PLACE_GHOST_RECIPE);
                    row.add("packets", packets);
                    row.add("after", slots(inv));
                    row.add("grid", slots(menu.craftSlots));
                    out.write(row.toString());
                    out.newLine();
                }
            }
            var trace = new Trace();
            class Personal extends InventoryMenu {
                Personal() { super(inv, true, player); }
                @Override public void slotsChanged(Container container) { trace.preview(this, null); }
            }
            class Bench extends CraftingMenu {
                Bench() { super(7, inv); }
                @Override public void finishPlacingRecipe(ServerLevel level, RecipeHolder<CraftingRecipe> recipe) {
                    trace.preview(this, recipe);
                }
            }
            var personal = new Personal();
            inv.setItem(11, new ItemStack(Items.OAK_LOG, 3));
            for (boolean max : new boolean[]{false, false, true, true}) trace.place(personal, "oak_planks", max);
            var missing = new Personal();
            trace.place(missing, "oak_planks", false);
            var named = new ItemStack(Items.OAK_LOG);
            named.set(DataComponents.CUSTOM_NAME, Component.literal("Keepsake"));
            inv.setItem(11, named);
            trace.place(missing, "oak_planks", true);
            var bench = new Bench();
            inv.setItem(11, new ItemStack(Items.IRON_INGOT, 18));
            trace.place(bench, "iron_block", true);
            trace.place(bench, "oak_planks", true);
            inv.setItem(11, new ItemStack(Items.OAK_PLANKS, 12));
            trace.place(bench, "stick", true);
            trace.place(bench, "crafting_table", true);
            inv.setItem(11, new ItemStack(Items.OAK_PLANKS, 8));
            inv.setItem(12, new ItemStack(Items.BIRCH_PLANKS, 8));
            var mixed = new Bench();
            trace.place(mixed, "chest", true);
            for (int i = 0; i < 36; i++) inv.setItem(i, new ItemStack(Items.STONE, 64));
            trace.place(mixed, "oak_planks", false);
        }
    }
}
