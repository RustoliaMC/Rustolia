import com.google.gson.JsonArray;
import com.google.gson.JsonNull;
import com.google.gson.JsonObject;
import com.mojang.serialization.JsonOps;
import io.papermc.paper.configuration.GlobalConfiguration;
import java.io.*;
import java.nio.file.*;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.enchantment.Enchantments;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.SignBlock;
import net.minecraft.world.level.block.piston.MovingPistonBlock;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import net.minecraft.world.level.storage.loot.*;
import net.minecraft.world.level.storage.loot.parameters.*;
import net.minecraft.world.level.storage.loot.predicates.LootItemCondition;
import net.minecraft.world.phys.Vec3;
import static org.mockito.Mockito.*;

/** Re-encode the actual loaded tables, including tool predicates referenced by name. */
public class LootDump {
    private static boolean supported(Block block) {
        // Sign text, wax and ink never affect the dropped item.
        if (block instanceof SignBlock) return true;
        if (!block.defaultBlockState().hasBlockEntity()) return !(block instanceof MovingPistonBlock);
        // Ordinary containers with no name, lock, loot table or custom data.
        // Their slot contents and accrued XP are handled by the world owner.
        return switch (BuiltInRegistries.BLOCK.getKey(block).getPath()) {
            case "chest", "furnace", "blast_furnace", "smoker", "barrel", "hopper",
                 "brewing_stand", "enchanting_table", "ender_chest", "lectern", "comparator",
                 "chiseled_bookshelf" -> true;
            default -> false;
        };
    }

