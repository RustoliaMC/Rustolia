import java.io.*;
import java.nio.file.*;
import java.util.List;
import java.util.zip.CRC32;
import java.util.zip.CheckedOutputStream;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.Registries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.data.worldgen.TerrainProvider;
import net.minecraft.util.BoundedFloatFunction;
import net.minecraft.util.CubicSpline;
import net.minecraft.util.Interval;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.biome.Climate;
import net.minecraft.world.level.biome.MultiNoiseBiomeSource;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterList;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterList.Preset;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import net.minecraft.world.level.levelgen.NoiseGeneratorSettings;
import net.minecraft.world.level.levelgen.RandomState;
import net.minecraft.world.level.levelgen.densityfunction.SamplerContext;

/** Runtime vanilla parameter points and independent search results. */
public final class ClimateDump {
    private static List<Climate.Parameter> axes(Climate.ParameterPoint p) {
        return List.of(p.temperature(), p.humidity(), p.continentalness(), p.erosion(), p.depth(), p.weirdness());
    }

    private static void write(DataOutputStream out, Preset preset,
            Climate.ParameterList<ResourceKey<Biome>> parameters) throws IOException {
        out.writeUTF(preset.id().toString());
        out.writeInt(parameters.values().size());
        for (var entry : parameters.values()) {
            var point = entry.getFirst();
            for (var axis : axes(point)) {
                out.writeInt(Math.toIntExact(axis.min()));
                out.writeInt(Math.toIntExact(axis.max()));
            }
            out.writeInt(Math.toIntExact(point.offset()));
            out.writeUTF(entry.getSecond().identifier().toString());
        }
    }

    private static void trace(Climate.ParameterList<ResourceKey<Biome>> parameters, Climate.TargetPoint target) {
        var nearest = parameters.findValue(target);
        var brute = parameters.findValueBruteForce(target);
        Bootstrap.realStdoutPrintln("TRACE " + target.temperature() + " " + target.humidity() + " "
            + target.continentalness() + " " + target.erosion() + " " + target.depth() + " "
            + target.weirdness() + " " + nearest.identifier() + " " + brute.identifier());
    }

    private static void compare(Preset preset, Climate.ParameterList<ResourceKey<Biome>> parameters) {
        Bootstrap.realStdoutPrintln("PRESET " + preset.id() + " " + parameters.values().size());
        for (float temperature : new float[]{0f, 0.2f, 0.4f, 0.2f, -0.45f, -0.15f, 0.55f}) {
            trace(parameters, Climate.target(temperature, 0f, 0f, 0f, 0f, 0f));
        }
        var rng = new LegacyRandomSource(-987654321L);
        for (int i = 0; i < 512; ++i) {
            trace(parameters, Climate.target(rng.nextFloat()*3-1.5f, rng.nextFloat()*3-1.5f,
                rng.nextFloat()*3-1.5f, rng.nextFloat()*3-1.5f, rng.nextFloat()*3-1.5f, rng.nextFloat()*3-1.5f));
        }
        // Inclusive interval endpoints have frequent ties. Preserve query order
        // so the patched Java last-returned leaf participates in every tie.
        for (int i = 0; i < parameters.values().size(); i += 13) {
            var p = parameters.values().get(i).getFirst();
            trace(parameters, new Climate.TargetPoint(p.temperature().min(), p.humidity().min(),
                p.continentalness().min(), p.erosion().min(), p.depth().min(), p.weirdness().min()));
            trace(parameters, new Climate.TargetPoint(p.temperature().max(), p.humidity().max(),
                p.continentalness().max(), p.erosion().max(), p.depth().max(), p.weirdness().max()));
        }
    }

    private enum Axis implements BoundedFloatFunction<float[]> {
        CONTINENTS, EROSION, FOLDED_RIDGES;
        @Override public float apply(float[] input) { return input[ordinal()]; }
        @Override public Interval range() { return Interval.INFINITE; }
    }

    private static void spline(DataOutputStream out, CubicSpline<Axis> value) throws IOException {
        if (value instanceof CubicSpline.Constant<Axis> constant) {
            out.writeByte(0);
            out.writeFloat(constant.value());
            return;
        }
        var multi = (CubicSpline.Multipoint<Axis>)value;
        out.writeByte(1 + multi.coordinate().ordinal());
        out.writeInt(multi.values().size());
        for (int i = 0; i < multi.values().size(); ++i) {
            out.writeFloat(multi.locations()[i]);
            out.writeFloat(multi.derivatives()[i]);
            spline(out, multi.values().get(i));
        }
    }

