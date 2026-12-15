import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent.Cause;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.Registry;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagLoader;
import net.minecraft.util.valueproviders.ConstantInt;
import net.minecraft.util.valueproviders.UniformInt;
import net.minecraft.world.attribute.EnvironmentAttributes;
import net.minecraft.world.entity.MobCategory;
import net.minecraft.world.level.biome.MultiNoiseBiomeSource;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterList;
import net.minecraft.world.level.dimension.BuiltinDimensionTypes;

public final class CreatureTables {
    public static void main(String[] args) throws IOException {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var resources = new MultiPackResourceManager(PackType.SERVER_DATA,
                List.of(ServerPacksSource.createVanillaPackSource().fullResources()))) {
            var layers = RegistryLayer.createRegistryAccess();
            var tags = TagLoader.loadTagsForExistingRegistries(resources, layers.getLayer(RegistryLayer.STATIC), Cause.INITIAL);
            var lookups = TagLoader.buildUpdatedLookups(layers.getAccessForLoading(RegistryLayer.WORLD), tags);
            var world = RegistryDataLoader.load(resources, lookups, RegistryDataLoader.WORLD_REGISTRIES,
                Runnable::run, Cause.INITIAL).join();
            tags.forEach(Registry.PendingTags::apply);
            var rows = tables(layers.replaceFrom(RegistryLayer.WORLD, world).compositeAccess());
            if (!rows.equals(tables(VanillaRegistries.createWorldLookup()))) {
                throw new AssertionError("Creature tables differ between vanilla bootstrap and bundled data pack");
            }
            Files.write(Path.of(args[0]), rows);
        }
    }

    private static List<String> tables(HolderLookup.Provider lookup) {
        var source = MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(
            MultiNoiseBiomeSourceParameterList.Preset.OVERWORLD, lookup.lookupOrThrow(Registries.BIOME)).parameters());
        var dimension = lookup.lookupOrThrow(Registries.DIMENSION_TYPE).getOrThrow(BuiltinDimensionTypes.OVERWORLD)
            .value().attributes();
        var probability = EnvironmentAttributes.CREATURE_WORLD_GEN_SPAWN_PROBABILITY;
        var spawns = EnvironmentAttributes.NATURAL_MOB_SPAWNS;
        var rows = new ArrayList<String>();
        for (var biome : source.possibleBiomes()) {
            var attrs = biome.value().getAttributes();
            float chance = attrs.applyModifier(probability, dimension.applyModifier(probability, probability.defaultValue()));
            var settings = attrs.applyModifier(spawns, dimension.applyModifier(spawns, spawns.defaultValue()));
            var row = new StringBuilder(biome.unwrapKey().orElseThrow().identifier().toString())
                .append('\t').append(Float.floatToRawIntBits(chance));
            for (var entry : settings.getMobsToSpawn(MobCategory.CREATURE).unwrap()) {
                var count = entry.value().count();
                if (count.minInclusive() == count.maxInclusive() ? !(count instanceof ConstantInt) : !(count instanceof UniformInt)) {
                    throw new AssertionError("Unsupported group size provider " + count);
                }
                row.append('\t').append(BuiltInRegistries.ENTITY_TYPE.getKey(entry.value().type()))
                    .append(',').append(entry.weight()).append(',').append(count.minInclusive()).append(',').append(count.maxInclusive());
            }
            rows.add(row.toString());
        }
        Collections.sort(rows); // Keep each weighted list in selection order.
        return rows;
    }
}
