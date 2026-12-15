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
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.tags.ItemTags;
import net.minecraft.world.item.DyeColor;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.crafting.CraftingInput;
import net.minecraft.world.item.crafting.RecipeManager;
import net.minecraft.world.item.crafting.RecipeType;

/** Resolve complete grids with Canvas's ordered recipe manager. Feed real
 * assembled stars into subsequent fades and rockets, retaining slot order. */
public final class FireworkTrace {
    private final RegistryAccess.Frozen access;
    private final RecipeManager manager;
    private final CraftingComponents components;
    private final BufferedWriter out;
    private int matches, rejected;

    private FireworkTrace(RegistryAccess.Frozen access, CraftingComponents components, BufferedWriter out) {
        this.access = access;
        this.manager = new RecipeManager(access);
        this.components = components;
        this.out = out;
    }

    private JsonElement item(ItemStack stack) {
        if (stack.isEmpty()) return JsonNull.INSTANCE;
        var ops = access.createSerializationContext(JsonOps.INSTANCE);
        var value = ItemStack.CODEC.encodeStart(ops, stack).getOrThrow().getAsJsonObject();
        if (!stack.getComponentsPatch().isEmpty()) value.add("nbt", components.saved(stack));
        return value;
    }

    private ItemStack record(int side, boolean valid, ItemStack... stacks) throws IOException {
        var grid = new ArrayList<>(Collections.nCopies(side * side, ItemStack.EMPTY));
        for (int i = 0; i < stacks.length; ++i) grid.set(i, stacks[i]);
        var positioned = CraftingInput.ofPositioned(side, side, grid);
        var input = positioned.input();
        var found = manager.getRecipeFor(RecipeType.CRAFTING, input, null);
        if (found.isPresent() != valid) throw new AssertionError("Unexpected recipe for " + grid + " " + found);
        var row = new JsonObject();
        var items = new JsonArray();
        for (var stack : grid) {
            var value = item(stack);
            // A compound's NBT key order can differ from the input patch's
            // insertion order, which survives transmutation on the wire.
            if (stack.getComponentsPatch().size() > 1) {
                var packet = new JsonObject();
                components.record(packet, stack);
                value.getAsJsonObject().add("creative", packet.get("creative"));
            }
            items.add(value);
        }
        row.add("grid", items);
        var result = ItemStack.EMPTY;
        if (found.isPresent()) {
            var holder = found.get();
            var recipe = holder.value();
            result = recipe.assemble(input);
            if (!result.is(Items.FIREWORK_STAR) && !result.is(Items.FIREWORK_ROCKET))
                throw new AssertionError("Unexpected output " + result);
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
            ++matches;
        } else {
            ++rejected;
        }
        out.write(row.toString());
        out.newLine();
        return result;
    }

    private static ItemStack dye(DyeColor color) {
        return new ItemStack(Items.DYE.pick(color));
    }

    private void cases() throws IOException {
        var empty = ItemStack.EMPTY;
        var fuel = new ItemStack(Items.GUNPOWDER);
        var shell = new ItemStack(Items.PAPER);
        var bare = new ItemStack(Items.FIREWORK_STAR);
        var trail = new ItemStack(Items.DIAMOND);
        var twinkle = new ItemStack(Items.GLOWSTONE_DUST);
        var burst = new ItemStack(Items.FEATHER);
        var large = new ItemStack(Items.FIRE_CHARGE);
        var star = new ItemStack(Items.GOLD_NUGGET);
        var red = dye(DyeColor.RED);
        var blue = dye(DyeColor.BLUE);
        var lime = dye(DyeColor.LIME);
        for (var color : DyeColor.values()) {
            var dye = dye(color);
            var plain = record(2, true, empty, fuel, dye);
            var faded = record(2, true, plain, dye);
            record(3, true, empty, shell, plain, empty, fuel, empty, faded);
        }
        var shapes = new ArrayList<>(List.of(empty, burst, large, star));
        for (var skull : BuiltInRegistries.ITEM.getOrThrow(ItemTags.SKULLS)) shapes.add(new ItemStack(skull));
        for (var shape : shapes) for (int effects = 0; effects < 4; ++effects) {
            var first = record(3, true, blue, shape, empty, (effects & 1) != 0 ? trail : empty,
                red, (effects & 2) != 0 ? twinkle : empty, fuel, empty, blue);
            record(3, true, empty, lime, blue, empty, first, lime);
        }
        // Stacked items contribute once per occupied slot. Re-fading replaces
        // the previous fade list and retains unrelated target components.
        var many = record(3, true, red, red, lime, blue, fuel.copyWithCount(32), red, blue, red, lime);
        var faded = record(3, true, lime, blue, red, lime, blue, red, lime, blue, many.copyWithCount(4));
        var again = record(2, true, red.copyWithCount(31), faded);
        var repaired = again.copy();
        repaired.set(DataComponents.REPAIR_COST, 7);
        record(2, true, repaired, blue, lime);
        var blankFade = record(2, true, blue, empty, bare, red);
        var bright = record(3, true, twinkle, star, trail, red, fuel, lime);
        var mixed = record(2, true, blue, bright, empty, red);
        for (int duration = 1; duration <= 3; ++duration) {
            var second = duration >= 2 ? fuel : empty;
            var third = duration >= 3 ? fuel : empty;
            record(2, true, shell.copyWithCount(5), fuel.copyWithCount(6), second, third);
            record(3, true, second, bare, shell, third, empty, fuel);
            record(3, true, faded, second, shell, third, fuel, bare, empty, mixed);
            record(3, true, mixed, second, shell, third, fuel, bare, empty, faded);
            record(3, true, repaired, mixed, many, again, blankFade, shell, fuel, second, third);
        }
        record(3, true, faded, mixed, bright, again, shell, fuel, many, blankFade, mixed.copyWithCount(11));
        for (var invalid : List.of(
            List.of(fuel), List.of(shell), List.of(bare), List.of(bare, bare, blue),
            List.of(bare, shell), List.of(bare, fuel), List.of(red, trail, twinkle),
            List.of(fuel, trail, twinkle, star), List.of(red, fuel, fuel), List.of(fuel, blue, trail, trail),
            List.of(fuel, blue, twinkle, twinkle), List.of(red, fuel, star, star),
            List.of(fuel, blue, large, burst), List.of(fuel, red, bare), List.of(red, mixed, faded),
            List.of(red, many, twinkle), List.of(shell, fuel, fuel, fuel, fuel), List.of(shell, shell, fuel),
            List.of(shell, red, fuel), List.of(shell, fuel, new ItemStack(Items.STONE)))) {
            record(invalid.size() <= 4 ? 2 : 3, false, invalid.toArray(ItemStack[]::new));
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        try (var components = new CraftingComponents(access);
             var out = Files.newBufferedWriter(Path.of(args[0]))) {
            var trace = new FireworkTrace(access, components, out);
            trace.cases();
            Bootstrap.realStdoutPrintln("TRACE fireworks matches " + trace.matches + " rejected " + trace.rejected);
        }
    }
}
