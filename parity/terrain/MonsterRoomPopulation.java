import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import io.papermc.paper.configuration.WorldConfiguration;
import java.io.*;
import java.util.*;
import java.util.zip.DeflaterOutputStream;
import net.minecraft.core.*;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.ClientboundLevelChunkPacketData;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.*;
import net.minecraft.world.level.*;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.blending.Blender;
import net.minecraft.world.level.levelgen.placement.FeaturePlacer;
import static org.mockito.Mockito.*;

// Generate ordinary Overworld terrain with Canvas, then replay the features
// supported by this profile in the original biome and generation step order.
public final class MonsterRoomPopulation {
    public static void main(String[] args) throws IOException {
        OreDump.main(args);
        var job = new MonsterRoomPopulation();
        // Request the chest before its neighboring spawner. The last
        // chunk contains one ordinary and one deep room.
        job.generate(0L, 7, -7);
        job.generate(0L, 6, -7);
        job.generate(0L, 4, -6);
    }
    private final LevelHeightAccessor heights = LevelHeightAccessor.create(-64, 384);
    private final WorldGenRegion region = mock(WorldGenRegion.class, withSettings().stubOnly());
    private final NoiseBasedChunkGenerator generator;
    private final List<FeatureSorter.StepFeatureData> steps;
    private final Map<ChunkPos, ProtoChunk> carverChunks = new HashMap<>();

