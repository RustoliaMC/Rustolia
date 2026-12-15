import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.MenuType;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.crafting.*;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.entity.BrewingStandBlockEntity;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import static org.mockito.Mockito.*;

/** Resolve item and potion predicates with the actual vanilla registry. */
public class BrewingDump {
    static final BlockPos POS = new BlockPos(-17,65,33);
    static class Stand extends BrewingStandBlockEntity {
        Stand() { super(POS, Blocks.BREWING_STAND.defaultBlockState()); }
        int uses(ServerLevel level, ItemStack stack) {
            return this.getUses(level, stack.get(DataComponents.BREWING_FUEL));
        }
        float speed(ServerLevel level, ItemStack stack) {
            return this.getSpeedMultiplier(level, stack.get(DataComponents.BREWING_FUEL));
        }
        int data(int slot) { return this.dataAccess.get(slot); }
    }

    static String name(ItemStack item) {
        return BuiltInRegistries.ITEM.getKey(item.getItem()).toString();
    }
    static String potion(ItemStack stack) {
        return stack.getOrDefault(DataComponents.POTION_CONTENTS, PotionContents.EMPTY)
            .potion().map(holder -> holder.getRegisteredName()).orElse(null);
    }
    static List<ItemStack> bottles(RecipeManager recipes) {
        return BuiltInRegistries.ITEM.stream().map(ItemStack::new)
            .filter(stack -> PotionIngredient.isPotionInput(stack, recipes)).toList();
    }
    static List<ItemStack> reagents(RecipeManager recipes) {
        return BuiltInRegistries.ITEM.stream().map(ItemStack::new)
            .filter(recipes.propertySet(RecipePropertySet.BREWING_REAGENTS)::test).toList();
    }
    static List<ItemStack> variants(ItemStack bottle) {
        var list = new ArrayList<ItemStack>();
        list.add(bottle);
        if (bottle.has(DataComponents.POTION_CONTENTS)) {
            for (var holder : BuiltInRegistries.POTION.listElements().toList()) {
                list.add(PotionContents.createItemStack(bottle.getItem(), holder));
            }
        }
        return list;
    }
    static void dump(ServerLevel level, Path path) throws Exception {
        var version = SharedConstants.getCurrentVersion();
        var root = new JsonObject();
        root.addProperty("format", 1);
        root.addProperty("protocol", version.protocolVersion());
        root.addProperty("data_version", version.dataVersion().version());
        root.addProperty("menu_id", BuiltInRegistries.MENU.getId(MenuType.BREWING_STAND));
        var recipes = level.recipeAccess();
        var entity = new Stand();
        var fuels = new JsonArray();
        var remainders = new JsonObject();
        for (var item : BuiltInRegistries.ITEM) {
            var stack = new ItemStack(item);
            if (stack.has(DataComponents.BREWING_FUEL)) {
                var fuel = new JsonObject();
                fuel.addProperty("item", name(stack));
                fuel.addProperty("uses", entity.uses(level, stack));
                fuel.addProperty("speed", entity.speed(level, stack));
                fuels.add(fuel);
            } else if (!recipes.propertySet(RecipePropertySet.BREWING_REAGENTS).test(stack)) continue;
            if (item.getCraftingRemainder() != null) {
                var rem = item.getCraftingRemainder().create();
                if (rem.getCount() != 1 || !rem.getComponentsPatch().isEmpty()) throw new AssertionError(rem);
                remainders.addProperty(name(stack), name(rem));
            }
        }
        root.add("fuels", fuels);
        root.add("remainders", remainders);
        var potions = new JsonObject();
        for (var holder : BuiltInRegistries.POTION.listElements().toList()) {
            var effects = new JsonArray();
            for (var effect : holder.value().getEffects()) {
                var rec = new JsonObject();
                rec.addProperty("effect", effect.getEffect().getRegisteredName());
                rec.addProperty("duration", effect.getDuration());
                rec.addProperty("amplifier", effect.getAmplifier());
                rec.addProperty("ambient", effect.isAmbient());
                rec.addProperty("visible", effect.isVisible());
                rec.addProperty("icon", effect.showIcon());
                rec.addProperty("instant", effect.getEffect().value().isInstantaneous());
                effects.add(rec);
            }
            potions.add(holder.getRegisteredName(), effects);
        }
        root.add("potions", potions);
        var reagents = reagents(recipes);
        var ingredients = new JsonArray();
        reagents.forEach(item -> ingredients.add(name(item)));
        root.add("reagents", ingredients);
        var bottles = new JsonArray();
        var mixes = new JsonArray();
        for (var bottle : bottles(recipes)) {
            bottles.add(name(bottle));
            for (var input : variants(bottle)) for (var reagent : reagents) {
                var grid = new BrewingInput(input, reagent);
                var recipe = recipes.getRecipeFor(RecipeType.BREWING, grid, level);
                if (recipe.isEmpty()) continue;
                var output = recipe.get().value().assemble(grid);
                if (output.getCount() != 1 || potion(output) == null || output.getComponentsPatch().size() != 1) {
                    throw new AssertionError("unsupported brewing output " + output);
                }
                var row = new JsonObject();
                row.addProperty("recipe", recipe.get().id().identifier().toString());
                row.addProperty("input", name(input));
                row.addProperty("potion", potion(input));
                row.addProperty("reagent", name(reagent));
                row.addProperty("output", name(output));
                row.addProperty("result", potion(output));
                mixes.add(row);
            }
        }
        root.add("bottles",bottles);
        root.add("mixes",mixes);
        Files.createDirectories(path.getParent());
        var tmp = Files.createTempFile(path.getParent(), "brewing-", ".tmp");
        try {
            Files.writeString(tmp, root.toString());
            Files.move(tmp, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(tmp);
        }
        Bootstrap.realStdoutPrintln("TRACE brewing mixes " + mixes.size() + " potions " + potions.size()
            + " bottles " + bottles + " fuels " + fuels + " remainders " + remainders);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var manager = new RecipeManager(access);
        manager.finalizeRecipeLoading(FeatureFlags.DEFAULT_FLAGS);
        var server = mock(MinecraftServer.class, withSettings().stubOnly());
        when(server.reloadableRegistries()).thenReturn(new ReloadableServerRegistries.Holder(access));
        when(server.registryAccess()).thenReturn(access);
        var level = mock(ServerLevel.class, withSettings().stubOnly());
        when(level.getServer()).thenReturn(server);
        when(level.registryAccess()).thenReturn(access);
        when(level.getRandom()).thenReturn(new LegacyRandomSource(777));
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        when(level.recipeAccess()).thenReturn(manager);
        dump(level,Path.of(args[0]));
        if (args.length > 1) BrewingTrace.run(access, level, server, Path.of(args[1]));
    }
}
