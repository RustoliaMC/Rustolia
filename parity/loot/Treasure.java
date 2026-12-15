import io.papermc.paper.configuration.GlobalConfiguration;
import io.papermc.paper.configuration.WorldConfiguration;
import java.io.BufferedWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.SplittableRandom;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtOps;
import net.minecraft.resources.Identifier;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.RandomSequences;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.entity.ChestBlockEntity;
import net.minecraft.world.level.storage.loot.BuiltInLootTables;
import net.minecraft.world.level.storage.loot.LootParams;
import net.minecraft.world.level.storage.loot.LootTable;
import net.minecraft.world.level.storage.loot.parameters.LootContextParamSets;
import net.minecraft.world.level.storage.loot.parameters.LootContextParams;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.event.world.LootGenerateEvent;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

public final class Treasure {
    private static final int DUNGEON_SEEDS = 8192;

    // Include the buried chest from generation_parity and other saved chest
    // seeds. Zero uses the server's shared random sequence instead.
    private static Iterable<Long> seeds(int count) {
        var seeds = new LinkedHashSet<>(List.of(-630752490597695719L, 5101752944649672727L,
            -5152386875870763495L, 7455869984675822634L, Long.MIN_VALUE, Long.MAX_VALUE, -1L, 1L));
        var random = new SplittableRandom(5023L);
        while (seeds.size() < count) {
            long seed = random.nextLong();
            if (seed != 0) seeds.add(seed);
        }
        return seeds;
    }

    private static String slot(ItemStack stack) {
        if (stack.isEmpty()) return "-";
        var potion = stack.get(DataComponents.POTION_CONTENTS);
        var stored = stack.get(DataComponents.STORED_ENCHANTMENTS);
        String component = "";
        if (potion != null) {
            var type = potion.potion().orElseThrow();
            if (!potion.equals(new PotionContents(type))) throw new AssertionError("Custom potion " + potion);
            component = "@" + type.getRegisteredName();
        } else if (stored != null) {
            if (stored.size() != 1) throw new AssertionError("Unexpected enchantments " + stored);
            var entry = stored.entrySet().iterator().next();
            component = "@" + entry.getKey().getRegisteredName() + "=" + entry.getIntValue();
        }
        if (stack.getComponentsPatch().size() != (component.isEmpty() ? 0 : 1)) {
            throw new AssertionError("Unexpected components " + stack.getComponentsPatch());
        }
        return BuiltInRegistries.ITEM.getKey(stack.getItem()) + "=" + stack.getCount() + component;
    }

    private static void slots(BufferedWriter out, ChestBlockEntity chest) throws IOException {
        for (int i = 0; i < chest.getContainerSize(); i++) {
            out.write('\t');
            out.write(slot(chest.getItem(i)));
        }
        out.newLine();
    }

    private static void trace(BufferedWriter out, MinecraftServer server, BlockPos pos, LootParams params,
                              Identifier key, LootTable table, int count) throws IOException {
        for (long seed : seeds(count)) {
            var chest = new ChestBlockEntity(pos, Blocks.CHEST.defaultBlockState());
            table.fill(chest, params, seed);
            out.write(key + "\t" + seed);
            slots(out, chest);
        }

        // A zero LootTableSeed resolves through the table's random_sequence.
        // Keep the real per-world stream between fills and inspect its
        // SavedData codec without making an extra random draw.
        var worlds = new LinkedHashSet<>(List.of(0L, Long.MIN_VALUE, Long.MAX_VALUE, -630752490597695719L));
        var random = new SplittableRandom(5023L);
        while (worlds.size() < 8) worlds.add(random.nextLong());
        for (long world : worlds) {
            var sequences = new RandomSequences();
            doAnswer(call -> sequences.get(key, world)).when(server).getRandomSequence(key);
            for (int roll = 0; roll < 3; roll++) {
                sequences.setDirty(false);
                var chest = new ChestBlockEntity(pos, Blocks.CHEST.defaultBlockState());
                table.fill(chest, params, 0L);
                if (!sequences.isDirty()) throw new AssertionError("Named sequence was not used");
                var data = (CompoundTag) RandomSequences.CODEC.encodeStart(NbtOps.INSTANCE, sequences).getOrThrow();
                long[] source = data.getCompound("sequences").orElseThrow()
                    .getCompound(key.toString()).orElseThrow().getLongArray("source").orElseThrow();
                if (source.length != 2) throw new AssertionError("Unexpected Xoroshiro state");
                out.write(key + "\t0\t" + world + "\t" + roll + "\t" + source[0] + "\t" + source[1]);
                slots(out, chest);
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var tables = access.lookupOrThrow(Registries.LOOT_TABLE);
        // Paper's weighted loot entries read the global luck formula switch.
        var global = new GlobalConfiguration();
        global.misc = global.new Misc();
        var setter = GlobalConfiguration.class.getDeclaredMethod("set", GlobalConfiguration.class);
        setter.setAccessible(true);
        setter.invoke(null, global);
        var server = mock(MinecraftServer.class, withSettings().stubOnly());
        when(server.reloadableRegistries()).thenReturn(new ReloadableServerRegistries.Holder(access));
        var level = mock(ServerLevel.class, withSettings().stubOnly());
        var config = mock(WorldConfiguration.class);
        config.fixes = config.new Fixes();
        when(level.paperConfig()).thenReturn(config);
        when(level.getWorld()).thenReturn(mock(CraftWorld.class));
        when(level.getServer()).thenReturn(server);
        when(level.registryAccess()).thenReturn(access);
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        var pos = new BlockPos(-1719, 61, -951);
        var params = new LootParams.Builder(level)
            .withParameter(LootContextParams.ORIGIN, Vec3.atCenterOf(pos))
            .create(LootContextParamSets.CHEST);
        // Let CraftBukkit wrap and copy the actual stacks with no plugin edits.
        var plugins = mock(PluginManager.class);
        try (var bukkit = mockStatic(Bukkit.class);
             var out = Files.newBufferedWriter(Path.of(args[0]))) {
            bukkit.when(Bukkit::getPluginManager).thenReturn(plugins);
            var buried = BuiltInLootTables.BURIED_TREASURE;
            trace(out, server, pos, params, buried.identifier(), tables.getOrThrow(buried).value(), 128);
            // Exercise every enchantment in the loaded on_random_loot tag.
            var dungeon = BuiltInLootTables.SIMPLE_DUNGEON;
            trace(out, server, pos, params, dungeon.identifier(), tables.getOrThrow(dungeon).value(), DUNGEON_SEEDS);
            verify(plugins, times(128 + DUNGEON_SEEDS + 2 * 8 * 3)).callEvent(any(LootGenerateEvent.class));
        }
    }
}
