import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.inventory.MenuType;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.enchantment.Enchantment;
import net.minecraft.world.item.enchantment.EnchantmentHelper;

/** Anvils use the full set of enchantments and supported, not primary, items. */
public class AnvilDump {
    static void dump(RegistryAccess.Frozen access, Path path) throws Exception {
        var version = SharedConstants.getCurrentVersion();
        var root = new JsonObject();
        root.addProperty("format", 1);
        root.addProperty("protocol", version.protocolVersion());
        root.addProperty("data_version", version.dataVersion().version());
        root.addProperty("menu_id", BuiltInRegistries.MENU.getId(MenuType.ANVIL));
        var enchantments = access.lookupOrThrow(Registries.ENCHANTMENT).listElements().toList();
        var rules = new JsonArray();
        for (var holder : enchantments) {
            var rule = new JsonObject();
            var enchantment = holder.value();
            rule.addProperty("name", holder.getRegisteredName());
            rule.addProperty("max", enchantment.getMaxLevel());
            rule.addProperty("fee", enchantment.getAnvilCost());
            var conflicts = new JsonArray();
            for (var other : enchantments) {
                if (!holder.equals(other) && !Enchantment.areCompatible(holder, other)) {
                    conflicts.add(other.getRegisteredName());
                }
            }
            rule.add("conflicts", conflicts);
            rules.add(rule);
        }
        root.add("rules", rules);

        var input = new JsonArray();
        var stacks = BuiltInRegistries.ITEM.stream().map(ItemStack::new).toList();
        for (var stack : stacks) {
            if (stack.isEmpty()) continue;
            var row = new JsonObject();
            row.addProperty("name", BuiltInRegistries.ITEM.getKey(stack.getItem()).toString());
            row.addProperty("title", stack.getHoverName().getString());
            row.addProperty("stores", EnchantmentHelper.canStoreEnchantments(stack));
            var materials = new JsonArray();
            if (stack.isDamageableItem()) {
                for (var other : stacks) {
                    if (!other.isEmpty() && stack.isValidRepairItem(other)) {
                        materials.add(BuiltInRegistries.ITEM.getKey(other.getItem()).toString());
                    }
                }
            }
            row.add("materials", materials);
            var accepts = new JsonArray();
            for (var holder : enchantments) {
                if (holder.value().canEnchant(stack)) accepts.add(holder.getRegisteredName());
            }
            row.add("accepts", accepts);
            input.add(row);
        }
        root.add("items", input);
        Files.createDirectories(path.getParent());
        var tmp = Files.createTempFile(path.getParent(), "anvil-", ".tmp");
        try {
            Files.writeString(tmp, root.toString());
            Files.move(tmp, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(tmp);
        }
        Bootstrap.realStdoutPrintln("TRACE anvil items " + input.size() + " rules " + rules.size());
    }
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        dump(access, Path.of(args[0]));
        if (args.length > 1) AnvilTrace.run(access, Path.of(args[1]));
    }
}