    private static void dump(RegistryAccess.Frozen access, Path path) throws IOException {
        var root = new JsonObject();
        var version = SharedConstants.getCurrentVersion();
        root.addProperty("format", 3);
        root.addProperty("protocol", version.protocolVersion());
        root.addProperty("data_version", version.dataVersion().version());
        var ops = access.createSerializationContext(JsonOps.INSTANCE);
        var predicates = new JsonObject();
        var conditions = access.lookupOrThrow(Registries.PREDICATE);
        for (var condition : conditions) {
            predicates.add(conditions.getKey(condition).toString(),
                LootItemCondition.DIRECT_CODEC.encodeStart(ops, condition).getOrThrow());
        }
        root.add("predicates", predicates);
        var itemTags = new JsonObject();
        BuiltInRegistries.ITEM.getTags().forEach(tag -> {
            var items = new JsonArray();
            tag.forEach(item -> items.add(item.getRegisteredName()));
            itemTags.add("#" + tag.key().location(), items);
        });
        root.add("item_tags", itemTags);
        var blocks = new JsonObject();
        var tables = access.lookupOrThrow(Registries.LOOT_TABLE);
        for (var block : BuiltInRegistries.BLOCK) {
            // An absent entry means we cannot derive the result from block state alone.
            if (!supported(block)) continue;
            var id = BuiltInRegistries.BLOCK.getKey(block).toString();
            var key = block.getLootTable();
            if (key.isEmpty()) {
                blocks.add(id, JsonNull.INSTANCE);
            } else {
                var table = tables.getOrThrow(key.get()).value();
                blocks.add(id, LootTable.DIRECT_CODEC.encodeStart(ops, table).getOrThrow());
            }
        }
        root.add("blocks", blocks);
        Files.createDirectories(path.getParent());
        var temporary = Files.createTempFile(path.getParent(), "loot-", ".tmp");
        try {
            Files.writeString(temporary, root.toString());
            Files.move(temporary, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(temporary);
        }
    }

    private static void trace(RegistryAccess.Frozen access, Path path) throws ReflectiveOperationException, IOException {
        var config = new GlobalConfiguration();
        config.misc = config.new Misc();
        var setter = GlobalConfiguration.class.getDeclaredMethod("set", GlobalConfiguration.class);
        setter.setAccessible(true);
        setter.invoke(null, config);
        var player = mock(Player.class, withSettings().stubOnly());
        when(player.position()).thenReturn(Vec3.ZERO);
        var registries = new ReloadableServerRegistries.Holder(access);
        var server = mock(MinecraftServer.class, withSettings().stubOnly());
        when(server.reloadableRegistries()).thenReturn(registries);
        var level = mock(ServerLevel.class, withSettings().stubOnly());
        when(level.getServer()).thenReturn(server);
        when(level.registryAccess()).thenReturn(access);
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        var xpRandom = new LegacyRandomSource(0);
        when(level.getRandom()).thenReturn(xpRandom);
        var silk = new ItemStack(Items.DIAMOND_PICKAXE);
        var fortune = new ItemStack(Items.DIAMOND_PICKAXE);
        var enchantments = access.lookupOrThrow(Registries.ENCHANTMENT);
        silk.enchant(enchantments.getOrThrow(Enchantments.SILK_TOUCH), 1);
        fortune.enchant(enchantments.getOrThrow(Enchantments.FORTUNE), 3);
        var tools = List.of(ItemStack.EMPTY, new ItemStack(Items.WOODEN_PICKAXE),
            new ItemStack(Items.IRON_PICKAXE), new ItemStack(Items.SHEARS),
            new ItemStack(Items.IRON_SWORD), new ItemStack(Items.DIAMOND_PICKAXE),
            new ItemStack(Items.DIAMOND_SHOVEL), silk, fortune);
        try (var out = Files.newBufferedWriter(path)) {
            for (var block : BuiltInRegistries.BLOCK) {
                var id = BuiltInRegistries.BLOCK.getKey(block).getPath();
                // Trace spawner XP independently of the exported item tables.
                if (!supported(block) && !id.equals("spawner")) continue;
                if (id.equals("tall_grass") || id.equals("large_fern")) continue; // needs neighbours
                var table = block.getLootTable().map(registries::getLootTable).orElse(LootTable.EMPTY);
                var states = switch (id) {
                    case "oak_slab", "oak_door", "wheat", "snow", "candle", "sea_pickle",
                         "turtle_egg", "cave_vines", "sugar_cane", "lectern",
                         "chiseled_bookshelf" -> block.getStateDefinition().getPossibleStates();
                    default -> List.of(block.defaultBlockState());
                };
                for (var state : states) {
                    for (int i = 0; i < tools.size(); ++i) {
                        var tool = tools.get(i);
                        long seed = Block.getId(state) * 31337L + i;
                        if (id.equals("spawner") && tool.getItem() == Items.DIAMOND_PICKAXE) {
                            // Two zeros, two fourteens, or a rejected first nextInt(15) sample.
                            seed = tool == fortune ? 61L : tool == silk ? 62L : 186643064605892L;
                        }
                        var random = new LegacyRandomSource(seed);
                        xpRandom.setSeed(seed);
                        int experience = 0;
                        var result = new StringJoiner(",");
                        if (!state.requiresCorrectToolForDrops() || tool.isCorrectToolForDrops(state)) {
                            experience = block.getExpDrop(state, level, net.minecraft.core.BlockPos.ZERO, tool, true);
                            var params = new LootParams.Builder(level)
                                .withParameter(LootContextParams.ORIGIN, Vec3.ZERO)
                                .withParameter(LootContextParams.TOOL, tool)
                                .withParameter(LootContextParams.THIS_ENTITY, player)
                                .withParameter(LootContextParams.BLOCK_STATE, state)
                                .create(LootContextParamSets.BLOCK);
                            var context = new LootContext.Builder(params)
                                .withOptionalRandomSource(random).create(Optional.empty());
                            table.getRandomItemsRaw(context, stack -> {
                                if (!stack.isEmpty() && stack.isItemEnabled(FeatureFlags.DEFAULT_FLAGS)) {
                                    result.add(BuiltInRegistries.ITEM.getKey(stack.getItem()) + "=" + stack.getCount());
                                }
                            });
                        }
                        String held = tool.isEmpty() ? "-" : BuiltInRegistries.ITEM.getKey(tool.getItem()).toString();
                        if (tool == silk) held += "/silk_touch=1";
                        if (tool == fortune) held += "/fortune=3";
                        out.write(Block.getId(state) + "\t" + held + "\t" + seed + "\t" + result + "\t" + random.nextInt()
                            + "\t" + experience + "\t" + xpRandom.nextInt() + "\n");
                    }
                }
            }
        }
    }

    public static void main(String[] args) throws ReflectiveOperationException, IOException {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        dump(access, Path.of(args[0]));
        if (args.length > 1) trace(access, Path.of(args[1]));
    }
}
