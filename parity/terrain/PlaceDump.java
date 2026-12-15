import java.io.*;
import java.nio.file.Path;
import java.util.*;
import java.util.zip.DeflaterOutputStream;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.ResourceKey;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.levelgen.NoiseGeneratorSettings;
import net.minecraft.nbt.*;
import net.minecraft.world.RandomizableContainer;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.entity.BlockEntity;

// PlaceCommand can reference templates outside every natural start pool.
// Keep the block order of each palette and delegate state transforms to
// the actual Block implementations (rails, jigsaws and stairs in particular).
public final class PlaceDump {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((manager,lookup) -> {
            var root = new CompoundTag();
            var templates = new CompoundTag();
            var transforms = new CompoundTag();
            var seen = new HashSet<Integer>();
            for (var key : manager.listTemplates().distinct().sorted().toList()) {
                var template = manager.get(key).orElseThrow();
                var tag = new CompoundTag();
                var size = template.getSize();
                tag.putIntArray("size", new int[] {size.getX(), size.getY(), size.getZ()});
                var palettes = new ListTag();
                for (var palette : template.palettes) {
                    var result = new CompoundTag();
                    var cells = new int[4 * palette.blocks().size()];
                    int n = 0;
                    for (var b : palette.blocks()) {
                        var pos = b.pos();
                        int id = Block.getId(b.state());
                        if (seen.add(id)) {
                            var variants = new int[12];
                            for (var m : Mirror.values()) for (var r : Rotation.values()) {
                                variants[4*m.ordinal()+r.ordinal()] = Block.getId(b.state().mirror(m).rotate(r));
                            }
                            transforms.putIntArray(Integer.toString(id), variants);
                        }
                        if (b.state().hasBlockEntity()) {
                            BlockEntity entity = b.nbt() == null ? null : BlockEntity.loadStatic(pos, b.state(), b.nbt(), lookup);
                            if (entity == null) entity = ((EntityBlock)b.state().getBlock()).newBlockEntity(pos, b.state());
                            if (entity != null) {
                                var data = entity.saveWithFullMetadata(lookup);
                                if (b.nbt() != null && entity instanceof RandomizableContainer) data.putBoolean("rollSeed", true);
                                result.put(Integer.toString(n / 4), data);
                            }
                        }
                        cells[n++] = pos.getX();
                        cells[n++] = pos.getY();
                        cells[n++] = pos.getZ();
                        cells[n++] = id;
                    }
                    result.putIntArray("cells", cells);
                    palettes.add(result);
                }
                tag.put("palettes", palettes);
                var bytes = new ByteArrayOutputStream();
                try (var out = new DataOutputStream(new DeflaterOutputStream(bytes))) {
                    NbtIo.writeAnyTag(tag, out);
                }
                templates.putByteArray(key.toString(), bytes.toByteArray());
            }
            root.put("templates", templates);
            root.put("transforms", transforms);
            var links = new CompoundTag();
            var biomes = lookup.lookupOrThrow(Registries.BIOME);
            for (var key : List.of(NoiseGeneratorSettings.OVERWORLD, NoiseGeneratorSettings.NETHER,
                    NoiseGeneratorSettings.END)) {
                var preset = key == NoiseGeneratorSettings.NETHER ? MultiNoiseBiomeSourceParameterList.Preset.NETHER
                    : MultiNoiseBiomeSourceParameterList.Preset.OVERWORLD;
                BiomeSource source = key == NoiseGeneratorSettings.END ? TheEndBiomeSource.create(biomes)
                    : MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(preset, biomes).parameters());
                var steps = FeatureSorter.buildFeaturesPerStep(List.copyOf(source.possibleBiomes()),
                    b -> b.value().getGenerationSettings().features(), true);
                for (int step = 0; step < steps.size(); step++) {
                    var features = steps.get(step).features();
                    for (int index = 0; index < features.size(); index++) {
                        var configured = features.get(index).feature().getRegisteredNameIfPresent();
                        if (configured.isPresent()) links.putString(key.identifier().getPath() + "/" + step + "/" + index, configured.get());
                    }
                }
            }
            root.put("links", links);
            keys(root, lookup, Registries.FEATURE);
            keys(root, lookup, Registries.TEMPLATE_POOL);
            keys(root, lookup, Registries.STRUCTURE);
            TemplateDump.writeSnapshot(Path.of(args[0]), "RPLC", root);
        });
    }

    private static <T> void keys(CompoundTag root, RegistryAccess lookup, ResourceKey<Registry<T>> type) {
        var names = new ListTag();
        for (var id : lookup.lookupOrThrow(type).keySet()) names.add(StringTag.valueOf(id.toString()));
        root.put(type.identifier().getPath(), names);
    }
}
