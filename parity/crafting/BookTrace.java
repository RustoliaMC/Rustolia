import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonNull;
import com.google.gson.JsonObject;
import com.mojang.serialization.JsonOps;
import java.io.BufferedWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Optional;
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.chat.Component;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.network.Filterable;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.component.WritableBookContent;
import net.minecraft.world.item.component.WrittenBookContent;
import net.minecraft.world.item.crafting.BookCloningRecipe;
import net.minecraft.world.item.crafting.CraftingInput;
import net.minecraft.world.item.crafting.RecipeManager;
import net.minecraft.world.item.crafting.RecipeType;

/** Compare book cloning, including returned source stacks and the actual
 * component codecs for writable materials and signed books of every generation. */
public final class BookTrace {
    private final RegistryAccess.Frozen access;
    private final RecipeManager manager;
    private final CraftingComponents components;
    private final BufferedWriter out;
    private int matched, rejected;

    private BookTrace(RegistryAccess.Frozen access, CraftingComponents components, BufferedWriter out) {
        this.access = access;
        this.manager = new RecipeManager(access);
        this.components = components;
        this.out = out;
    }

    private JsonElement item(ItemStack stack) {
        if (stack.isEmpty()) return JsonNull.INSTANCE;
        var ops = access.createSerializationContext(JsonOps.INSTANCE);
        var value = ItemStack.CODEC.encodeStart(ops, stack).getOrThrow().getAsJsonObject();
        value.add("nbt", components.saved(stack));
        return value;
    }

    private ItemStack record(int side, boolean valid, ItemStack... stacks) throws IOException {
        var grid = new ArrayList<>(Collections.nCopies(side * side, ItemStack.EMPTY));
        for (int i = 0; i < stacks.length; ++i) grid.set(i, stacks[i]);
        var positioned = CraftingInput.ofPositioned(side, side, grid);
        var input = positioned.input();
        var found = manager.getRecipeFor(RecipeType.CRAFTING, input, null);
        if (found.isPresent() != valid) throw new AssertionError("Unexpected book match " + grid);
        var row = new JsonObject();
        var items = new JsonArray();
        for (var stack : grid) {
            var value = item(stack);
            if (stack.is(Items.WRITTEN_BOOK) || stack.is(Items.WRITABLE_BOOK))
                components.record(value.getAsJsonObject(), stack);
            items.add(value);
        }
        row.add("grid", items);
        var result = ItemStack.EMPTY;
        if (found.isPresent()) {
            var holder = found.get();
            if (!(holder.value() instanceof BookCloningRecipe recipe)) throw new AssertionError(holder);
            result = recipe.assemble(input);
            row.addProperty("recipe", holder.id().identifier().toString());
            row.add("result", item(result));
            components.record(row, result);
            var remaining = recipe.getRemainingItems(input);
            var remainders = new JsonArray();
            for (int i = 0; i < grid.size(); ++i) {
                int x = i % side - positioned.left(), y = i / side - positioned.top();
                remainders.add(x >= 0 && y >= 0 && x < input.width() && y < input.height()
                    ? item(remaining.get(x + y * input.width())) : JsonNull.INSTANCE);
            }
            row.add("remaining", remainders);
            ++matched;
        } else {
            ++rejected;
        }
        out.write(row.toString());
        out.newLine();
        return result;
    }

    private static ItemStack signed(WrittenBookContent content) {
        var stack = new ItemStack(Items.WRITTEN_BOOK);
        stack.set(DataComponents.WRITTEN_BOOK_CONTENT, content);
        return stack;
    }

    private static ItemStack draft(List<Filterable<String>> pages) {
        var stack = new ItemStack(Items.WRITABLE_BOOK);
        stack.set(DataComponents.WRITABLE_BOOK_CONTENT, new WritableBookContent(pages));
        return stack;
    }

    private void cases() throws IOException {
        var empty = ItemStack.EMPTY;
        var blank = new ItemStack(Items.WRITABLE_BOOK);
        var missing = new ItemStack(Items.WRITTEN_BOOK);
        var original = signed(new WrittenBookContent(Filterable.passThrough("Field notes"), "Mira", 0,
            List.of(Filterable.passThrough(Component.literal("A quiet pond."))), false));

        // Use the actual output as the next source, including the rejected
        // third attempt. Blank slots on the left exercise remainder offsets.
        var first = record(2, true, empty, original, empty, blank);
        var second = record(3, true, empty, empty, empty, empty, blank, blank, empty, blank, first);
        record(2, false, second, blank);
        record(2, true, blank, blank, blank, original.copyWithCount(16));
        record(3, true, blank, blank, blank, blank, first.copyWithCount(6), blank, blank, blank, blank);

        var lines = List.of(Filterable.passThrough("A path: \"birch\" \\ 雪 🌙\nSecond line"),
            new Filterable<>("Early notes", Optional.of("Edited")), Filterable.passThrough(""),
            new Filterable<>("Raw", Optional.of("")));
        var draft = draft(lines);
        var pages = lines.stream().map(line -> line.<Component>map(Component::literal)).toList();
        var title = new Filterable<>("Field notes 雪", Optional.of("Notes"));
        for (int generation = 0; generation <= 3; ++generation) {
            for (boolean resolved : List.of(false, true)) {
                var book = signed(new WrittenBookContent(title, "Mira", generation, pages, resolved));
                record(3, generation < 2, empty, draft, empty, book, empty, empty, blank);
            }
        }
        record(2, true, signed(WrittenBookContent.EMPTY), blank);
        record(2, true, draft, signed(new WrittenBookContent(Filterable.passThrough(""), "", 0, List.of(), false)));
        record(2, true, draft(List.of(Filterable.passThrough(""))), original);
        var named = original.copyWithCount(3);
        named.set(DataComponents.CUSTOM_NAME, Component.literal("Notebook 雪"));
        var namedCopy = record(3, true, draft, empty, blank, empty, named);
        record(2, true, namedCopy, blank);

        // The limits here belong to the serialized content. Pages are
        // literal text, including escaped characters and a surrogate pair.
        var limit = Filterable.passThrough("x".repeat(1022) + "🌙");
        var full = new ArrayList<>(Collections.nCopies(100, Filterable.passThrough("p")));
        full.set(99, limit);
        var longTitle = Filterable.passThrough("🌙".repeat(16));
        record(2, true, draft(full), signed(new WrittenBookContent(longTitle, "Mira", 1,
            List.of(limit.<Component>map(Component::literal)), true)));
        // Signed content has no 100-page limit in the pinned codec.
        record(2, true, blank, signed(new WrittenBookContent(title, "Mira", 0,
            Collections.nCopies(101, Filterable.passThrough(Component.literal("p"))), true)));

        record(2, false, original);
        record(2, false, blank);
        record(2, false, blank, draft);
        record(2, false, missing, blank);
        record(2, false, original, first, blank);
        record(2, false, blank, missing, first);
        record(3, false, original, new ItemStack(Items.BOOK));
        record(3, false, draft, original, empty, blank, new ItemStack(Items.PAPER));
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        try (var components = new CraftingComponents(access);
             var out = Files.newBufferedWriter(Path.of(args[0]))) {
            var trace = new BookTrace(access, components, out);
            trace.cases();
            Bootstrap.realStdoutPrintln("TRACE book clones " + trace.matched + " rejected " + trace.rejected);
        }
    }
}
