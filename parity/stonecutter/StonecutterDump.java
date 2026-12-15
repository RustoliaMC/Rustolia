import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import io.netty.buffer.Unpooled;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.Comparator;
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.ClientboundUpdateRecipesPacket;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.MenuType;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.crafting.*;
import net.minecraft.world.item.crafting.display.SlotDisplay;

public class StonecutterDump {
    static ClientboundUpdateRecipesPacket update(RecipeManager manager) {
        return new ClientboundUpdateRecipesPacket(manager.getSynchronizedItemProperties(),
            manager.getSynchronizedStonecutterRecipes());
    }
    static void dump(RegistryAccess.Frozen access, RecipeManager manager, Path path) throws Exception {
        var version = SharedConstants.getCurrentVersion();
        var root = new JsonObject();
        root.addProperty("format", 1);
        root.addProperty("protocol", version.protocolVersion());
        root.addProperty("data_version", version.dataVersion().version());
        root.addProperty("menu_id", BuiltInRegistries.MENU.getId(MenuType.STONECUTTER));
        var update = update(manager);
        var client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        var buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        try {
            client.codec().encode(buf, update);
            root.addProperty("packet", buf.readVarInt());
        } finally {
            buf.release();
        }
        var properties = new JsonObject();
        // These are unordered sets in Java. Use registry order for reproducibility.
        update.itemSets().entrySet().stream().sorted(Comparator.comparing(e -> e.getKey().identifier())).forEach(e -> {
            var members = new JsonArray();
            BuiltInRegistries.ITEM.stream().map(ItemStack::new).filter(e.getValue()::test)
                .forEach(item -> members.add(item.typeHolder().getRegisteredName()));
            properties.add(e.getKey().identifier().toString(), members);
        });
        root.add("properties", properties);
        var rules = new JsonArray();
        for (var entry : update.stonecutterRecipes().entries()) {
            var holder = entry.recipe().recipe().orElseThrow();
            var rule = new JsonObject();
            rule.addProperty("name", holder.id().identifier().toString());
            var members = entry.input().values;
            if (members.size() != 1 || members.unwrapKey().isPresent()) {
                throw new IllegalStateException("expected a single direct ingredient " + holder.id());
            }
            rule.addProperty("input", members.get(0).getRegisteredName());
            var grid = new SingleRecipeInput(new ItemStack(members.get(0).value()));
            var output = holder.value().assemble(grid);
            if (output.isEmpty() || !output.getComponentsPatch().isEmpty()
                    || !(entry.recipe().optionDisplay() instanceof SlotDisplay.ItemStackSlotDisplay display)
                    || !ItemStack.matches(output, display.stack().create())) {
                throw new IllegalStateException("unsupported result " + holder.id());
            }
            rule.addProperty("output", output.typeHolder().getRegisteredName());
            rule.addProperty("count", output.getCount());
            rules.add(rule);
        }
        root.add("rules", rules);
        Files.createDirectories(path.getParent());
        var tmp = Files.createTempFile(path.getParent(), "stonecutter-", ".tmp");
        try {
            Files.writeString(tmp, root.toString());
            Files.move(tmp, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(tmp);
        }
        Bootstrap.realStdoutPrintln("TRACE stonecutter rules " + rules.size() + ", properties " + properties.size());
    }
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var manager = new RecipeManager(access);
        manager.finalizeRecipeLoading(FeatureFlags.DEFAULT_FLAGS);
        dump(access, manager, Path.of(args[0]));
        if (args.length > 1) StonecutterTrace.run(access, manager, Path.of(args[1]));
    }
}
