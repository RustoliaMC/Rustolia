import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.List;
import java.util.zip.CRC32;
import java.util.zip.CheckedOutputStream;
import com.google.gson.JsonObject;
import com.google.gson.JsonArray;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent.Cause;
import net.minecraft.core.Registry;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.BlockTags;
import net.minecraft.tags.TagLoader;
import net.minecraft.world.level.levelgen.carver.WorldCarver;
import com.mojang.serialization.JsonOps;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.IdMapper;
import net.minecraft.core.registries.Registries;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.LevelHeightAccessor;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.block.Block;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.blending.Blender;
import net.minecraft.world.level.levelgen.densityfunction.*;
import net.minecraft.world.level.levelgen.material.rule.MaterialRule;
import net.minecraft.world.level.levelgen.material.condition.MaterialCondition;
import net.minecraft.world.level.levelgen.synth.NormalNoise;

public final class TerrainDump {
    private static HolderLookup.Provider lookup;
    private static Holder<NoiseGeneratorSettings> current;
    private static PalettedContainerFactory palettes;
    private static void trace(String key, long seed, NoiseGeneratorSettings settings, RandomState random) {
        var router = settings.noiseRouter();
        var shape = settings.noiseSettings();
        Bootstrap.realStdoutPrintln("SEED " + key + " " + seed);
        for (int i = -32; i <= 32; ++i) {
            int x = i * 937499, y = (i + 32) * (shape.height() / 64) + shape.minY(), z = -i * 137;
            var row = new StringBuilder("POINT " + x + " " + y + " " + z);
            for (var channel : List.of(router.chunkSurfaceLevel(), router.finalDensity())) {
                row.append(' ').append(Float.floatToRawIntBits(random.sampleBlockValueUncached(channel, x, y, z)));
            }
            Bootstrap.realStdoutPrintln(row.toString());
        }
        if (settings.defaultBlock().is(Blocks.END_STONE)) {
            var biomes = TheEndBiomeSource.create(lookup.lookupOrThrow(Registries.BIOME)).createUncachedResolver(random);
            var rng = new LegacyRandomSource(4573L);
            for (int i = -66; i <= 444; ++i) {
                int cx = i <= 66 ? i : rng.nextInt(3750000) - 1875000;
                int cz = i <= 66 ? 0 : rng.nextInt(3750000) - 1875000;
                int qx = cx * 4 + (i & 3), qz = cz * 4 + (i & 3);
                float erosion = random.sampleBlockValueUncached(router.erosion(), qx * 4, 52, qz * 4);
                var biome = biomes.getNoiseBiome(qx, 13, qz).unwrapKey().orElseThrow().identifier();
                Bootstrap.realStdoutPrintln("END " + qx + " " + qz + " " + Float.floatToRawIntBits(erosion) + " " + biome);
            }
        }
        traceChunk(settings, random, seed, -144, 112);
        traceChunk(settings, random, seed, 0, 0);
        traceChunk(settings, random, seed, 29999792, -29999792);
    }

    private static void traceChunk(NoiseGeneratorSettings settings, RandomState random, long seed, int x, int z) {
        var shape = settings.noiseSettings();
        var router = settings.noiseRouter();
        var volume = new DensityVolume(16, shape.height(), 16, x, shape.minY(), z);
        try (var chunk = new NoiseChunk(random, null, settings, picker(settings), Blender.empty(), volume);
             var buffer = chunk.cachingSamplers().get(router.finalDensity()).sampleVolume(volume)) {
            var aquifer = chunk.aquifer();
            var heights = LevelHeightAccessor.create(shape.minY(), shape.height());
            var proto = new ProtoChunk(new ChunkPos(x >> 4, z >> 4), UpgradeData.EMPTY, heights, palettes, null);
            var floor = proto.getOrCreateHeightmapUnprimed(Heightmap.Types.OCEAN_FLOOR_WG);
            var top = proto.getOrCreateHeightmapUnprimed(Heightmap.Types.WORLD_SURFACE_WG);
            for (int dz = 0; dz < 16; ++dz) {
                for (int dx = 0; dx < 16; ++dx) {
                    var checksum = new CRC32();
                    char[] cells = new char[shape.height()];
                    for (int dy = shape.height() - 1; dy >= 0; --dy) {
                        float density = buffer.get(volume.indexUnchecked(dx,dy,dz));
                        int bits = Float.floatToRawIntBits(density);
                        for (int j = 0; j < 32; j += 8) checksum.update(bits >>> j);
                        var state = aquifer.computeSubstance(x + dx, shape.minY() + dy, z + dz, density);
                        if (state == null) state = settings.defaultBlock();
                        char code;
                        if (state.isAir()) code = 'A';
                        else if (state.is(Blocks.STONE)) code = 'S';
                        else if (state.is(Blocks.NETHERRACK)) code = 'N';
                        else if (state.is(Blocks.END_STONE)) code = 'E';
                        else if (state.is(Blocks.LAVA)) code = 'L';
                        else if (state.is(Blocks.WATER)) code = 'W';
                        else throw new AssertionError(state);
                        boolean post = aquifer.shouldScheduleFluidUpdate() && !state.getFluidState().isEmpty();
                        cells[dy] = post ? Character.toLowerCase(code) : code;
                        if (!state.isAir()) {
                            int y = shape.minY() + dy;
                            proto.getSection(dy >> 4).setBlockState(dx, y & 15, dz, state, false);
                            floor.update(dx, y, dz, state);
                            top.update(dx, y, dz, state);
                            if (post) proto.markPosForPostProcessing(new BlockPos(x + dx, y, z + dz));
                        }
                    }
                    Bootstrap.realStdoutPrintln("COLUMN " + checksum.getValue() + " " + new String(cells));
                }
            }
            surface(settings, random, seed, x, z, chunk, proto, heights);
        }
    }

