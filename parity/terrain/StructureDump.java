import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.mojang.serialization.JsonOps;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.zip.CRC32;
import java.util.zip.CheckedOutputStream;
import net.kyori.adventure.key.Key;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.core.IdMapper;
import net.minecraft.core.HolderSet;
import net.minecraft.core.registries.Registries;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent.Cause;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.util.RandomSource;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagLoader;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.LevelHeightAccessor;
import net.minecraft.world.level.ServerLevelAccessor;
import net.minecraft.world.level.WorldGenLevel;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.entity.ChestBlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.storage.SerializableChunkData;
import net.minecraft.world.level.storage.loot.LootTable;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.chunk.ChunkGeneratorStructureState;
import net.minecraft.world.level.chunk.PalettedContainerFactory;
import net.minecraft.world.level.chunk.ProtoChunk;
import net.minecraft.world.level.chunk.Strategy;
import net.minecraft.world.level.chunk.UpgradeData;
import net.minecraft.world.level.chunk.ChunkGeneratorStructureState.KeyedRandomSpreadStructurePlacement;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.densityfunction.SamplerContext;
import net.minecraft.world.level.levelgen.structure.*;
import net.minecraft.world.level.levelgen.structure.pieces.StructurePieceSerializationContext;
import net.minecraft.world.level.levelgen.structure.pieces.PiecesContainer;
import net.minecraft.world.level.levelgen.structure.structures.BuriedTreasurePieces;
import net.minecraft.world.level.levelgen.structure.structures.SwampHutPiece;
import net.minecraft.world.level.levelgen.structure.placement.*;
import org.bukkit.configuration.file.YamlConfiguration;
import org.spigotmc.SpigotConfig;
import org.spigotmc.SpigotWorldConfig;

public final class StructureDump {
    // Initialize only the real seed settings. A live server and a persisted
    // spigot.yml are unnecessary for this comparison.
    private static SpigotWorldConfig settings(boolean custom) throws Exception {
        SpigotConfig.config = new YamlConfiguration();
        var config = new SpigotWorldConfig("rustolia", Key.key("minecraft:overworld")) {
            @Override public void init() {}
        };
        var init = SpigotWorldConfig.class.getDeclaredMethod("initWorldGenSeeds");
        init.setAccessible(true);
        init.invoke(config);
        if (custom) {
            config.villageSeed = -71234;
            config.mineshaftSeed = -992;
            config.buriedTreasureSeed = 44177;
            config.strongholdSeed = -125L;
        }
        return config;
    }

    private static ResourceKey<StructureSet> key(Holder<StructureSet> set) {
        return set.value().placement() instanceof KeyedRandomSpreadStructurePlacement keyed
            ? keyed.key : set.unwrapKey().orElseThrow();
    }

