import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.MenuType;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.crafting.*;

public class SmithingDump {
    static String name(ItemStack stack) {
        return BuiltInRegistries.ITEM.getKey(stack.getItem()).toString();
    }
    static List<List<ItemStack>> inputs(RecipeManager manager) {
        return List.of(RecipePropertySet.SMITHING_TEMPLATE, RecipePropertySet.SMITHING_BASE,
            RecipePropertySet.SMITHING_ADDITION).stream().map(key ->
                BuiltInRegistries.ITEM.stream().map(ItemStack::new)
                    .filter(manager.propertySet(key)::test).toList()).toList();
    }
    static JsonArray names(List<ItemStack> inputs) {
        var names = new JsonArray();
        inputs.forEach(stack -> names.add(name(stack)));
        return names;
    }
    static void dump(RecipeManager manager, Path path) throws Exception {
        var version = SharedConstants.getCurrentVersion();
        var root = new JsonObject();
        root.addProperty("format", 1);
        root.addProperty("protocol", version.protocolVersion());
        root.addProperty("data_version", version.dataVersion().version());
        root.addProperty("menu_id", BuiltInRegistries.MENU.getId(MenuType.SMITHING));
        var inputs = inputs(manager);
        var slots = new JsonArray();
        inputs.forEach(slot -> slots.add(names(slot)));
        root.add("slots", slots);
        var materials = new JsonObject();
        for (var input : inputs.get(2)) {
            var material = input.get(DataComponents.PROVIDES_TRIM_MATERIAL);
            if (material != null) materials.addProperty(name(input), material.getRegisteredName());
        }
        root.add("materials", materials);
        var rules = new JsonArray();
        for (var holder : manager.recipes.byType(RecipeType.SMITHING)) {
            var recipe = holder.value();
            var rule = new JsonObject();
            rule.addProperty("name", holder.id().identifier().toString());
            var accepted = new JsonArray();
            var ingredients = List.of(recipe.templateIngredient().orElseThrow(), recipe.baseIngredient(),
                                      recipe.additionIngredient().orElseThrow());
            var example = new ItemStack[3];
            for (int slot = 0; slot < 3; ++slot) {
                var matches = inputs.get(slot).stream().filter(ingredients.get(slot)::test).toList();
                accepted.add(names(matches));
                example[slot] = matches.getFirst();
            }
            rule.add("inputs", accepted);
            var output = recipe.assemble(new SmithingRecipeInput(example[0], example[1], example[2]));
            if (output.getCount() != 1) throw new IllegalStateException("unsupported output size");
            if (recipe instanceof SmithingTrimRecipe) {
                rule.addProperty("pattern", output.get(DataComponents.TRIM).pattern().getRegisteredName());
            } else if (recipe instanceof SmithingTransformRecipe && output.getComponentsPatch().isEmpty()) {
                rule.addProperty("transform", name(output));
            } else throw new IllegalStateException("unsupported recipe " + holder.id());
            rules.add(rule);
        }
        root.add("rules", rules);
        Files.createDirectories(path.getParent());
        var tmp = Files.createTempFile(path.getParent(), "smithing-", ".tmp");
        try {
            Files.writeString(tmp, root.toString());
            Files.move(tmp, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(tmp);
        }
        Bootstrap.realStdoutPrintln("TRACE smithing rules " + rules.size() + ", slots " +
            inputs.stream().map(List::size).toList() + ", materials " + materials.size());
    }
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var manager = new RecipeManager(access);
        manager.finalizeRecipeLoading(FeatureFlags.DEFAULT_FLAGS);
        dump(manager, Path.of(args[0]));
        if (args.length > 1) SmithingTrace.run(access, manager, Path.of(args[1]));
    }
}