    private static void surface(NoiseGeneratorSettings settings, RandomState random, long seed, int x, int z,
            NoiseChunk chunk, ProtoChunk proto, LevelHeightAccessor heights) {
        var biomes = lookup.lookupOrThrow(Registries.BIOME);
        var options = (settings.useLegacyRandomSource()
            ? List.of(Biomes.NETHER_WASTES, Biomes.CRIMSON_FOREST, Biomes.WARPED_FOREST, Biomes.BASALT_DELTAS, Biomes.SOUL_SAND_VALLEY)
            : List.of(Biomes.PLAINS, Biomes.DESERT, Biomes.SNOWY_SLOPES, Biomes.STONY_PEAKS, Biomes.SULFUR_CAVES,
                Biomes.FROZEN_OCEAN, Biomes.ERODED_BADLANDS, Biomes.DAPPLED_FOREST, Biomes.MANGROVE_SWAMP,
                Biomes.SWAMP, Biomes.BEACH, Biomes.WINDSWEPT_GRAVELLY_HILLS))
            .stream().map(key -> biomes.getOrThrow(key)).toList();
        var source = new FixedBiomeSource(options.getFirst());
        var generator = new NoiseBasedChunkGenerator(source, current);
        var context = new WorldGenerationContext(generator, heights);
        boolean end = settings.defaultBlock().is(Blocks.END_STONE);
        BiomeResolver resolver = end ? TheEndBiomeSource.create(biomes).createUncachedResolver(random)
            : x == 0 ? climate(settings, random)
            : (qx,qy,qz) -> options.get(Math.floorMod(qx * 7 + qy * 5 + qz, options.size()));
        var manager = new BiomeManager(resolver, BiomeManager.obfuscateSeed(seed));
        random.surfaceSystem().buildSurface(random, manager, context, proto, chunk, settings.materialRule().value(), null);
        traceStates("MATERIAL", settings, proto, chunk);
        var preset = settings.useLegacyRandomSource() ? MultiNoiseBiomeSourceParameterList.Preset.NETHER
            : MultiNoiseBiomeSourceParameterList.Preset.OVERWORLD;
        var terrainBiomes = end ? resolver : MultiNoiseBiomeSource.createFromList(
            new MultiNoiseBiomeSourceParameterList(preset, biomes).parameters()).createUncachedResolver(random);
        var rng = new WorldgenRandom(new LegacyRandomSource(0L));
        int minY = context.getMinGenY();
        var mask = new CarvingMask(minY + 1, minY + context.getGenDepth() - 8);
        for (int dx = -8; dx <= 8; ++dx) for (int dz = -8; dz <= 8; ++dz) {
            var origin = new ChunkPos((x >> 4) + dx, (z >> 4) + dz);
            var biome = terrainBiomes.getNoiseBiome(origin.x() * 4, 0, origin.z() * 4);
            int index = 0;
            for (var holder : biome.value().getGenerationSettings().getCarvers()) {
                var carver = holder.value();
                rng.setLargeFeatureSeed(seed + index++, origin.x(), origin.z());
                if (carver.isStartChunk(rng)) carver.carve(context, rng, proto.getPos(), origin, mask);
            }
        }
        var checksum = new CRC32();
        mask.visit((dx,dz,bottom,top) -> {
            for (int value : new int[]{dx,dz,bottom,top}) {
                for (int j = 0; j < 32; j += 8) checksum.update(value >>> j);
            }
        });
        Bootstrap.realStdoutPrintln("MASK " + checksum.getValue());
        if (!mask.isEmpty()) {
            var carverManager = manager.withDifferentSource(terrainBiomes);
            java.util.function.Function<BlockPos,Holder<Biome>> getter = carverManager::getBiome;
            try {
                var apply = NoiseBasedChunkGenerator.class.getDeclaredMethod("applyCarvingMask",
                    ChunkAccess.class, CarvingMask.class, RandomState.class, MaterialRule.class,
                    WorldGenerationContext.class, NoiseChunk.class, java.util.function.Function.class,
                    CarvingMask.Filter.class);
                apply.setAccessible(true);
                apply.invoke(generator, proto, mask, random, settings.materialRule().value(), context, chunk, getter, null);
            } catch (ReflectiveOperationException e) {
                throw new AssertionError(e);
            }
        }
        traceStates("CARVED", settings, proto, chunk);
    }