    private static void seeded() {
        Bootstrap.bootStrap();
        var lookup = VanillaRegistries.createWorldLookup();
        var noises = lookup.lookupOrThrow(Registries.NOISE);
        for (var key : List.of(NoiseGeneratorSettings.NETHER, NoiseGeneratorSettings.OVERWORLD,
                NoiseGeneratorSettings.LARGE_BIOMES, NoiseGeneratorSettings.AMPLIFIED)) {
            var settings = lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(key).value();
            var preset = key == NoiseGeneratorSettings.NETHER ? Preset.NETHER : Preset.OVERWORLD;
            for (long seed : new long[]{0L, -123456789L, Long.MAX_VALUE}) {
                var list = MultiNoiseBiomeSourceParameterList.knownPresets().get(preset);
                var random = RandomState.create(noises, seed, settings);
                var sampler = random.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
                var channels = List.of(sampler.temperature(), sampler.humidity(), sampler.continentalness(),
                    sampler.erosion(), sampler.depth(), sampler.weirdness());
                Bootstrap.realStdoutPrintln("SEED " + key.identifier() + " " + seed);
                for (int i = -40; i <= 40; ++i) {
                    int x = i * 187499, y = i * 2, z = -i * 137;
                    var target = sampler.sample(x, y, z);
                    var biome = list.findValue(target);
                    var row = new StringBuilder("POINT");
                    for (var channel : channels) {
                        row.append(' ').append(Float.floatToRawIntBits(channel.sampleValue(x * 4, y * 4, z * 4)));
                    }
                    Bootstrap.realStdoutPrintln(row.append(' ').append(biome.identifier()).toString());
                }
                // A new index starts with an empty last-winner cache.
                var source = MultiNoiseBiomeSource.createFromList(
                    new MultiNoiseBiomeSourceParameterList(preset, lookup.lookupOrThrow(Registries.BIOME)).parameters());
                int start = preset == Preset.NETHER ? 0 : -4;
                int sections = preset == Preset.NETHER ? 8 : 24;
                int qx = -99 * 4;
                int qz = 37 * 4;
                var resolver = source.createResolverForChunk(sampler, qx, start * 4, qz, 4, sections * 4, 4);
                for (int s = 0; s < sections; ++s) {
                    String[] biomes = new String[64];
                    for (int x = 0; x < 4; ++x) {
                        for (int y = 0; y < 4; ++y) {
                            for (int z = 0; z < 4; ++z) {
                                var biome = resolver.getNoiseBiome(qx + x, (start + s) * 4 + y, qz + z);
                                biomes[(y << 4) | (z << 2) | x] = biome.unwrapKey().orElseThrow().identifier().toString();
                            }
                        }
                    }
                    Bootstrap.realStdoutPrintln("SECTION " + String.join(" ", biomes));
                }
            }
        }
    }

    public static void main(String[] args) throws IOException {
        SharedConstants.tryDetectVersion();
        var known = MultiNoiseBiomeSourceParameterList.knownPresets();
        var order = List.of(Preset.OVERWORLD, Preset.NETHER);
        Path target = Path.of(args[0]);
        Files.createDirectories(target.getParent());
        Path temp = Files.createTempFile(target.getParent(), "climate-", ".tmp");
        try {
            var checksum = new CRC32();
            try (var out = new DataOutputStream(new CheckedOutputStream(
                    new BufferedOutputStream(Files.newOutputStream(temp)), checksum))) {
                out.writeBytes("RCLM");
                out.writeInt(2);
                var version = SharedConstants.getCurrentVersion();
                out.writeInt(version.protocolVersion());
                out.writeInt(version.dataVersion().version());
                for (var preset : order) write(out, preset, known.get(preset));
                for (boolean amplified : new boolean[]{false, true}) {
                    spline(out, TerrainProvider.overworldOffset(Axis.CONTINENTS, Axis.EROSION, Axis.FOLDED_RIDGES, amplified));
                }
                out.writeInt((int)checksum.getValue());
            }
            Files.move(temp, target, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
            if (args.length > 1) {
                for (var preset : order) compare(preset, known.get(preset));
                seeded();
            }
        } finally {
            Files.deleteIfExists(temp);
        }
    }
}
