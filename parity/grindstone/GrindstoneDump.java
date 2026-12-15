import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.server.Bootstrap;
import net.minecraft.tags.EnchantmentTags;
import net.minecraft.world.inventory.MenuType;

public class GrindstoneDump {
    static void dump(RegistryAccess.Frozen access, Path path) throws Exception {
        var version = SharedConstants.getCurrentVersion();
        var root = new JsonObject();
        root.addProperty("format", 1);
        root.addProperty("protocol", version.protocolVersion());
        root.addProperty("data_version", version.dataVersion().version());
        root.addProperty("menu_id", BuiltInRegistries.MENU.getId(MenuType.GRINDSTONE));
        var rules = new JsonArray();
        for (var holder : access.lookupOrThrow(Registries.ENCHANTMENT).listElements().toList()) {
            var rule = new JsonObject();
            rule.addProperty("name", holder.getRegisteredName());
            rule.addProperty("curse", holder.is(EnchantmentTags.CURSE));
            var costs = new JsonArray();
            // ItemEnchantments can contain levels above the normal maximum.
            for (int n = 1; n <= 255; ++n) costs.add(holder.value().getMinCost(n));
            rule.add("costs", costs);
            rules.add(rule);
        }
        root.add("rules", rules);
        Files.createDirectories(path.getParent());
        var tmp = Files.createTempFile(path.getParent(), "grindstone-", ".tmp");
        try {
            Files.writeString(tmp, root.toString());
            Files.move(tmp, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(tmp);
        }
        Bootstrap.realStdoutPrintln("TRACE grindstone rules " + rules.size());
    }
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        dump(access, Path.of(args[0]));
        if (args.length > 1) GrindstoneTrace.run(access, Path.of(args[1]));
    }
}
