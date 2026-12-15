import net.minecraft.util.RandomSource;
import net.minecraft.world.level.levelgen.*;

public final class RandomTrace {
    private final StringBuilder trace = new StringBuilder("TRACE");
    private void add(long value) { trace.append(' ').append(value); }
    private void add(float value) { add(Float.floatToRawIntBits(value)); }
    private void add(double value) { add(Double.doubleToRawLongBits(value)); }

    private void sample(RandomSource random, long seed) {
        add(random.nextInt());
        add(random.nextLong());
        add(random.nextBoolean() ? 1 : 0);
        add(random.nextFloat());
        add(random.nextDouble());
        add(random.triangle(-31.0, 1.25));
        add(random.triangle(5f, 0.375f));
        add(random.nextInt(-1000, 1000));
        add(random.nextIntBetweenInclusive(-7, 8));
        for (int bound : new int[]{1, 2, 17, 255, 256, 257, 123456789, Integer.MAX_VALUE}) {
            add(random.nextInt(bound));
        }
        for (int i = 0; i < 16; ++i) add(random.nextInt(1073741825));
        add(random.nextGaussian());
        add(random.nextGaussian());
        add(random.nextGaussian());
        random.setSeed(~seed);
        add(random.nextGaussian());
        random.consumeCount(47);
        add(random.fork().nextLong());
        var factory = random.forkPositional();
        add(factory.at(-1576, -64, 40).nextLong());
        add(factory.at(Integer.MAX_VALUE, Integer.MIN_VALUE, -1234567).nextLong());
        add(factory.fromHashOf("minecraft:terrain").nextLong());
        add(factory.fromHashOf("π😀").nextLong());
        add(factory.fromSeed(-123456789123456789L).nextLong());
        add(random.nextLong());
        if (random instanceof XoroshiroRandomSource xoroshiro) {
            add(xoroshiro.randomNumberGenerator.seedLo);
            add(xoroshiro.randomNumberGenerator.seedHi);
        }
    }

    private void world(RandomSource source, long seed) {
        var random = new WorldgenRandom(source);
        sample(random, seed);
        add(random.getCount());
        for (int x : new int[]{0, -1, 156, Integer.MIN_VALUE, 30000000}) {
            int z = ~x;
            long decoration = random.setDecorationSeed(seed, x, z);
            add(decoration);
            add(random.nextLong());
            random.setFeatureSeed(decoration, x, z);
            add(random.nextInt());
            random.setLargeFeatureSeed(seed, x, z);
            add(random.nextDouble());
            random.setLargeFeatureWithSalt(seed, x, z, 10387320);
            add(random.nextLong());
            add(random.getCount());
            add(WorldgenRandom.seedSlimeChunk(x, z, seed, 987234911L).nextLong());
        }
    }

    public static void main(String[] args) {
        for (long seed : new long[]{0L, 1L, -1L, Long.MAX_VALUE, Long.MIN_VALUE, -987654321098765432L, 0x123456789abcdef0L}) {
            var test = new RandomTrace();
            test.add(seed);
            test.sample(new LegacyRandomSource(seed), seed);
            test.sample(new XoroshiroRandomSource(seed), seed);
            test.sample(new XoroshiroRandomSource(seed, seed), seed);
            test.world(new LegacyRandomSource(seed), seed);
            test.world(new XoroshiroRandomSource(seed), seed);
            System.out.println(test.trace);
        }
    }
}