    private static JsonArray biomes(HolderSet<Biome> allowed) {
        var names = new JsonArray();
        allowed.stream().map(h -> h.unwrapKey().orElseThrow().identifier().toString())
            .sorted().forEach(names::add);
        return names;
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        // World registries resolve the biome tags referenced by structures.
        var layers = RegistryLayer.createRegistryAccess();
        try (var resources = new MultiPackResourceManager(PackType.SERVER_DATA,
                List.of(ServerPacksSource.createVanillaPackSource().fullResources()))) {
            var tags = TagLoader.loadTagsForExistingRegistries(resources,
                layers.getLayer(RegistryLayer.STATIC), Cause.INITIAL);
            var lookups = TagLoader.buildUpdatedLookups(layers.getAccessForLoading(RegistryLayer.WORLD), tags);
            var world = RegistryDataLoader.load(resources, lookups, RegistryDataLoader.WORLD_REGISTRIES,
                Runnable::run, Cause.INITIAL).join();
            tags.forEach(Registry.PendingTags::apply);
            layers = layers.replaceFrom(RegistryLayer.WORLD, world);
        }
        var lookup = layers.compositeAccess();
        var ops = lookup.createSerializationContext(JsonOps.INSTANCE);
        var sets = lookup.lookupOrThrow(Registries.STRUCTURE_SET);
        var possible = lookup.lookupOrThrow(Registries.BIOME);
        var structureIndices = new IdentityHashMap<Structure,Integer>();
        var stepSizes = new int[GenerationStep.Decoration.values().length];
        for (var structure : lookup.lookupOrThrow(Registries.STRUCTURE)) {
            structureIndices.put(structure, stepSizes[structure.step().ordinal()]++);
        }
        var root = new JsonObject();
        var config = settings(false);
        root.addProperty("buried_treasure_salt", config.buriedTreasureSeed);
        for (var key : List.of(NoiseGeneratorSettings.OVERWORLD, NoiseGeneratorSettings.LARGE_BIOMES,
                NoiseGeneratorSettings.AMPLIFIED, NoiseGeneratorSettings.NETHER, NoiseGeneratorSettings.END)) {
            var preset = key == NoiseGeneratorSettings.NETHER ? MultiNoiseBiomeSourceParameterList.Preset.NETHER
                : MultiNoiseBiomeSourceParameterList.Preset.OVERWORLD;
            BiomeSource source = key == NoiseGeneratorSettings.END ? TheEndBiomeSource.create(possible)
                : MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(preset, possible).parameters());
            var settings = lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(key);
            var generator = new NoiseBasedChunkGenerator(source, settings);
            var random = RandomState.create(lookup.lookupOrThrow(Registries.NOISE), 0L, settings.value());
            var normal = generator.createState(sets, random, 0L, config);
            var dimension = new JsonObject();
            var rows = new JsonArray();
            for (var holder : normal.possibleStructureSets()) {
                var set = holder.value();
                var id = key(holder);
                var row = StructureSet.DIRECT_CODEC.encodeStart(ops, set).getOrThrow().getAsJsonObject();
                row.addProperty("name", id.identifier().toString());
                var original = sets.getOrThrow(id).value().placement();
                if (original instanceof RandomSpreadStructurePlacement spread) row.addProperty("original_salt", spread.salt);
                if (original instanceof ConcentricRingsStructurePlacement rings) row.add("preferred", biomes(rings.preferredBiomes()));
                for (int i = 0; i < set.structures().size(); i++) {
                    var entry = set.structures().get(i);
                    var fields = row.getAsJsonArray("structures").get(i).getAsJsonObject();
                    fields.add("biomes", biomes(entry.structure().value().biomes()));
                    fields.addProperty("step", entry.structure().value().step().ordinal());
                    fields.addProperty("index", structureIndices.get(entry.structure().value()));
                }
                rows.add(row);
            }
            dimension.add("sets", rows);
            dimension.add("spawn", SpawnTargetPoint.CODEC.listOf().encodeStart(ops, settings.value().spawnTarget()).getOrThrow());
            String name = key.identifier().toString();
            root.add(name, dimension);
            if (args.length > 1) {
                long[] seeds = key == NoiseGeneratorSettings.OVERWORLD
                    ? new long[]{0L, -123456789L, Long.MAX_VALUE}
                    : new long[]{Long.MIN_VALUE};
                for (long seed : seeds) {
                    boolean custom = seed == -123456789L;
                    var state = RandomState.create(lookup.lookupOrThrow(Registries.NOISE), seed, settings.value());
                    var structureState = generator.createState(sets, state, seed, custom ? settings(true) : config);
                    var targets = settings.value().spawnTarget();
                    var spawn = targets.isEmpty() ? BlockPos.ZERO : NoiseSpawnFinder.findSpawnPosition(targets,
                        state.samplersWithContext(SamplerContext.builder().enableCaches().build()));
                    trace(name, seed, custom, structureState, spawn);
                    if (key == NoiseGeneratorSettings.OVERWORLD) {
                        treasure(lookup, generator, source, state, structureState, seed, structureIndices);
                        huts(lookup, generator, source, state, structureState, seed);
                    }
                }
            }
        }
        Path target = Path.of(args[0]);
        Files.createDirectories(target.getParent());
        Path temp = Files.createTempFile(target.getParent(), "structures-", ".tmp");
        try {
            var checksum = new CRC32();
            try (var out = new DataOutputStream(new CheckedOutputStream(new BufferedOutputStream(
                    Files.newOutputStream(temp)), checksum))) {
                out.writeBytes("RSTR");
                out.writeInt(2);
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
    }

    private static void trace(String name, long seed, boolean custom, ChunkGeneratorStructureState state, BlockPos spawn) {
        ChunkPos origin = state.getDimensionOrigin();
        Bootstrap.realStdoutPrintln("PLAN " + name + " " + seed + " " + custom + " " + spawn.getX() + " " +
            spawn.getZ() + " " + origin.x() + " " + origin.z());
        for (var holder : state.possibleStructureSets()) {
            var placement = holder.value().placement();
            var id = key(holder);
            String key = id.identifier().toString();
            if (holder.value().structures().size() > 1) {
                // Replay ChunkGenerator's retry loop with every generation
                // attempt rejected, so the entire weighted order is visible.
                for (var chunk : List.of(new ChunkPos(-37, 29), new ChunkPos(0, 0),
                        new ChunkPos(1874995, -1874995))) {
                    var options = new ArrayList<>(holder.value().structures());
                    var random = new WorldgenRandom(new LegacyRandomSource(0L));
                    random.setLargeFeatureSeed(seed, chunk.x(), chunk.z());
                    var order = new StringJoiner(" ");
                    int total = options.stream().mapToInt(StructureSet.StructureSelectionEntry::weight).sum();
                    while (!options.isEmpty()) {
                        int choice = random.nextInt(total);
                        int index = 0;
                        while ((choice -= options.get(index).weight()) >= 0) index++;
                        var option = options.remove(index);
                        order.add(option.structure().unwrapKey().orElseThrow().identifier().toString());
                        total -= option.weight();
                    }
                    Bootstrap.realStdoutPrintln("ORDER " + key + " " + chunk.x() + " " + chunk.z() + " " + order);
                }
            }
            if (placement instanceof ConcentricRingsStructurePlacement rings) {
                if (seed != 0L && !custom) continue;
                for (var pos : Objects.requireNonNull(state.getRingPositionsFor(rings))) {
                    Bootstrap.realStdoutPrintln("RING " + key + " " + pos.x() + " " + pos.z());
                }
                continue;
            }
            if (placement instanceof RandomSpreadStructurePlacement spread) {
                int hits = 0;
                var crc = new CRC32();
                for (int i = 0; i < 2048; i++) {
                    int x = Math.floorMod(i*3721 - 900151, 3750001) - 1875000;
                    int z = Math.floorMod(i*6571 + 122111, 3750001) - 1875000;
                    var pos = spread.getPotentialStructureChunk(seed, x, z);
                    boolean accepted = placement.isStructureChunk(state, pos.x(), pos.z(), id);
                    if (accepted) hits++;
                    var locate = placement.getLocatePos(pos);
                    for (int n : new int[]{pos.x(),pos.z(),locate.getX(),locate.getY(),locate.getZ(),accepted?1:0}) {
                        for (int shift=0;shift<32;shift+=8) crc.update(n >>> shift);
                    }
                }
                Bootstrap.realStdoutPrintln("GRID " + key + " " + hits + " " + crc.getValue());
            } else {
                Bootstrap.realStdoutPrintln("ORIGIN " + key + " " + placement.isStructureChunk(state,origin.x(),origin.z(),id)
                    + " " + placement.isStructureChunk(state,origin.x()+1,origin.z(),id));
            }
        }
    }
    private static String nbt(CompoundTag tag) throws IOException {
        var bytes = new ByteArrayOutputStream();
        NbtIo.writeAnyTag(tag, new DataOutputStream(bytes));
        return HexFormat.of().formatHex(bytes.toByteArray());
    }

    // CraftChest needs a running Bukkit server. Replace only that adapter,
    // retaining Java reorientation, loot seed draw and real chest serialization.
    private static final class Treasure extends BuriedTreasurePieces.BuriedTreasurePiece {
        private ChestBlockEntity chest;
        Treasure(CompoundTag tag) {
            super(tag);
        }

        @Override
        protected boolean createChest(ServerLevelAccessor level, BoundingBox box, RandomSource random,
                BlockPos pos, ResourceKey<LootTable> loot, BlockState state) {
            if (!box.isInside(pos) || level.getBlockState(pos).is(Blocks.CHEST)) return false;
            if (state == null) state = StructurePiece.reorient(level, pos, Blocks.CHEST.defaultBlockState());
            level.setBlock(pos, state, Block.UPDATE_CLIENTS);
            chest = new ChestBlockEntity(pos.immutable(), state);
            chest.setLootTable(loot, random.nextLong());
            return true;
        }
    }

    private static void treasure(RegistryAccess registry, NoiseBasedChunkGenerator generator,
            BiomeSource source, RandomState state, ChunkGeneratorStructureState structures, long seed,
            Map<Structure,Integer> indices) throws Exception {
        var holder = registry.lookupOrThrow(Registries.STRUCTURE).getOrThrow(BuiltinStructures.BURIED_TREASURE);
        var structure = holder.value();
        var placement = structures.possibleStructureSets().stream()
            .filter(h -> key(h) == BuiltinStructureSets.BURIED_TREASURES).findFirst().orElseThrow().value().placement();
        var heights = LevelHeightAccessor.create(-64, 384);
        var context = new StructurePieceSerializationContext(null, registry, null);
        var sampler = state.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
        // Include both accepted and rejected coastal candidates.
        int[] coords = seed == 0L ? new int[]{-108,-60,-105,-60,46,-57,35,-49}
            : seed < 0 ? new int[]{-34,-68,-44,-24,-33,30,-36,32}
            : new int[]{30,-128,107,-96,-17,-70,43,-66};
        var positions = new ArrayList<ChunkPos>();
        for (int i=0;i<coords.length;i+=2) positions.add(new ChunkPos(coords[i], coords[i+1]));
        for (int x=-400;positions.size()<10 && x<4000;x++) {
            if (placement.isStructureChunk(structures, x, 18, BuiltinStructureSets.BURIED_TREASURES))
                positions.add(new ChunkPos(x,18));
        }
        for (var chunk : positions) {
            if (!placement.isStructureChunk(structures, chunk.x(), chunk.z(), BuiltinStructureSets.BURIED_TREASURES))
                throw new AssertionError("expected candidate " + chunk);
            var start = structure.generate(holder, Level.OVERWORLD, registry, generator, source, sampler,
                state, null, seed, chunk, 0, heights, structure.biomes()::contains);
            Bootstrap.realStdoutPrintln("START " + chunk.x() + " " + chunk.z() + " "
                + (start.isValid() ? nbt(start.createTag(context, chunk)) : "-"));
            if (!start.isValid()) continue;
            for (int variant=0;variant<6;variant++) {
                var piece = new Treasure(start.getPieces().getFirst().createTag(context));
                var level = new Shore(chunk, variant);
                var random = new WorldgenRandom(new XoroshiroRandomSource(0L));
                long decoration = random.setDecorationSeed(seed, chunk.getMinBlockX(), chunk.getMinBlockZ());
                random.setFeatureSeed(decoration, indices.get(structure), structure.step().ordinal());
                var box = new BoundingBox(chunk.getMinBlockX(),-63,chunk.getMinBlockZ(),
                    chunk.getMaxBlockX(),319,chunk.getMaxBlockZ());
                piece.postProcess(level.access(),null,generator,random,box,chunk,BlockPos.ZERO);
                var done = new StructureStart(structure, chunk, 0, new PiecesContainer(List.of(piece)));
                var pack = SerializableChunkData.class.getDeclaredMethod("packStructureData",
                    StructurePieceSerializationContext.class, ChunkPos.class, Map.class, Map.class);
                pack.setAccessible(true);
                var packed = (CompoundTag)pack.invoke(null,context,chunk,Map.of(structure,done),
                    Map.of(structure,it.unimi.dsi.fastutil.longs.LongSets.singleton(chunk.pack())));
                Bootstrap.realStdoutPrintln("PIECE " + variant + " " + level.checksum() + " "
                    + nbt(packed) + " " + (piece.chest == null ? "-" : nbt(piece.chest.saveWithFullMetadata(registry))));
            }
        }
    }

    // A controlled 3x3 column patch. The Java piece reads the same state
    // and height values as the matching Rust fixture.
    private static final class Shore {
        final BlockState[] states = new BlockState[9*384];
        final int x,z;
        Shore(ChunkPos chunk,int variant) {
            x = chunk.getBlockX(9);
            z = chunk.getBlockZ(9);
            Arrays.fill(states, Blocks.AIR.defaultBlockState());
            var bases = new Block[]{Blocks.STONE,Blocks.SANDSTONE,Blocks.GRANITE,Blocks.DIORITE,Blocks.ANDESITE,Blocks.GRAVEL};
            var covers = new Block[]{Blocks.SAND,Blocks.WATER,Blocks.LAVA,Blocks.GRAVEL,Blocks.AIR,Blocks.SAND};
            set(new BlockPos(x,54,z),bases[variant].defaultBlockState());
            set(new BlockPos(x,55,z),covers[variant].defaultBlockState());
            if (variant == 0 || variant == 5) set(new BlockPos(x,58,z),Blocks.DIRT.defaultBlockState());
            if (variant == 2 || variant == 3) set(new BlockPos(x,55,z-1),Blocks.GLASS.defaultBlockState());
            if (variant == 3) set(new BlockPos(x,55,z+1),Blocks.GLASS.defaultBlockState());
            if (variant == 4) set(new BlockPos(x+1,54,z),Blocks.DIRT.defaultBlockState());
        }
        int index(BlockPos p) {
            return (p.getX()-x+1+3*(p.getZ()-z+1))*384 + p.getY()+64;
        }
        BlockState get(BlockPos p) {
            return states[index(p)];
        }
        boolean set(BlockPos p,BlockState state) {
            states[index(p)]=state;
            return true;
        }
        long checksum() {
            var crc = new CRC32();
            for (BlockState state : states) {
                int id = Block.getId(state);
                for (int shift=0;shift<32;shift+=8) crc.update(id >>> shift);
            }
            return crc.getValue();
        }
        WorldGenLevel access() {
            return (WorldGenLevel)java.lang.reflect.Proxy.newProxyInstance(WorldGenLevel.class.getClassLoader(),
                new Class<?>[]{WorldGenLevel.class}, (proxy, method, args) -> switch(method.getName()) {
                    case "getMinY" -> -64;
                    case "getBlockState" -> get((BlockPos)args[0]);
                    case "setBlockAndUpdate", "setBlock" -> set((BlockPos)args[0],(BlockState)args[1]);
                    case "getHeight" -> {
                        var type = (Heightmap.Types)args[0];
                        int y=319;
                        while (y>=-64 && !type.isOpaque().test(get(new BlockPos(x,y,z)))) y--;
                        yield y+1;
                    }
                    default -> throw new AssertionError(method.getName());
                });
        }
    }

    // Exercise all four placement orientations. Pre-mark the two entity
    // requests in the reloaded piece to avoid constructing a live ServerLevel.
    private static void huts(RegistryAccess registry, NoiseBasedChunkGenerator generator,
            BiomeSource source, RandomState state, ChunkGeneratorStructureState structures,
            long seed) throws Exception {
        var holder = registry.lookupOrThrow(Registries.STRUCTURE).getOrThrow(BuiltinStructures.SWAMP_HUT);
        var structure = holder.value();
        var placement = structures.possibleStructureSets().stream()
            .filter(h -> key(h) == BuiltinStructureSets.SWAMP_HUTS).findFirst().orElseThrow().value().placement();
        var heights = LevelHeightAccessor.create(-64, 384);
        var context = new StructurePieceSerializationContext(null, registry, null);
        var sampler = state.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
        var biomes = registry.lookupOrThrow(Registries.BIOME);
        var ids = new IdMapper<Holder<Biome>>();
        biomes.listElements().forEach(ids::add);
        var palettes = new PalettedContainerFactory(Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY),
            Blocks.AIR.defaultBlockState(), null, Strategy.createForBiomes(ids),
            biomes.getOrThrow(Biomes.PLAINS), null, null);
        int[] coords = seed == 0L ? new int[]{-3981,-4058,2752,-4048,2147,-4018,-251,-3979}
            : seed < 0 ? new int[]{2858,-4076,3156,-4079,2849,-4044,2891,-4048}
            : new int[]{577,-3989,1576,-3979,578,-3963,-149,-3924};
        for (int i=0;i<coords.length;i+=2) {
            var chunk = new ChunkPos(coords[i], coords[i+1]);
            if (!placement.isStructureChunk(structures, chunk.x(), chunk.z(), BuiltinStructureSets.SWAMP_HUTS))
                throw new AssertionError("expected hut candidate " + chunk);
            var start = structure.generate(holder, Level.OVERWORLD, registry, generator, source, sampler,
                state, null, seed, chunk, 0, heights, structure.biomes()::contains);
            if (!start.isValid()) throw new AssertionError("expected hut " + chunk);
            Bootstrap.realStdoutPrintln("HUT " + chunk.x() + " " + chunk.z() + " "
                + nbt(start.createTag(context, chunk)));
            var tag = start.getPieces().getFirst().createTag(context);
            tag.putBoolean("Cat",true);
            tag.putBoolean("Witch",true);
            for (int variant=0;variant<3;variant++) {
                var piece = new SwampHutPiece(tag) {
                    BlockPos spawn() { return getWorldPos(2,2,5); }
                };
                var patch = new Marsh(chunk, heights, palettes, variant);
                var box = new BoundingBox(chunk.getMinBlockX(),-63,chunk.getMinBlockZ(),
                    chunk.getMaxBlockX(),319,chunk.getMaxBlockZ());
                piece.postProcess(patch.access(),null,generator,new LegacyRandomSource(0),box,chunk,BlockPos.ZERO);
                var done = new StructureStart(structure, chunk, 0, new PiecesContainer(List.of(piece)));
                var spawn = piece.spawn();
                var posts = new StringJoiner(" ");
                for (var p : patch.posts) posts.add(Long.toString(p.asLong()));
                Bootstrap.realStdoutPrintln("HOUSE " + variant + " " + patch.checksum() + " "
                    + nbt(done.createTag(context, chunk)) + " " + spawn.getX() + " "
                    + spawn.getY() + " " + spawn.getZ() + " " + posts);
            }
        }
    }