    private MonsterRoomPopulation() {
        var settings = OreDump.lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(NoiseGeneratorSettings.OVERWORLD);
        var source = MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(
            MultiNoiseBiomeSourceParameterList.Preset.OVERWORLD, OreDump.lookup.lookupOrThrow(Registries.BIOME)).parameters());
        generator = new NoiseBasedChunkGenerator(source, settings);
        steps = FeatureSorter.buildFeaturesPerStep(List.copyOf(source.possibleBiomes()),
            b -> b.value().getGenerationSettings().features(), true);
        var server = mock(ServerLevel.class, withSettings().stubOnly());
        var chunkSource = mock(ServerChunkCache.class, withSettings().stubOnly());
        when(server.getChunkSource()).thenReturn(chunkSource);
        when(chunkSource.getGenerator()).thenReturn(generator);
        var config = mock(WorldConfiguration.class);
        config.environment = config.new Environment();
        when(server.paperConfig()).thenReturn(config);
        when(server.registryAccess()).thenReturn((RegistryAccess.Frozen)OreDump.lookup);
        when(region.getMinecraftWorld()).thenReturn(server);
        when(region.getChunk(anyInt(), anyInt())).thenAnswer(call ->
            carverChunks.computeIfAbsent(new ChunkPos(call.getArgument(0), call.getArgument(1)), this::chunk));
        OreDump.levelFactory = ignored -> server;
    }

    private ProtoChunk chunk(ChunkPos pos) {
        return new ProtoChunk(pos, UpgradeData.EMPTY, heights, OreDump.palettes, null);
    }

    // Keep only the BlockEntityInfo list from the chunk stream codec. This
    // invokes getUpdateTag and Paper's sanitizer on the reloaded entities.
    private String updates(List<BlockEntity> entities) {
        var chunk = mock(LevelChunk.class, withSettings().stubOnly());
        when(chunk.getSections()).thenReturn(new LevelChunkSection[0]);
        when(chunk.getHeightmaps()).thenReturn(List.of());
        when(chunk.canvas$getAllBlockEntities()).thenReturn(entities.toArray(BlockEntity[]::new));
        var out = new RegistryFriendlyByteBuf(Unpooled.buffer(), (RegistryAccess)OreDump.lookup);
        try {
            ClientboundLevelChunkPacketData.STREAM_CODEC.encode(out, new ClientboundLevelChunkPacketData(chunk, null));
            if (out.readVarInt() != 0 || out.readVarInt() != 0) throw new AssertionError("nonempty chunk header");
            return HexFormat.of().formatHex(ByteBufUtil.getBytes(out));
        } finally {
            out.release();
        }
    }

    private void generate(long seed, int cx, int cz) throws IOException {
        var grid = new OreDump.Grid(cx, cz, seed, heights);
        carverChunks.clear();
        var state = RandomState.create(OreDump.lookup.lookupOrThrow(Registries.NOISE), seed, generator.generatorSettings().value());
        var source = generator.getBiomeSource();
        var biomes = new BiomeManager(source.createUncachedResolver(state), BiomeManager.obfuscateSeed(seed));
        var regionRandom = OreDump.regionRandom(state);
        var world = grid.level(biomes, generator, regionRandom.at(new ChunkPos(cx, cz).getWorldPosition()));
        var manager = new StructureManager(world, new WorldOptions(seed, false, false), null);
        for (int i = 0; i < 25; i++) {
            var chunk = chunk(new ChunkPos(cx + i % 5 - 2, cz + i / 5 - 2));
            grid.chunks()[i] = chunk;
            generator.createBiomes(state, Blender.empty(), manager, chunk).join();
            chunk.setPersistedStatus(ChunkStatus.BIOMES);
            generator.buildTerrain(chunk, Blender.empty(), state, manager, biomes, region, source.possibleBiomes()).join();
            chunk.setPersistedStatus(ChunkStatus.TERRAIN);
            Heightmap.primeHeightmaps(chunk, EnumSet.of(Heightmap.Types.MOTION_BLOCKING,
                Heightmap.Types.MOTION_BLOCKING_NO_LEAVES, Heightmap.Types.WORLD_SURFACE, Heightmap.Types.OCEAN_FLOOR));
        }
        for (int z = cz - 1; z <= cz + 1; z++) for (int x = cx - 1; x <= cx + 1; x++) {
            var sourceWorld = grid.level(biomes, generator, regionRandom.at(new ChunkPos(x, z).getWorldPosition()));
            var placer = new FeaturePlacer(sourceWorld, generator);
            var random = new WorldgenRandom(new XoroshiroRandomSource(0L));
            var origin = new BlockPos(x * 16, -64, z * 16);
            long populationSeed = random.setDecorationSeed(seed, x * 16, z * 16);
            var eligible = new HashSet<Holder<Biome>>();
            for (int dz = -1; dz <= 1; dz++) for (int dx = -1; dx <= 1; dx++)
                for (var section : grid.chunk(x + dx, z + dz).getSections())
                    section.getBiomes().getAll(eligible::add);
            for (int step = 0; step < steps.size(); step++) {
                var features = steps.get(step).features();
                for (int index = 0; index < features.size(); index++) {
                    var feature = features.get(index);
                    if (!OreDump.included(feature, step)) continue;
                    if (eligible.stream().noneMatch(b -> b.value().getGenerationSettings().hasFeature(feature))) continue;
                    random.setFeatureSeed(populationSeed, index, step);
                    placer.placeWithBiomeCheck(feature, random, origin);
                }
            }
        }
        var bytes = new ByteArrayOutputStream();
        var target = grid.chunk(cx, cz);
        try (var output = new DataOutputStream(new DeflaterOutputStream(bytes))) {
            for (int z = 0; z < 16; z++) for (int x = 0; x < 16; x++)
                for (int y = -64; y < 320; y++)
                    output.writeInt(Block.getId(target.getBlockState(16 * cx + x, y, 16 * cz + z)));
        }
        var row = new StringBuilder("DUNGEON " + seed + " " + cx + " " + cz + " ");
        row.append(HexFormat.of().formatHex(bytes.toByteArray()));
        var reloaded = new ArrayList<BlockEntity>();
        grid.rooms().forEach((pos, entity) -> {
            if (pos.getX() >> 4 != cx || pos.getZ() >> 4 != cz) return;
            row.append(' ').append(OreDump.entityNbt(entity));
            var saved = entity.saveWithFullMetadata(OreDump.lookup);
            var loaded = Objects.requireNonNull(BlockEntity.loadStatic(pos, target.getBlockState(pos), saved, OreDump.lookup));
            loaded.setLevel(region.getMinecraftWorld());
            reloaded.add(loaded);
        });
        row.append(' ').append(updates(reloaded));
        Bootstrap.realStdoutPrintln(row.toString());
    }
}
