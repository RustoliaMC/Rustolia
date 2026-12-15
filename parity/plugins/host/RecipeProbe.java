import java.nio.ByteBuffer;
import net.minecraft.core.registries.Registries;
import org.bukkit.Keyed;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.entity.Player;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerRecipeBookClickEvent;
import org.bukkit.event.player.PlayerRecipeBookSettingsChangeEvent;
import org.bukkit.event.player.PlayerRecipeDiscoverEvent;
import static org.mockito.Mockito.*;

final class RecipeProbe {
    @SuppressWarnings("removal")
    static void run(LiveHost host) {
        var target = mock(Player.class);
        doReturn(true).when(host).ownsEntity(target);
        var plugin = host.manager.getPlugin("Foundation");
        var seen = new StringBuilder();
        var table = NamespacedKey.minecraft("crafting_table");
        var stick = NamespacedKey.minecraft("stick");
        var registry = CraftRegistry.getMinecraftRegistry(Registries.RECIPE);
        var recipe = registry.getValue(CraftNamespacedKey.toMinecraft(table));
        int id = registry.getId(recipe);
        host.manager.registerEvent(com.destroystokyo.paper.event.player.PlayerRecipeBookClickEvent.class,
            new Listener() {}, EventPriority.NORMAL, (listener, raw) -> {
                var event = (com.destroystokyo.paper.event.player.PlayerRecipeBookClickEvent) raw;
                if (event.getPlayer() != target || !table.equals(event.getRecipe())) return;
                seen.append('P');
                if (event.isMakeAll()) event.setCancelled(true);
                else {
                    event.setMakeAll(true);
                    event.setRecipe(stick);
                }
            }, plugin);
        host.manager.registerEvent(PlayerRecipeBookClickEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerRecipeBookClickEvent) raw;
                if (event.getPlayer() != target || !event.isShiftClick()
                    || !((Keyed) event.getRecipe()).getKey().equals(stick)
                    || event.getOriginalRecipe().getResult().getType() != Material.STICK) return;
                seen.append('L');
                event.setRecipe(recipe.toBukkitRecipe(table));
                event.setShiftClick(false);
            }, plugin);
        host.manager.registerEvent(PlayerRecipeDiscoverEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerRecipeDiscoverEvent) raw;
                if (event.getPlayer() != target || !event.getRecipe().equals(table)) return;
                seen.append('D');
                if (event.shouldShowNotification()) event.shouldShowNotification(false);
                else event.setCancelled(true);
            }, plugin);
        host.manager.registerEvent(PlayerRecipeBookSettingsChangeEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerRecipeBookSettingsChangeEvent) raw;
                if (event.getPlayer() == target && event.isOpen() && !event.isFiltering()
                    && event.getRecipeBookType() == PlayerRecipeBookSettingsChangeEvent.RecipeBookType.SMOKER) seen.append('S');
            }, plugin);

        var request = ByteBuffer.allocate(5).putInt(id);
        var expected = new String[]{"recipe minecraft:crafting_table false", "cancel", "cancel", "notify false", "cancel"};
        for (int flags = 0; flags < expected.length; flags++) {
            var actual = RecipeEvents.recipe(host, target, request.put(4, (byte) flags).array(), 5);
            if (!expected[flags].equals(actual)) throw new AssertionError("Recipe flags " + flags + " gave " + actual);
        }
        if (!"allow".equals(RecipeEvents.settings(host, target, new byte[]{3, 1, 0}, 3))
            || !"cancel".equals(RecipeEvents.settings(host, target, new byte[]{4, 1, 0}, 3))) throw new AssertionError("Recipe settings");
        doReturn(false).when(host).ownsEntity(target);
        if (!"cancel".equals(RecipeEvents.recipe(host, target, request.put(4, (byte) 0).array(), 5))
            || !"PLPDDS".contentEquals(seen)) throw new AssertionError("Recipe events " + seen);
        System.out.println("RECIPE PROBE paper and legacy redirects, veto, notification and settings");
    }
}