    private static final class Marsh {
        final BlockState[] states = new BlockState[16*16*384];
        final List<BlockPos> posts = new ArrayList<>();
        final ProtoChunk chunk;
        Marsh(ChunkPos source, LevelHeightAccessor heights, PalettedContainerFactory palettes, int variant) {
            chunk = new ProtoChunk(source, UpgradeData.EMPTY, heights, palettes, null) {
                @Override public void markPosForPostProcessing(BlockPos pos) {
                    posts.add(pos.immutable());
                    super.markPosForPostProcessing(pos);
                }
            };
            Arrays.fill(states,Blocks.AIR.defaultBlockState());
            for (int z=0;z<16;z++) for (int x=0;x<16;x++) {
                int base = switch(variant) {
                    case 0 -> 52+(x+z)%4;
                    case 1 -> 57+(x+z*3)%10;
                    default -> 316;
                };
                set(new BlockPos(x,base,z),Blocks.DIRT.defaultBlockState());
                if (variant == 0) {
                    for (int y=base+1;y<=62;y++) set(new BlockPos(x,y,z),Blocks.WATER.defaultBlockState());
                    set(new BlockPos(x,base+1,z),Blocks.SEAGRASS.defaultBlockState());
                }
                if (variant == 1) {
                    set(new BlockPos(x,base+1,z),Blocks.GLOW_LICHEN.defaultBlockState());
                    set(new BlockPos(x,80,z),Blocks.OAK_LEAVES.defaultBlockState());
                }
            }
        }
        int index(BlockPos p) {
            return ((p.getX()&15)+16*(p.getZ()&15))*384+p.getY()+64;
        }
        BlockState get(BlockPos p) {
            return states[index(p)];
        }
        boolean set(BlockPos p,BlockState state) {
            states[index(p)] = state;
            return true;
        }
        long checksum() {
            var crc = new CRC32();
            for (BlockState state : states) {
                int id = Block.getId(state);
                for (int shift=0;shift<32;shift+=8) crc.update(id >>> shift);
            }
            return crc.getValue();
        }
        WorldGenLevel access() {
            return (WorldGenLevel)java.lang.reflect.Proxy.newProxyInstance(WorldGenLevel.class.getClassLoader(),
                new Class<?>[]{WorldGenLevel.class}, (proxy, method, args) -> switch(method.getName()) {
                    case "getMinY" -> -64;
                    case "getBlockState" -> get((BlockPos)args[0]);
                    case "getFluidState" -> get((BlockPos)args[0]).getFluidState();
                    case "setBlock" -> set((BlockPos)args[0],(BlockState)args[1]);
                    case "getChunk" -> chunk;
                    case "getHeightmapPos" -> {
                        var type = (Heightmap.Types)args[0];
                        var p = (BlockPos)args[1];
                        int y=319;
                        while(y>=-64 && !type.isOpaque().test(get(p.atY(y)))) y--;
                        yield p.atY(y+1);
                    }
                    default -> throw new AssertionError(method.getName());
                });
        }
    }
}
