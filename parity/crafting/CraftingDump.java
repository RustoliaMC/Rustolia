import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonNull;
import io.netty.buffer.Unpooled;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.chat.Component;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.network.Filterable;
import net.minecraft.world.item.component.WrittenBookContent;
import net.minecraft.resources.Identifier;
import net.minecraft.world.item.DyeColor;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.ItemStackTemplate;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.level.block.entity.BannerPatternLayers;
import net.minecraft.world.level.block.entity.BannerPatterns;
import com.google.gson.JsonObject;
import com.mojang.serialization.JsonOps;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.crafting.*;

/** Preserve the iteration order of the running recipe manager. */
public class CraftingDump {
    private static void dump(RegistryAccess.Frozen access, RecipeManager manager, RecipeUnlocks unlocks, Path path) throws IOException {
        var root = new JsonObject();
        var version = SharedConstants.getCurrentVersion();
        root.addProperty("format", 1);
        root.addProperty("protocol", version.protocolVersion());
        root.addProperty("data_version", version.dataVersion().version());
        var ops = access.createSerializationContext(JsonOps.INSTANCE);
        var itemTags = new JsonObject();
        BuiltInRegistries.ITEM.getTags().forEach(tag -> {
            var items = new JsonArray();
            tag.forEach(item -> items.add(item.getRegisteredName()));
            itemTags.add("#" + tag.key().location(), items);
        });
        root.add("item_tags", itemTags);
        var recipes = new JsonArray();
        for (var holder : manager.recipes.byType(RecipeType.CRAFTING)) {
            var recipe = Recipe.DIRECT_CODEC.encodeStart(ops, holder.value()).getOrThrow().getAsJsonObject();
            recipe.addProperty("recipe", holder.id().identifier().toString());
            // IDs and groups share one sequence with every other recipe type.
            // The crafting subset alone cannot reconstruct either sequence.
            var ids = new JsonArray();
            manager.listDisplaysForRecipe(holder.id(), display -> {
                ids.add(display.id().index());
                display.group().ifPresent(group -> recipe.addProperty("display_group", group));
            });
            recipe.add("display_ids", ids);
            if (!ids.isEmpty()) unlocks.add(recipe, holder.id().identifier().toString());
            recipes.add(recipe);
        }
        root.add("recipes", recipes);
        // Iterate RecipeManager's shared display order, including the gaps
        // occupied by crafting, cooking and non-learnable entries.
        var stations = new JsonArray();
        var stationUnlocks = new RecipeUnlocks(access);
        for (var holder : manager.recipes.values()) {
            if (!(holder.value() instanceof SmithingRecipe || holder.value() instanceof StonecutterRecipe)) continue;
            var recipe = Recipe.DIRECT_CODEC.encodeStart(ops, holder.value()).getOrThrow().getAsJsonObject();
            var id = holder.id().identifier().toString();
            recipe.addProperty("recipe", id);
            manager.listDisplaysForRecipe(holder.id(), display -> {
                if (display.group().isPresent() || recipe.has("display_id")) {
                    throw new IllegalStateException("unexpected station display " + id);
                }
                recipe.addProperty("display_id", display.id().index());
            });
            if (recipe.has("display_id")) {
                stationUnlocks.add(recipe, id);
                stations.add(recipe);
            }
        }
        root.add("station_displays", stations);
        Files.createDirectories(path.getParent());
        var temporary = Files.createTempFile(path.getParent(), "crafting-", ".tmp");
        try {
            Files.writeString(temporary, root.toString());
            Files.move(temporary, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(temporary);
        }
        Bootstrap.realStdoutPrintln("TRACE crafting recipes " + recipes.size());
    }

    private static void displays(RegistryAccess.Frozen access, RecipeManager manager, Path path) throws IOException {
        var client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        class Wire {
            JsonArray packet(Packet<? super ClientGamePacketListener> packet) {
                var buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
                try {
                    client.codec().encode(buf, packet);
                    var bytes = new JsonArray();
                    while (buf.isReadable()) bytes.add(buf.readUnsignedByte());
                    return bytes;
                } finally {
                    buf.release();
                }
            }
        }
        var wire = new Wire();
        var root = new JsonObject();
        var rows = new JsonArray();
        var known = new ArrayList<ClientboundRecipeBookAddPacket.Entry>();
        for (var holder : manager.recipes.byType(RecipeType.CRAFTING)) {
            if (holder.value().isSpecial()) continue;
            manager.listDisplaysForRecipe(holder.id(), display -> {
                var row = new JsonObject();
                row.addProperty("recipe", holder.id().identifier().toString());
                row.addProperty("id", display.id().index());
                var entry = new ClientboundRecipeBookAddPacket.Entry(display, holder.value().showNotification(), true);
                row.add("add", wire.packet(new ClientboundRecipeBookAddPacket(List.of(entry), false)));
                row.add("ghost", wire.packet(new ClientboundPlaceGhostRecipePacket(7, display.display())));
                rows.add(row);
                known.add(new ClientboundRecipeBookAddPacket.Entry(display, false, display.id().index() % 2 == 0));
            });
        }
        root.add("entries", rows);
        root.add("initial", wire.packet(new ClientboundRecipeBookAddPacket(known, true)));
        root.add("remove", wire.packet(new ClientboundRecipeBookRemovePacket(
            known.stream().map(e -> e.contents().id()).toList())));
        Files.writeString(path, root.toString());
        Bootstrap.realStdoutPrintln("TRACE crafting displays " + rows.size());
    }

    // ShapelessRecipeMatchTest uses the four-argument, non-Bukkit constructor.
    // Ingredient.CODEC loses the predicate, so call matches on this instance directly.
    private static void renamedStone(CraftingComponents components, Path path) throws IOException {
        var predicate = Ingredient.ofStacks(List.of(new ItemStack(Items.STONE)));
        predicate.stackPredicate = stack -> stack.is(Items.STONE);
        var recipe = new ShapelessRecipe(new Recipe.CommonInfo(true),
            new CraftingRecipe.CraftingBookInfo(CraftingBookCategory.MISC, ""),
            new ItemStackTemplate(Items.DIAMOND), List.of(predicate, Ingredient.of(Items.STONE)));
        var fancy = new ItemStack(Items.STONE);
        fancy.set(DataComponents.CUSTOM_NAME, Component.literal("Fancy"));
        var fancy2 = new ItemStack(Items.STONE);
        fancy2.set(DataComponents.CUSTOM_NAME, Component.literal("Fancy2"));

        record Case(ItemStack first, ItemStack second, boolean junitExpected) {}
        var rows = new JsonArray();
        for (var pair : List.of(
                // predicate_plusRegular_renamedSatisfiesPredicateOnly
                new Case(fancy, new ItemStack(Items.STONE), true),
                new Case(fancy, fancy2, false),
                // predicate_plusRegular_noMatchingRegularItem
                new Case(new ItemStack(Items.STONE), new ItemStack(Items.DIRT), false))) {
            var input = CraftingInput.of(2, 1, List.of(pair.first(), pair.second()));
            var row = new JsonObject();
            row.add("first", components.saved(pair.first()));
            row.add("second", components.saved(pair.second()));
            row.addProperty("junit_expected", pair.junitExpected());
            row.addProperty("canvas_matches", recipe.matches(input, null));
            rows.add(row);
        }
        Files.writeString(path, rows.toString());
    }

    private static void trace(RegistryAccess.Frozen access, RecipeManager manager, Path path) throws IOException {
        var ops = access.createSerializationContext(JsonOps.INSTANCE);
        var out = Files.newBufferedWriter(path);
        var components = new CraftingComponents(access);
        class Oracle {
            int cases;
            JsonElement item(ItemStack stack) {
                if (stack.isEmpty()) return JsonNull.INSTANCE;
                var value = ItemStack.CODEC.encodeStart(ops, stack).getOrThrow().getAsJsonObject();
                if (!stack.getComponentsPatch().isEmpty()) value.add("nbt", components.saved(stack));
                return value;
            }

            void record(List<ItemStack> grid) throws IOException {
                int side = grid.size() == 4 ? 2 : 3;
                var positioned = CraftingInput.ofPositioned(side, side, grid);
                var input = positioned.input();
                // For the supported vanilla stacks no recipe needs a world.
                // Map extension without a map ID is never a match.
                var found = manager.getRecipeFor(RecipeType.CRAFTING, input, null);
                var row = new JsonObject();
                var items = new JsonArray();
                grid.forEach(stack -> items.add(item(stack)));
                row.add("grid", items);
                if (found.isPresent()) {
                    var holder = found.get();
                    var recipe = holder.value();
                    var result = recipe.assemble(input);
                    row.addProperty("recipe", holder.id().identifier().toString());
                    row.add("result", item(result));
                    if (result.is(Items.SUSPICIOUS_STEW) || result.is(Items.TIPPED_ARROW)
                            || result.is(Items.WRITTEN_BOOK)
                            || result.is(Items.FIREWORK_STAR) || result.is(Items.FIREWORK_ROCKET)
                            || result.is(Items.DECORATED_POT) || recipe instanceof DyeRecipe
                            || recipe instanceof BannerDuplicateRecipe || recipe instanceof ShieldDecorationRecipe) {
                        components.record(row, result);
                    }
                    var remaining = recipe.getRemainingItems(input);
                    var remainders = new JsonArray();
                    for (int i = 0; i < grid.size(); i++) {
                        int x = i % side - positioned.left(), y = i / side - positioned.top();
                        remainders.add(x >= 0 && y >= 0 && x < input.width() && y < input.height()
                            ? item(remaining.get(x + y * input.width())) : JsonNull.INSTANCE);
                    }
                    row.add("remaining", remainders);
                }
                out.write(row.toString());
                out.newLine();
                ++cases;
            }

            List<ItemStack> empty(int side) {
                return new ArrayList<>(Collections.nCopies(side * side, ItemStack.EMPTY));
            }

            ItemStack patterned(DyeColor color, int count) {
                var patterns = access.lookupOrThrow(Registries.BANNER_PATTERN);
                var layers = new BannerPatternLayers.Builder();
                for (int i = 0; i < count; ++i) {
                    var pattern = i % 2 == 0 ? BannerPatterns.STRIPE_BOTTOM : BannerPatterns.RHOMBUS_MIDDLE;
                    layers.add(patterns.getOrThrow(pattern), DyeColor.values()[i]);
                }
                var stack = new ItemStack(Items.BANNER.pick(color));
                stack.set(DataComponents.BANNER_PATTERNS, layers.build());
                return stack;
            }

            void banners() throws IOException {
                for (var color : DyeColor.values()) {
                    var source = patterned(color, 1 + color.ordinal() % 6);
                    var blank = new ItemStack(Items.BANNER.pick(color));
                    blank.set(DataComponents.REPAIR_COST, 9);
                    var grid = empty(color.ordinal() % 2 == 0 ? 2 : 3);
                    grid.set(1, source);
                    grid.set(grid.size() - 1, blank);
                    if (color.ordinal() % 2 != 0) Collections.reverse(grid);
                    record(grid);
                }
                var red = patterned(DyeColor.RED, 1);
                var blank = new ItemStack(Items.BANNER.red());
                record(List.of(red, new ItemStack(Items.BANNER.blue()), ItemStack.EMPTY, ItemStack.EMPTY));
                record(List.of(red, patterned(DyeColor.RED, 2), ItemStack.EMPTY, ItemStack.EMPTY));
                record(List.of(blank, patterned(DyeColor.RED, 7), ItemStack.EMPTY, ItemStack.EMPTY));
                record(List.of(blank, red, blank.copy(), ItemStack.EMPTY));
            }

            void shields() throws IOException {
                var blank = new ItemStack(Items.SHIELD);
                var white = new ItemStack(Items.BANNER.pick(DyeColor.WHITE));
                record(List.of(white, ItemStack.EMPTY, ItemStack.EMPTY, blank));

                var recolored = blank.copy();
                recolored.set(DataComponents.BASE_COLOR, DyeColor.RED);
                var source = patterned(DyeColor.LIGHT_BLUE, 7);
                source.set(DataComponents.REPAIR_COST, 9);
                record(List.of(recolored, source, ItemStack.EMPTY, ItemStack.EMPTY));

                var worn = blank.copy();
                worn.setDamageValue(13);
                var grid = empty(3);
                grid.set(1, patterned(DyeColor.CYAN, 3));
                grid.set(8, worn);
                record(grid);

                var decorated = blank.copy();
                decorated.set(DataComponents.BANNER_PATTERNS, source.get(DataComponents.BANNER_PATTERNS));
                record(List.of(decorated, white, ItemStack.EMPTY, ItemStack.EMPTY));
                record(List.of(blank, white, source, ItemStack.EMPTY));
                record(List.of(new ItemStack(Items.STONE), source, ItemStack.EMPTY, ItemStack.EMPTY));
            }

            void shape(ShapedRecipe recipe, int side, boolean mirror) throws IOException {
                int w = recipe.getWidth(), h = recipe.getHeight();
                if (w > side || h > side) return;
                var grid = empty(side);
                for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) {
                    var entry = recipe.getIngredients().get(y * w + x);
                    if (entry.isEmpty()) continue;
                    var options = entry.get().values;
                    int n = mirror ? options.size() - 1 : 0;
                    int slot = mirror ? (side - h + y) * side + side - 1 - x : y * side + x;
                    grid.set(slot, new ItemStack(options.get(n)));
                }
                record(grid);
            }

            void shapeless(CraftingRecipe recipe, int side, boolean reverse) throws IOException {
                var ingredients = recipe.placementInfo().ingredients();
                if (ingredients.size() > side * side) return;
                var grid = empty(side);
                for (int i = 0; i < ingredients.size(); ++i) {
                    var options = ingredients.get(i).values;
                    int n = reverse ? options.size() - 1 : 0;
                    int slot = reverse ? grid.size() - i - 1 : i;
                    grid.set(slot, new ItemStack(options.get(n)));
                }
                record(grid);
            }

            void manual(int side, String names) throws IOException {
                var grid = empty(side);
                int i = 0;
                for (String name : names.split(" ")) {
                    if (!name.equals("_")) {
                        var parts = name.split("/");
                        var base = BuiltInRegistries.ITEM.getValue(Identifier.withDefaultNamespace(parts[0]));
                        var stack = new ItemStack(base);
                        if (parts.length > 1 && Integer.parseInt(parts[1]) > 0) stack.setDamageValue(Integer.parseInt(parts[1]));
                        if (parts.length > 2) stack.set(DataComponents.REPAIR_COST, Integer.parseInt(parts[2]));
                        grid.set(i, stack);
                    }
                    ++i;
                }
                record(grid);
            }
        }
        try (out; components) {
            displays(access, manager, path.resolveSibling("displays.json"));
            PlacementTrace.run(manager, components, path.resolveSibling("placements.jsonl"));
            ConsumptionDump.dump(access, path.resolveSibling("consumption.json"));
            renamedStone(components, path.resolveSibling("renamed-stone.json"));
            var oracle = new Oracle();
            for (var holder : manager.recipes.byType(RecipeType.CRAFTING)) {
                var recipe = holder.value();
                if (recipe instanceof ShapedRecipe shaped) {
                    oracle.shape(shaped, 3, false);
                    oracle.shape(shaped, 3, true);
                    oracle.shape(shaped, 2, true);
                } else if (recipe instanceof ShapelessRecipe || recipe instanceof TransmuteRecipe || recipe instanceof DyeRecipe) {
                    oracle.shapeless(recipe, 3, false);
                    oracle.shapeless(recipe, 3, true);
                    oracle.shapeless(recipe, 2, true);
                }
            }
            for (String raw : List.of(
                    "_ brick _ brick _ brick _ brick _",
                    "_ brick/0/2 _ brick _ brick _ brick _",
                    "_ brick _ brick _ brick _ angler_pottery_sherd _",
                    "arrow arrow arrow arrow lingering_potion arrow arrow arrow arrow",
                    "bowl brown_mushroom red_mushroom allium",
                    "bowl red_mushroom red_mushroom allium cornflower",
                    "bowl brown_mushroom _ allium",
                    "paper gunpowder firework_star",
                    "paper gunpowder gunpowder",
                    "gunpowder red_dye", "firework_star green_dye",
                    "leather_helmet red_dye",
                    "diamond_pickaxe/1540/2 diamond_pickaxe/1500/3",
                    "stone_pickaxe/20 stone_pickaxe/50",
                    "stone_pickaxe iron_pickaxe",
                    "red_bundle red_dye", "blue_bundle red_dye", "filled_map map map",
                    "red_shulker_box blue_dye", "paper gunpowder", "stone", "_",
                    "red_banner red_banner", "water_bucket oak_log", "oak_planks birch_planks"
            )) oracle.manual(3, raw);
            var original = new ItemStack(Items.WRITTEN_BOOK);
            original.set(DataComponents.WRITTEN_BOOK_CONTENT, new WrittenBookContent(
                Filterable.passThrough("Log"), "Alex", 0,
                List.of(Filterable.passThrough(Component.literal("Day one"))), true));
            oracle.record(List.of(original, new ItemStack(Items.WRITABLE_BOOK), ItemStack.EMPTY, ItemStack.EMPTY));
            oracle.banners();
            oracle.shields();
            for (var potion : BuiltInRegistries.POTION.listElements().toList()) {
                var grid = oracle.empty(3);
                for (int i = 0; i < 9; ++i) grid.set(i, new ItemStack(Items.ARROW));
                var source = PotionContents.createItemStack(Items.LINGERING_POTION, potion);
                // ImbueRecipe copies only POTION_CONTENTS, never the whole patch.
                source.set(DataComponents.REPAIR_COST, 4);
                grid.set(4, source);
                oracle.record(grid);
            }
            Bootstrap.realStdoutPrintln("TRACE crafting comparisons " + oracle.cases);
        }
    }

    public static void main(String[] args) throws IOException {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var manager = new RecipeManager(access);
        manager.finalizeRecipeLoading(FeatureFlags.DEFAULT_FLAGS);
        var unlocks = new RecipeUnlocks(access);
        dump(access, manager, unlocks, Path.of(args[0]));
        if (args.length > 1) {
            var path = Path.of(args[1]);
            trace(access, manager, path);
            unlocks.trace(path.resolveSibling("unlocks.json"));
        }
    }
}
