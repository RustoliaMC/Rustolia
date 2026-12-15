import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.server.Bootstrap;
import net.minecraft.tags.BlockTags;
import net.minecraft.tags.EnchantmentTags;
import net.minecraft.world.inventory.MenuType;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.enchantment.Enchantment;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.ChiseledBookShelfBlock;

/** Snapshot the table's ordered tag, item eligibility, level ranges and bookshelf tags. */
public class EnchantingDump {
    static void dump(RegistryAccess.Frozen access, Path path) throws Exception {
        var version = SharedConstants.getCurrentVersion();
        var root = new JsonObject();
        root.addProperty("format",1);
        root.addProperty("protocol",version.protocolVersion());
        root.addProperty("data_version",version.dataVersion().version());
        root.addProperty("menu_id",BuiltInRegistries.MENU.getId(MenuType.ENCHANTMENT));
        var registry = access.lookupOrThrow(Registries.ENCHANTMENT);
        var ordered = registry.getOrThrow(EnchantmentTags.IN_ENCHANTING_TABLE).stream().toList();
        var items = new ArrayList<ItemStack>();
        var input = new JsonArray();
        for (var item : BuiltInRegistries.ITEM) {
            var stack = new ItemStack(item);
            if (!stack.isEnchantable()) continue;
            var row = new JsonObject();
            row.addProperty("name",BuiltInRegistries.ITEM.getKey(item).toString());
            row.addProperty("value",stack.get(DataComponents.ENCHANTABLE).value());
            input.add(row);
            items.add(stack);
        }
        root.add("items",input);
        var rules = new JsonArray();
        for (var holder : ordered) {
            var enchantment = holder.value();
            var row = new JsonObject();
            row.addProperty("name",holder.getRegisteredName());
            row.addProperty("weight",enchantment.getWeight());
            if (enchantment.getMinLevel()!=1) throw new AssertionError(enchantment);
            var costs = new JsonArray();
            for (int level=1; level<=enchantment.getMaxLevel(); ++level) {
                var interval = new JsonArray();
                interval.add(enchantment.getMinCost(level));
                interval.add(enchantment.getMaxCost(level));
                costs.add(interval);
            }
            row.add("costs",costs);
            var primary = new JsonArray();
            for (int i=0; i<items.size(); ++i) {
                if (items.get(i).is(Items.BOOK) || enchantment.isPrimaryItem(items.get(i))) primary.add(i);
            }
            row.add("primary",primary);
            var conflicts = new JsonArray();
            for (int i=0; i<ordered.size(); ++i) {
                if (!Enchantment.areCompatible(holder,ordered.get(i))) conflicts.add(i);
            }
            row.add("conflicts",conflicts);
            rules.add(row);
        }
        root.add("rules",rules);
        var providers = new JsonArray();
        var transmitters = new JsonArray();
        var full = new JsonArray();
        for (var state : Block.BLOCK_STATE_REGISTRY) {
            int id = Block.getId(state);
            if (state.is(BlockTags.ENCHANTMENT_POWER_PROVIDER)) providers.add(id);
            if (state.is(BlockTags.ENCHANTMENT_POWER_TRANSMITTER)) transmitters.add(id);
            if (state.is(Blocks.CHISELED_BOOKSHELF) &&
                ChiseledBookShelfBlock.SLOT_OCCUPIED_PROPERTIES.stream().allMatch(p -> state.getValue(p))) full.add(id);
        }
        root.add("providers",providers);
        root.add("transmitters",transmitters);
        root.add("full",full);
        Files.createDirectories(path.getParent());
        var tmp = Files.createTempFile(path.getParent(),"enchanting-",".tmp");
        try {
            Files.writeString(tmp,root.toString());
            Files.move(tmp,path,StandardCopyOption.ATOMIC_MOVE,StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(tmp);
        }
        Bootstrap.realStdoutPrintln("TRACE enchanting items "+items.size()+" rules "+rules.size());
    }
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        dump(access,Path.of(args[0]));
        if (args.length>1) EnchantingTrace.run(access,Path.of(args[1]));
    }
}
