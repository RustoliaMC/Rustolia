import net.minecraft.util.RandomSource;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.densityfunction.DensityBuffer;
import net.minecraft.world.level.levelgen.densityfunction.DensityVolume;
import net.minecraft.world.level.levelgen.synth.*;

/** Trace the scalar, derivative and volume paths of the compiled noise classes. */
@SuppressWarnings("deprecation")
public final class NoiseTrace {
    private final StringBuilder line = new StringBuilder("TRACE");
    private void write(float value) { line.append(' ').append(Float.floatToRawIntBits(value)); }

    private void sample(Noise noise) {
        double[][] points = {
            {0, 0, 0}, {-0.125, -64, 0.125}, {12.345, -567.891, 0.00001},
            {0.5, 0.5, 0.5}, {-10, 40, -31}, {255.999, 256, -255.999},
            {16777216.25, 89.25, -16777216.75}, {-29999999, 319, 29999999},
            {-33554432, 0, 67108864}, {54.125, 54.125, 11.5}
        };
        for (var p : points) {
            write(noise.get(p[0], p[2]));
            write(noise.get(p[0], p[1], p[2]));
            if (noise instanceof PerlinNoise perlin) {
                float[] derivatives = {0.125f, 0f, -0.25f};
                write(perlin.noiseWithDerivative(p[0], p[1], p[2], derivatives));
                for (float d : derivatives) write(d);
            }
        }
        var volume = new DensityVolume(4, 7, 3, -1577, -63, 27, 4, 8, 3);
        var buffer = DensityBuffer.createUnpooled(volume.size());
        buffer.fill(0.125f);
        noise.addToVolume(buffer, volume, 0.03125, -0.44, 0.75f);
        for (float value : buffer.values) write(value);
    }

    private void sampleNormal(RandomSource source, NormalNoise parameters, boolean nether) {
        write(parameters.range().min());
        write(parameters.range().max());
        sample(nether ? parameters.createForLegacyNetherBiome(source) : parameters.create(source));
    }

    private void run(RandomSource source) {
        sample(new PerlinNoise(source));
        sample(new SimplexNoise(source));
        sample(new SimplexNoise(source, true));
        var parity = NormalNoise.createParity(-6, 1.0, 0.0, 0.25, 1.5, 0.5);
        sampleNormal(source, parity, false);
        sampleNormal(source, parity, true);
        sampleNormal(source, NormalNoise.builder().setBaseOctave(-2).setOctaveCount(3).build(), true);
        sampleNormal(source, NormalNoise.builder().setBaseOctave(3).setOctaveCount(4)
            .setAmplitudeModifier(2, 0.0).setBaseAmplitude(0.875).build(), false);
        sampleNormal(source, NormalNoise.builder().setBaseOctave(-4).setOctaveCount(6)
            .setNormalize(false).setBaseAmplitude(1.5).build(), false);
        sampleNormal(source, NormalNoise.builder().setBaseOctave(-10).setOctaveCount(8)
            .setLegacyNormalization().setAmplitudeModifier(0,0.0).setAmplitudeModifier(2,0.25).build(), false);
        sampleNormal(source, NormalNoise.createParity(-1,0.0,0.0), false);
        line.append(' ').append(source.nextLong());
        System.out.println(line);
    }

    public static void main(String[] args) {
        for (long seed : new long[]{0L, -1L, Long.MAX_VALUE, Long.MIN_VALUE, -987654321098765432L, 0x123456789abcdef0L}) {
            new NoiseTrace().run(new LegacyRandomSource(seed));
            new NoiseTrace().run(new XoroshiroRandomSource(seed));
            new NoiseTrace().run(new WorldgenRandom(new XoroshiroRandomSource(seed)));
        }
    }
}