    private static void traceStates(String prefix, NoiseGeneratorSettings settings, ProtoChunk proto, NoiseChunk chunk) {
        int x = proto.getPos().getMinBlockX(), z = proto.getPos().getMinBlockZ();
        var shape = settings.noiseSettings();
        boolean[] flags = new boolean[shape.height()*256];
        var post = proto.getPostProcessing();
        for (int i = 0; i < post.length; ++i) {
            if (post[i] == null) continue;
            for (short packed : post[i]) {
                var pos = ProtoChunk.unpackOffsetCoordinates(packed, i + (shape.minY() >> 4), proto.getPos());
                flags[chunk.volume().indexUnchecked(pos.getX() & 15, pos.getY() - shape.minY(), pos.getZ() & 15)] = true;
            }
        }
        for (int dz = 0; dz < 16; ++dz) for (int dx = 0; dx < 16; ++dx) {
            var checksum = new CRC32();
            for (int dy = 0; dy < shape.height(); ++dy) {
                int id = Block.getId(proto.getBlockState(x + dx, shape.minY() + dy, z + dz));
                for (int j = 0; j < 32; j += 8) checksum.update(id >>> j);
                checksum.update(flags[chunk.volume().indexUnchecked(dx,dy,dz)] ? 1 : 0);
            }
            Bootstrap.realStdoutPrintln(prefix + " " + checksum.getValue());
        }
    }

    private static BiomeResolver climate(NoiseGeneratorSettings settings, RandomState random) {
        boolean nether = settings.useLegacyRandomSource();
        int minY = settings.noiseSettings().minY() >> 2;
        int height = nether ? 64 : 96;
        var preset = nether ? MultiNoiseBiomeSourceParameterList.Preset.NETHER
            : MultiNoiseBiomeSourceParameterList.Preset.OVERWORLD;
        var sampler = random.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
        var entries = new java.util.ArrayList<Holder<Biome>>(java.util.Collections.nCopies(144 * height, null));
        for (int x = -4; x <= 4; x += 4) for (int z = -4; z <= 4; z += 4) {
            var source = MultiNoiseBiomeSource.createFromList(
                new MultiNoiseBiomeSourceParameterList(preset, lookup.lookupOrThrow(Registries.BIOME)).parameters());
            var chunk = source.createResolverForChunk(sampler, x, minY, z, 4, height, 4);
            for (int sy = minY; sy < minY + height; sy += 4) {
                for (int qx = x; qx < x + 4; ++qx) for (int qy = sy; qy < sy + 4; ++qy) for (int qz = z; qz < z + 4; ++qz) {
                    entries.set(qx + 4 + (qz + 4) * 12 + (qy - minY) * 144, chunk.getNoiseBiome(qx,qy,qz));
                }
            }
        }
        return (qx,qy,qz) -> entries.get(qx + 4 + (qz + 4) * 12 + Math.clamp(qy - minY, 0, height - 1) * 144);
    }

    private static Aquifer.FluidPicker picker(NoiseGeneratorSettings settings) {
        try {
            var method = NoiseBasedChunkGenerator.class.getDeclaredMethod("createFluidPicker", NoiseGeneratorSettings.class);
            method.setAccessible(true);
            return (Aquifer.FluidPicker)method.invoke(null, settings);
        } catch (ReflectiveOperationException e) {
            throw new AssertionError(e);
        }
    }

