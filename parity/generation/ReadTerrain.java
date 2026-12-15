import java.nio.file.Path;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.*;
import net.minecraft.core.registries.Registries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.nbt.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.SimpleBitStorage;
import net.minecraft.world.level.*;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterList.Preset;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.chunk.storage.*;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.blending.Blender;
import net.minecraft.world.level.levelgen.densityfunction.*;

/** Recompute each cell at the Java noise and climate stages, independently
 * of the Rust palette encoding. No world or running server is required. */
public final class ReadTerrain {
    static final ChunkPos POS = new ChunkPos(-9, 7);
    static final long SEED = -123456789L;
    static void check(boolean valid, String field) {
        if (!valid) throw new AssertionError(field);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var lookup = VanillaRegistries.createWorldLookup();
        var biomes = lookup.lookupOrThrow(Registries.BIOME);
        var ids = new IdMapper<Holder<Biome>>();
        biomes.listElements().forEach(ids::add);
        var biomeCodec = PalettedContainer.codecRO(Biome.CODEC, Strategy.createForBiomes(ids),
            (Holder<Biome>)biomes.getOrThrow(Biomes.PLAINS));
        var ops = lookup.createSerializationContext(NbtOps.INSTANCE);
        var blockCodec = PalettedContainer.codecRW(BlockState.CODEC,
            Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY), Blocks.AIR.defaultBlockState(), null);
        var picker = NoiseBasedChunkGenerator.class.getDeclaredMethod("createFluidPicker", NoiseGeneratorSettings.class);
        picker.setAccessible(true);
        for (var key : List.of(NoiseGeneratorSettings.OVERWORLD, NoiseGeneratorSettings.NETHER,
                NoiseGeneratorSettings.LARGE_BIOMES, NoiseGeneratorSettings.AMPLIFIED, NoiseGeneratorSettings.END)) {
            boolean nether = key == NoiseGeneratorSettings.NETHER;
            boolean end = key == NoiseGeneratorSettings.END;
            Path dir = Path.of(args[0]).resolve(key.identifier().getPath());
            var info = new RegionStorageInfo("generation", end ? Level.END : nether ? Level.NETHER : Level.OVERWORLD, "chunk");
            CompoundTag root;
            try (var region = new RegionFile(info, dir.resolve("r.-1.0.mca"), dir, RegionFileVersion.fromId(2), false);
                 var input = region.getChunkDataInputStream(POS)) {
                root = NbtIo.read(input);
            }
            var settings = lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(key).value();
            var shape = settings.noiseSettings();
            int minY = shape.minY();
            int count = nether || end ? 16 : 24;
            check(root.getStringOr("Status", "").equals(net.minecraft.world.level.chunk.status.ChunkStatus.BIOMES.toString()), "status");
            check(root.getStringOr("rustolia:terrain", "").equals("density"), "partial terrain");
            check(root.getIntOr("xPos", 0) == -9 && root.getIntOr("zPos", 0) == 7
                && root.getIntOr("yPos", -99) * 16 == minY, "chunk coordinates");
            var random = RandomState.create(lookup.lookupOrThrow(Registries.NOISE),SEED,settings);
            BiomeSource source = end ? TheEndBiomeSource.create(biomes) : MultiNoiseBiomeSource.createFromList(
                new MultiNoiseBiomeSourceParameterList(nether ? Preset.NETHER : Preset.OVERWORLD,biomes).parameters());
            var resolver = source.createResolverForChunk(random.createClimateSampler(SamplerContext.EMPTY_UNCACHED),
                -36, minY >> 2, 28, 4, count*4, 4);
            var sections = root.getListOrEmpty("sections");
            check(sections.size() == count, "section count");
            var data = new ArrayList<PalettedContainer<BlockState>>();
            var post = new ArrayList<ListTag>();
            for (int i = 0; i < count; ++i) {
                var section = sections.getCompoundOrEmpty(i);
                check(section.getByteOr("Y",(byte)-99) == (minY >> 4) + i, "section Y");
                var cells = biomeCodec.parse(ops,section.get("biomes")).getOrThrow();
                for (int x=0; x<4; ++x) for (int y=0; y<4; ++y) for (int z=0; z<4; ++z) {
                    var expected = resolver.getNoiseBiome(-36+x, (minY>>2)+i*4+y, 28+z);
                    check(cells.get(x,y,z).unwrapKey().equals(expected.unwrapKey()), "biome section " + i);
                }
                data.add(blockCodec.parse(ops,section.get("block_states")).getOrThrow());
                post.add(new ListTag());
            }
            var heightmaps = root.getCompoundOrEmpty("Heightmaps");
            var surface = new SimpleBitStorage(9,256,heightmaps.getLongArray("WORLD_SURFACE_WG").orElseThrow());
            var floor = new SimpleBitStorage(9,256,heightmaps.getLongArray("OCEAN_FLOOR_WG").orElseThrow());
            var volume = new DensityVolume(16,shape.height(),16,-144,minY,112);
            var fluids = (Aquifer.FluidPicker)picker.invoke(null,settings);
            try (var chunk = new NoiseChunk(random,null,settings,fluids,Blender.empty(),volume);
                 var buffer = chunk.cachingSamplers().get(settings.noiseRouter().finalDensity()).sampleVolume(volume)) {
                var aquifer = chunk.aquifer();
                for (int z=0; z<16; ++z) for (int x=0; x<16; ++x) {
                    int top = 0, solid = 0;
                    for (int y = count*16-1; y>=0; --y) {
                        BlockState expected = Blocks.AIR.defaultBlockState();
                        if (y < shape.height()) {
                            float density = buffer.get(volume.indexUnchecked(x,y,z));
                            expected = aquifer.computeSubstance(x-144,minY+y,z+112,density);
                            if (expected == null) expected = settings.defaultBlock();
                            if (!expected.isAir() && top == 0) top = y+1;
                            if (!expected.isAir() && expected.getFluidState().isEmpty() && solid == 0) solid = y+1;
                            if (aquifer.shouldScheduleFluidUpdate() && !expected.getFluidState().isEmpty()) {
                                var pos = new BlockPos(x-144,minY+y,z+112);
                                post.get(y>>4).add(ShortTag.valueOf(ProtoChunk.packOffsetCoordinates(pos)));
                            }
                        }
                        if (data.get(y>>4).get(x,y&15,z) != expected)
                            throw new AssertionError(key+" at "+x+","+y+","+z+" expected "+expected);
                    }
                    check(surface.get(z*16+x)==top && floor.get(z*16+x)==solid,"column heights");
                }
            }
            check(post.equals(root.getListOrEmpty("PostProcessing")), "post processing sequence");
            Bootstrap.realStdoutPrintln("TRACE read terrain " + key.identifier());
        }
    }
}
