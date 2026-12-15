package ca.spottedleaf.moonrise.patches.starlight.light;

import ca.spottedleaf.moonrise.patches.starlight.util.SaveUtil;
import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.LinkedHashMap;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.Holder;
import net.minecraft.core.IdMapper;
import net.minecraft.core.registries.Registries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.BlockGetter;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.LevelHeightAccessor;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.biome.Biomes;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.LightChunk;
import net.minecraft.world.level.chunk.LightChunkGetter;
import net.minecraft.world.level.chunk.PalettedContainerFactory;
import net.minecraft.world.level.chunk.ProtoChunk;
import net.minecraft.world.level.chunk.Strategy;
import net.minecraft.world.level.chunk.UpgradeData;
import net.minecraft.world.level.chunk.status.ChunkStatus;

public final class LightingTrace implements LightChunkGetter {
    private final Map<ChunkPos, ProtoChunk> chunks = new LinkedHashMap<>();

    @Override
    public LightChunk getChunkForLighting(int x, int z) {
        return chunks.get(new ChunkPos(x, z));
    }

    @Override
    public BlockGetter getLevel() {
        return EmptyBlockGetter.INSTANCE;
    }

    // Mirror the cache sizes and section bounds from setWorld(Level), avoiding
    // a live Bukkit server. All propagation uses the actual Moonrise engines.
    private static void init(StarLightEngine engine, LevelHeightAccessor height) {
        engine.minSection = height.getMinSectionY();
        engine.maxSection = height.getMaxSectionY();
        engine.minLightSection = engine.minSection - 1;
        engine.maxLightSection = engine.maxSection + 1;
        int size = 25 * (height.getSectionsCount() + 4);
        engine.sectionCache = new LevelChunkSection[size];
        engine.nibbleCache = new SWMRNibbleArray[size];
        engine.notifyUpdateCache = new boolean[size];
        if (engine instanceof SkyStarLightEngine sky) {
            sky.nullPropagationCheckCache = new boolean[height.getSectionsCount() + 2];
        }
    }

    private static PalettedContainerFactory factory() {
        var lookup = VanillaRegistries.createWorldLookup();
        var plains = lookup.lookupOrThrow(Registries.BIOME).getOrThrow(Biomes.PLAINS);
        var biomes = new IdMapper<Holder<Biome>>();
        biomes.add(plains);
        return new PalettedContainerFactory(
            Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY), Blocks.AIR.defaultBlockState(), null,
            Strategy.createForBiomes(biomes), plains, null, null);
    }

    // handleEmptySectionChanges casts its getter to Level solely to obtain
    // the height. Every fixture section is populated, so prime this chunk
    // and both adjacent light-only layers directly with initNibble.
    private void light(StarLightEngine engine, ProtoChunk chunk) {
        int x = chunk.getPos().x(), z = chunk.getPos().z();
        engine.setupCaches(this, x * 16 + 7, 128, z * 16 + 7, true, true);
        try {
            engine.setChunkInCache(x, z, chunk);
            engine.setBlocksForChunkInCache(x, z, chunk.getSections());
            engine.setNibblesForChunkInCache(x, z, engine.getNibblesOnChunk(chunk));
            var empty = StarLightEngine.getEmptySectionsForChunk(chunk);
            for (boolean value : empty) if (value) throw new AssertionError("empty section in fixture");
            var map = new boolean[empty.length];
            engine.setEmptinessMapCache(x, z, map);
            engine.setEmptinessMap(chunk, map);
            for (int y = engine.maxLightSection; y >= engine.minLightSection; y--) {
                engine.initNibble(x, y, z, false, false);
            }
            engine.lightChunk(this, chunk, true);
            engine.updateVisible(this);
        } finally {
            engine.destroyCaches();
        }
    }

    private void run(DataInputStream in, DataOutputStream out, PalettedContainerFactory palettes) throws Exception {
        int bottom = in.readInt();
        int count = in.readInt();
        var height = LevelHeightAccessor.create(bottom * 16, count * 16);
        int size = in.readInt();
        for (int n = 0; n < size; n++) {
            var pos = new ChunkPos(in.readInt(), in.readInt());
            var chunk = new ProtoChunk(pos, UpgradeData.EMPTY, height, palettes, null);
            for (var section : chunk.getSections()) {
                for (int i = 0; i < 4096; i++) {
                    var state = Block.BLOCK_STATE_REGISTRY.byId(in.readInt());
                    if (!state.isAir()) {
                        section.setBlockState(i & 15, i >> 8, (i >> 4) & 15, state, false);
                    }
                }
            }
            chunks.put(pos, chunk);
        }
        var block = new BlockStarLightEngine();
        var sky = new SkyStarLightEngine();
        init(block, height);
        init(sky, height);
        for (var chunk : chunks.values()) {
            light(block, chunk);
            light(sky, chunk);
            chunk.setPersistedStatus(ChunkStatus.LIGHT);
            chunk.setLightCorrect(true);
        }
        for (var chunk : chunks.values()) {
            for (var layers : new SWMRNibbleArray[][] { block.getNibblesOnChunk(chunk), sky.getNibblesOnChunk(chunk) }) {
                for (var layer : layers) {
                    var state = layer.getSaveState();
                    if (state == null) throw new AssertionError("fixture needs populated neighbor sections");
                    out.writeInt(state.state);
                    out.write(state.data == null ? new byte[2048] : state.data);
                }
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var root = Path.of(args[0]);
        var palettes = factory();
        try (var input = new DataInputStream(new BufferedInputStream(Files.newInputStream(root.resolve("blocks"))));
             var output = new DataOutputStream(new BufferedOutputStream(Files.newOutputStream(root.resolve("light"))))) {
            output.writeInt(SaveUtil.getLightVersion());
            int scenes = input.readInt();
            for (int i = 0; i < scenes; i++) new LightingTrace().run(input, output, palettes);
        }
    }
}