    public static void main(String[] args) throws IOException {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var resources = new MultiPackResourceManager(PackType.SERVER_DATA,
                List.of(ServerPacksSource.createVanillaPackSource().fullResources()))) {
            var layers = RegistryLayer.createRegistryAccess();
            var tags = TagLoader.loadTagsForExistingRegistries(resources,
                layers.getLayer(RegistryLayer.STATIC), Cause.INITIAL);
            tags.forEach(Registry.PendingTags::apply);
        }
        lookup = VanillaRegistries.createWorldLookup();
        var ops = lookup.createSerializationContext(JsonOps.INSTANCE);
        var root = new JsonObject();
        var noises = new JsonObject();
        var functions = new JsonObject();
        var rules = new JsonObject();
        var settings = new JsonObject();
        for (var ref : lookup.lookupOrThrow(Registries.NOISE).listElements().toList()) {
            noises.add(ref.key().identifier().toString(), NormalNoise.DIRECT_CODEC.encodeStart(ops, ref.value()).getOrThrow());
        }
        for (var ref : lookup.lookupOrThrow(Registries.DENSITY_FUNCTION).listElements().toList()) {
            functions.add(ref.key().identifier().toString(), DensityFunctions.DIRECT_CODEC.encodeStart(ops, ref.value()).getOrThrow());
        }
        for (var ref : lookup.lookupOrThrow(Registries.MATERIAL_RULE).listElements().toList()) {
            rules.add(ref.key().identifier().toString(), MaterialRule.DIRECT_CODEC.encodeStart(ops, ref.value()).getOrThrow());
        }
        var conditions = new JsonObject();
        for (var ref : lookup.lookupOrThrow(Registries.MATERIAL_CONDITION).listElements().toList()) {
            conditions.add(ref.key().identifier().toString(), MaterialCondition.DIRECT_CODEC.encodeStart(ops, ref.value()).getOrThrow());
        }
        var carvers = new JsonObject();
        for (var ref : lookup.lookupOrThrow(Registries.CARVER).listElements().toList()) {
            carvers.add(ref.key().identifier().toString(), WorldCarver.DIRECT_CODEC.encodeStart(ops, ref.value()).getOrThrow());
        }
        var uncarvable = new JsonArray();
        BuiltInRegistries.BLOCK.getOrThrow(BlockTags.UNCARVABLE).stream()
            .forEach(block -> uncarvable.add(block.unwrapKey().orElseThrow().identifier().toString()));
        root.add("uncarvable", uncarvable);
        root.add("carvers", carvers);
        var temperatures = new JsonObject();
        for (var ref : lookup.lookupOrThrow(Registries.BIOME).listElements().toList()) {
            var climate = ref.value().climateSettings;
            var entry = new JsonObject();
            entry.addProperty("temperature", climate.temperature());
            entry.addProperty("modifier", climate.temperatureModifier().getSerializedName());
            var order = new JsonArray();
            for (var holder : ref.value().getGenerationSettings().getCarvers()) {
                order.add(holder.unwrapKey().orElseThrow().identifier().toString());
            }
            entry.add("carvers", order);
            temperatures.add(ref.key().identifier().toString(), entry);
        }
        root.add("conditions", conditions);
        root.add("temperatures", temperatures);
        var presets = List.of(NoiseGeneratorSettings.NETHER, NoiseGeneratorSettings.OVERWORLD,
            NoiseGeneratorSettings.LARGE_BIOMES, NoiseGeneratorSettings.AMPLIFIED, NoiseGeneratorSettings.END);
        for (var key : presets) {
            var preset = lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(key).value();
            settings.add(key.identifier().toString(), NoiseGeneratorSettings.DIRECT_CODEC.encodeStart(ops, preset).getOrThrow());
        }
        root.add("noises", noises);
        root.add("functions", functions);
        root.add("settings", settings);
        root.add("rules", rules);
        Path target = Path.of(args[0]);
        Files.createDirectories(target.getParent());
        Path temp = Files.createTempFile(target.getParent(), "terrain-", ".tmp");
        try {
            var checksum = new CRC32();
            try (var out = new DataOutputStream(new CheckedOutputStream(
                    new BufferedOutputStream(Files.newOutputStream(temp)), checksum))) {
                out.writeBytes("RTRN");
                out.writeInt(1);
                var version = SharedConstants.getCurrentVersion();
                out.writeInt(version.protocolVersion());
                out.writeInt(version.dataVersion().version());
                out.write(root.toString().getBytes(StandardCharsets.UTF_8));
                out.writeInt((int)checksum.getValue());
            }
            Files.move(temp, target, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(temp);
        }
        if (args.length > 1) {
            var biomes = lookup.lookupOrThrow(Registries.BIOME);
            var biomeIds = new IdMapper<Holder<Biome>>();
            biomes.listElements().forEach(biomeIds::add);
            palettes = new PalettedContainerFactory(Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY),
                Blocks.AIR.defaultBlockState(), null, Strategy.createForBiomes(biomeIds),
                biomes.getOrThrow(Biomes.PLAINS), null, null);
            for (var key : presets) {
                current = lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(key);
                var preset = current.value();
                for (long seed : new long[]{0L, -123456789L, Long.MAX_VALUE}) {
                    trace(key.identifier().toString(), seed, preset,
                        RandomState.create(lookup.lookupOrThrow(Registries.NOISE), seed, preset));
                }
            }
        }
    }
}
