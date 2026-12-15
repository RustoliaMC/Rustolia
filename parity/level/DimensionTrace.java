import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.LevelHeightAccessor;
import net.minecraft.world.level.dimension.LevelStem;
import net.minecraft.world.level.levelgen.NoiseBasedChunkGenerator;
import net.minecraft.world.level.levelgen.presets.WorldPresets;

public final class DimensionTrace {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var world = WorldPresets.createNormalWorldDimensions(VanillaRegistries.createWorldLookup());
        try (var out = Files.newBufferedWriter(Path.of(args[0]))) {
            for (var key : List.of(LevelStem.OVERWORLD, LevelStem.NETHER, LevelStem.END)) {
                var stem = world.get(key).orElseThrow();
                var id = stem.type().unwrapKey().orElseThrow().identifier();
                if (!id.equals(key.identifier()) || !(stem.generator() instanceof NoiseBasedChunkGenerator noise)) {
                    throw new AssertionError("Unexpected normal world stem " + key);
                }
                // Build sections describe the dimension, even when the noise
                // generator fills a shorter column, as it does in the Nether.
                var type = stem.type().value();
                var bounds = LevelHeightAccessor.create(type.minY(), type.height());
                out.write(id + " " + bounds.getMinSectionY() + " " + bounds.getSectionsCount()
                    + " " + type.logicalHeight() + " " + type.hasSkyLight()
                    + " " + type.coordinateScale() + " " + noise.getSeaLevel());
                out.newLine();
            }
        }
    }
}
