import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;
import net.minecraft.advancements.Advancement;
import net.minecraft.advancements.predicates.DataComponentMatchers;
import net.minecraft.advancements.triggers.*;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.Blocks;

/** Recipe advancements only. Reject any new predicate shape instead of
 * weakening an AND requirement or dropping a component/count restriction. */
final class RecipeUnlocks {
    private final Map<String,Advancement> byRecipe = new HashMap<>();
    private final Map<String,Advancement> exported = new LinkedHashMap<>();

    RecipeUnlocks(RegistryAccess access) {
        access.lookupOrThrow(Registries.ADVANCEMENT).listElements().forEach(ref -> {
            var advancement = ref.value();
            if (!ref.key().identifier().getPath().startsWith("recipes/")) return;
            for (var key : advancement.rewards().recipes()) {
                if (byRecipe.put(key.identifier().toString(), advancement) != null) {
                    throw new IllegalStateException("duplicate recipe advancement " + key);
                }
            }
        });
    }

    void add(JsonObject row, String recipe) {
        var advancement = byRecipe.get(recipe);
        if (advancement == null || advancement.requirements().size() != 1
            || advancement.rewards().recipes().size() != 1
            || !advancement.requirements().requirements().getFirst().containsAll(advancement.criteria().keySet())) {
            throw new IllegalStateException("unsupported recipe advancement " + recipe);
        }
        var unlock = new JsonObject();
        var items = new java.util.TreeSet<String>();
        for (var criterion : advancement.criteria().values()) {
            switch (criterion.triggerInstance()) {
                case InventoryChangeTrigger.TriggerInstance inventory when inventory.player().isEmpty() -> {
                    var slots = inventory.slots();
                    if (inventory.items().size() == 1 && slots.equals(InventoryChangeTrigger.TriggerInstance.Slots.ANY)) {
                        var match = inventory.items().getFirst();
                        if (!match.count().isAny() || !match.components().equals(DataComponentMatchers.ANY)) {
                            throw new IllegalStateException("complex inventory predicate " + recipe);
                        }
                        match.items().orElseThrow().forEach(item -> items.add(item.getRegisteredName()));
                    } else if (inventory.items().isEmpty() && slots.full().isAny() && slots.empty().isAny()
                        && slots.occupied().bounds().max().isEmpty() && !unlock.has("occupied")) {
                        unlock.addProperty("occupied", slots.occupied().bounds().min().orElseThrow());
                    } else throw new IllegalStateException("unsupported inventory slots " + recipe);
                }
                case EnterBlockTrigger.TriggerInstance entered when entered.player().isEmpty() && entered.state().isEmpty()
                    && entered.block().orElseThrow().size() == 1 && entered.matches(Blocks.WATER.defaultBlockState()) ->
                        unlock.addProperty("water", true);
                case PlayerTrigger.TriggerInstance player when criterion.trigger() == CriteriaTriggers.TICK
                    && player.player().isEmpty() -> unlock.addProperty("tick", true);
                case RecipeUnlockedTrigger.TriggerInstance already when already.player().isEmpty()
                    && already.recipes().size() == 1 && already.recipes().get(0).getRegisteredName().equals(recipe) -> {}
                default -> throw new IllegalStateException("unsupported trigger " + recipe);
            }
        }
        if (!items.isEmpty()) {
            var names = new JsonArray();
            items.forEach(names::add);
            unlock.add("items", names);
        }
        if (unlock.size() == 0) throw new IllegalStateException("missing trigger " + recipe);
        row.add("unlock", unlock);
        exported.put(recipe,advancement);
    }

    /** Exercise the real criterion against every vanilla item and each
     * occupied-slot count. These single-stack predicates never scan inventory. */
    void trace(Path path) throws IOException {
        var result = new JsonObject();
        var items = new JsonObject();
        var slots = new JsonArray();
        var water = new JsonArray();
        var tick = new JsonArray();
        for (int count = 0; count <= 41; count++) slots.add(new JsonArray());
        var stacks = BuiltInRegistries.ITEM.stream().map(ItemStack::new).toList();
        exported.forEach((recipe, advancement) -> {
            for (var criterion : advancement.criteria().values()) {
                if (criterion.triggerInstance() instanceof InventoryChangeTrigger.TriggerInstance trigger) {
                    if (trigger.items().isEmpty()) {
                        for (int n=0; n<=41; n++) {
                            if (trigger.matches(null, ItemStack.EMPTY, 0, 43-n, n)) slots.get(n).getAsJsonArray().add(recipe);
                        }
                    } else {
                        for (var stack : stacks) {
                            if (!trigger.matches(null, stack, 0, 42, 1)) continue;
                            var item = BuiltInRegistries.ITEM.getKey(stack.getItem()).toString();
                            if (!items.has(item)) items.add(item,new JsonArray());
                            items.getAsJsonArray(item).add(recipe);
                        }
                    }
                } else if (criterion.triggerInstance() instanceof EnterBlockTrigger.TriggerInstance entered
                    && entered.matches(Blocks.WATER.defaultBlockState())) water.add(recipe);
                else if (criterion.trigger() == CriteriaTriggers.TICK) tick.add(recipe);
            }
        });
        result.add("items",items);
        result.add("slots",slots);
        result.add("water",water);
        result.add("tick",tick);
        Files.writeString(path, result.toString());
        net.minecraft.server.Bootstrap.realStdoutPrintln("TRACE recipe advancements " + exported.size());
    }
}
