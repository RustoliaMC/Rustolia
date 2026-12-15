import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.mojang.serialization.JsonOps;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent.Cause;
import java.io.*;
import java.lang.reflect.Proxy;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.zip.CRC32;
import java.util.zip.CheckedOutputStream;
import net.minecraft.SharedConstants;
import net.minecraft.core.*;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.resources.Identifier;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.world.level.block.Rotation;
import net.minecraft.world.level.levelgen.structure.templatesystem.StructureTemplate;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.BlockTags;
import net.minecraft.tags.TagLoader;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.LevelHeightAccessor;
import net.minecraft.world.level.WorldGenLevel;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.feature.AbstractOreFeature;
import net.minecraft.world.level.levelgen.feature.Feature;
import net.minecraft.world.level.levelgen.feature.DiskFeature;
import net.minecraft.world.level.levelgen.feature.SpringFeature;
import net.minecraft.world.level.levelgen.feature.SimpleBlockFeature;
import net.minecraft.world.level.levelgen.feature.RandomSelectorFeature;
import net.minecraft.world.level.levelgen.feature.SimpleRandomSelectorFeature;
import net.minecraft.world.level.levelgen.feature.RandomBooleanSelectorFeature;
import net.minecraft.world.level.levelgen.feature.WeightedRandomSelectorFeature;
import net.minecraft.world.level.block.entity.BeehiveBlockEntity;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.entity.ChestBlockEntity;
import net.minecraft.world.level.block.entity.SpawnerBlockEntity;
import net.minecraft.world.level.block.entity.PotentSulfurBlockEntity;
import net.minecraft.world.level.levelgen.feature.MonsterRoomFeature;
import net.minecraft.world.level.levelgen.feature.stateproviders.BlockStateProvider;
import net.minecraft.world.level.material.Fluid;
import net.minecraft.world.level.levelgen.placement.FeaturePlacer;
import net.minecraft.world.level.levelgen.placement.PlacedFeature;

public final class OreDump {
    private static boolean common, vegetation, woodlands, frost, caverns, aquatic, stalks, netherPatches, netherFeatures, endFeatures, monsterRooms;
    private static final Set<String> END_FEATURES = Set.of("minecraft:end_platform", "minecraft:end_spike",
        "minecraft:end_gateway_return", "minecraft:end_island_decorated", "minecraft:chorus_plant");
    static java.util.function.Function<NoiseBasedChunkGenerator,net.minecraft.server.level.ServerLevel> levelFactory;
    private static final Set<String> NETHER_FEATURES = Set.of(
        "minecraft:delta", "minecraft:small_basalt_columns", "minecraft:large_basalt_columns", "minecraft:basalt_pillar",
        "minecraft:warped_fungi", "minecraft:crimson_fungi", "minecraft:twisting_vines", "minecraft:weeping_vines");
    private static final Set<String> NETHER_PATCHES = Set.of(
        "minecraft:basalt_blobs", "minecraft:blackstone_blobs", "minecraft:glowstone", "minecraft:glowstone_extra",
        "minecraft:patch_fire", "minecraft:patch_soul_fire", "minecraft:patch_crimson_roots",
        "minecraft:brown_mushroom_nether", "minecraft:red_mushroom_nether", "minecraft:nether_sprouts",
        "minecraft:warped_forest_vegetation", "minecraft:crimson_forest_vegetation");
    private static final Set<String> STALKS = Set.of("minecraft:bamboo_light","minecraft:bamboo",
        "minecraft:patch_cactus_desert","minecraft:patch_cactus_decorated","minecraft:patch_sugar_cane_swamp",
        "minecraft:patch_sugar_cane_desert","minecraft:patch_sugar_cane_badlands","minecraft:patch_sugar_cane");
    private static final Set<String> AQUATIC = Set.of(
        "minecraft:seagrass_warm", "minecraft:seagrass_normal", "minecraft:seagrass_cold",
        "minecraft:seagrass_river", "minecraft:seagrass_swamp", "minecraft:seagrass_deep_warm",
        "minecraft:seagrass_deep", "minecraft:seagrass_deep_cold", "minecraft:sea_pickle",
        "minecraft:kelp_warm", "minecraft:kelp_cold", "minecraft:warm_ocean_vegetation");
    private static final Set<String> CAVERNS = Set.of(
        "minecraft:lake_lava_underground", "minecraft:lake_lava_surface", "minecraft:amethyst_geode");
    private static final Set<String> FROST = Set.of(
        "minecraft:freeze_top_layer", "minecraft:ice_spike", "minecraft:iceberg_packed",
        "minecraft:iceberg_blue", "minecraft:blue_ice");
    private static final Set<String> WOODLANDS = Set.of(
        "minecraft:trees_water", "minecraft:trees_plains", "minecraft:trees_birch",
        "minecraft:birch_tall", "minecraft:trees_birch_and_oak_leaf_litter", "minecraft:trees_badlands",
        "minecraft:trees_flower_forest", "minecraft:trees_meadow", "minecraft:trees_taiga",
        "minecraft:trees_grove", "minecraft:trees_windswept_forest", "minecraft:trees_windswept_hills",
        "minecraft:trees_snowy");
    private static final Set<String> BIOME_VEGETATION = Set.of(
        "minecraft:trees_cherry", "minecraft:trees_savanna", "minecraft:trees_windswept_savanna",
        "minecraft:trees_sparse_jungle", "minecraft:trees_jungle", "minecraft:bamboo_vegetation",
        "minecraft:dark_forest_vegetation", "minecraft:mushroom_island_vegetation",
        "minecraft:trees_dappled_forest",
        "minecraft:pale_garden_vegetation", "minecraft:pale_moss_patch",
        "minecraft:trees_mangrove", "minecraft:vines",
        "minecraft:underwater_magma", "minecraft:glow_lichen",
        "minecraft:pointed_dripstone", "minecraft:dripstone_cluster", "minecraft:large_dripstone",
        "minecraft:sulfur_spike", "minecraft:sulfur_spike_cluster",
        "minecraft:forest_rock", "minecraft:desert_well", "minecraft:fossil_upper", "minecraft:fossil_lower",
        "minecraft:rooted_sulfur_spring", "minecraft:sulfur_pool",
        "minecraft:rooted_azalea_tree", "minecraft:classic_vines_cave_feature", "minecraft:spore_blossom", "minecraft:cave_vines",
        "minecraft:lush_caves_vegetation", "minecraft:lush_caves_ceiling_vegetation", "minecraft:lush_caves_clay",
        "minecraft:forest_flowers", "minecraft:flower_forest_flowers",
        "minecraft:pale_garden_flowers", "minecraft:flower_pale_garden",
        "minecraft:trees_old_growth_pine_taiga", "minecraft:trees_old_growth_spruce_taiga");
    static HolderLookup.Provider lookup;
    static boolean included(PlacedFeature placed, int step) {
        var feature = placed.feature().value();
        if (monsterRooms && (feature instanceof MonsterRoomFeature || BIOME_VEGETATION.contains(names.get(placed)))) return true;
        if (endFeatures && END_FEATURES.contains(names.get(placed))) return true;
        if (netherFeatures && NETHER_FEATURES.contains(names.get(placed))) return true;
        if (netherPatches && NETHER_PATCHES.contains(names.get(placed))) return true;
        if (stalks && STALKS.contains(names.get(placed))) return true;
        if (aquatic && AQUATIC.contains(names.get(placed))) return true;
        if (caverns && CAVERNS.contains(names.get(placed))) return true;
        if (frost && FROST.contains(names.get(placed))) return true;
        if (woodlands && WOODLANDS.contains(names.get(placed))) return true;
        if (vegetation && "minecraft:trees_swamp".equals(names.get(placed))) return true;
        if (vegetation && step == 9 && feature instanceof SimpleBlockFeature block && !block.scheduleTick()
                && !names.get(placed).equals("minecraft:sea_pickle")
                && placed.placement().stream().anyMatch(m -> m instanceof net.minecraft.world.level.levelgen.placement.HeightmapPlacement)) {
            return true;
        }
        return feature instanceof AbstractOreFeature
            || common && (feature instanceof SpringFeature || feature instanceof DiskFeature);
    }

    @SuppressWarnings("deprecation")
    private static JsonArray solidStates() {
        // The grass disk provider queries the deprecated isSolid property.
        var solid = new JsonArray();
        for (var state : Block.BLOCK_STATE_REGISTRY) if (state.isSolid()) solid.add(Block.getId(state));
        return solid;
    }
    static PalettedContainerFactory palettes;
    private static final Map<PlacedFeature, String> names = new IdentityHashMap<>();

    private static JsonObject featureTemplates(MultiPackResourceManager resources) throws IOException {
        var result = new JsonObject();
        var counts = Map.of("small", 4, "medium", 3, "large", 2, "extra_large", 1);
        var keys = new ArrayList<>(List.of("desert_well/well", "desert_well/suspicious_sand"));
        for (String shape : List.of("spine", "skull")) {
            for (int index = 1; index <= 4; index++) {
                String key = "fossil/" + shape + "_" + index;
                keys.add(key);
                keys.add(key + "_coal");
            }
        }
        for (String group : List.of("small", "medium", "large", "extra_large")) {
            for (int index = 1; index <= counts.get(group); index++) {
                keys.add("spring/sulfur_spring_" + group + "_" + index);
            }
        }
        for (String key : keys) {
            var resource = Identifier.withDefaultNamespace("structure/" + key + ".nbt");
            var template = new StructureTemplate();
            try (var input = resources.open(resource)) {
                template.load(lookup.lookupOrThrow(Registries.BLOCK),
                    NbtIo.readCompressed(input, NbtAccounter.unlimitedHeap()));
            }
            var size = template.getSize();
            if (template.palettes.size() != 1 || !template.entityInfoList.isEmpty()
                    || size.getX() > 33 || size.getZ() > 33 || size.getY() > 512) {
                throw new IOException("Unsupported feature template " + key);
            }
            var data = new JsonObject();
            data.addProperty("width", size.getX());
            data.addProperty("height", size.getY());
            data.addProperty("depth", size.getZ());
            var palette = new LinkedHashMap<BlockState,Integer>();
            var cells = new JsonArray();
            var entities = new JsonObject();
            for (var block : template.palettes.getFirst().blocks()) {
                var pos = block.pos();
                if (block.nbt() != null) {
                    var entity = BlockEntity.loadStatic(pos, block.state(), block.nbt(), lookup);
                    if (entity == null) throw new IOException("Invalid template entity in " + key);
                    entities.addProperty(Integer.toString(cells.size()), entityNbt(entity));
                }
                int id = palette.computeIfAbsent(block.state(), unused -> palette.size());
                if (id >= 1024) throw new IOException("Oversize palette in " + key);
                cells.add(pos.getY() << 22 | pos.getZ() << 16 | pos.getX() << 10 | id);
            }
            var states = new JsonArray();
            for (var state : palette.keySet()) {
                for (var rotation : Rotation.values()) states.add(Block.getId(state.rotate(rotation)));
            }
            data.add("states", states);
            data.add("entities", entities);
            data.add("cells", cells);
            result.add("minecraft:" + key, data);
        }
        return result;
    }

    public static void main(String[] args) throws IOException {
        monsterRooms = Arrays.asList(args).contains("monster_rooms");
        endFeatures = monsterRooms || Arrays.asList(args).contains("end_features");
        netherFeatures = endFeatures || Arrays.asList(args).contains("nether_features");
        netherPatches = netherFeatures || Arrays.asList(args).contains("nether_patches");
        stalks = netherPatches || Arrays.asList(args).contains("stalks");
        aquatic = stalks || Arrays.asList(args).contains("aquatic");
        caverns = aquatic || Arrays.asList(args).contains("caverns");
        frost = caverns || Arrays.asList(args).contains("frost");
        woodlands = frost || Arrays.asList(args).contains("woodlands");
        vegetation = woodlands || Arrays.asList(args).contains("vegetation");
        common = vegetation || Arrays.asList(args).contains("common");
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var root = new JsonObject();
        try (var resources = new MultiPackResourceManager(PackType.SERVER_DATA,
                List.of(ServerPacksSource.createVanillaPackSource().fullResources()))) {
            var layers = RegistryLayer.createRegistryAccess();
            var tags = TagLoader.loadTagsForExistingRegistries(resources,
                layers.getLayer(RegistryLayer.STATIC), Cause.INITIAL);
            if (aquatic) {
                // Coral providers dereference live block tags. The data-generation
                // registries expose unbound tags while constructing features.
                var lookups = TagLoader.buildUpdatedLookups(layers.getAccessForLoading(RegistryLayer.WORLD),tags);
                var world = RegistryDataLoader.load(resources,lookups,RegistryDataLoader.WORLD_REGISTRIES,
                    Runnable::run,Cause.INITIAL).join();
                lookup = layers.replaceFrom(RegistryLayer.WORLD,world).compositeAccess();
            }
            tags.forEach(Registry.PendingTags::apply);
            if (monsterRooms) {
                root.add("feature_templates", featureTemplates(resources));
                root.addProperty("potent_sulfur", entityNbt(new PotentSulfurBlockEntity(
                    BlockPos.ZERO, Blocks.POTENT_SULFUR.defaultBlockState())));
            }
        }
        if (!aquatic) lookup = VanillaRegistries.createWorldLookup();
        lookup.lookupOrThrow(Registries.PLACED_FEATURE).listElements()
            .forEach(f -> names.put(f.value(), f.key().identifier().toString()));
        var tags = new JsonObject();
        for (var tag : List.of(BlockTags.BASE_STONE_NETHER, BlockTags.BASE_STONE_OVERWORLD,
                BlockTags.HEIGHT_SPECIFIC_ORE_REPLACEABLES, BlockTags.STONE_ORE_REPLACEABLES,
                BlockTags.DEEPSLATE_ORE_REPLACEABLES)) {
            var blocks = new JsonArray();
            BuiltInRegistries.BLOCK.getOrThrow(tag).stream()
                .forEach(b -> blocks.add(b.unwrapKey().orElseThrow().identifier().toString()));
            tags.add(tag.location().toString(), blocks);
        }
        if (vegetation) {
            for (var tag : List.of(BlockTags.SUPPORTS_VEGETATION, BlockTags.SUPPORTS_DRY_VEGETATION,
                    BlockTags.FOREST_ROCK_CAN_PLACE_ON,
                    BlockTags.OVERRIDES_MUSHROOM_LIGHT_REQUIREMENT, BlockTags.SUPPORTS_LILY_PAD,
                    BlockTags.AIR, BlockTags.REPLACEABLE_BY_TREES, BlockTags.CANNOT_REPLACE_BELOW_TREE_TRUNK,
                    BlockTags.LOGS, BlockTags.LEAVES, BlockTags.PREVENTS_NEARBY_LEAF_DECAY)) {
                var blocks = new JsonArray();
                BuiltInRegistries.BLOCK.getOrThrow(tag).stream()
                    .forEach(b -> blocks.add(b.unwrapKey().orElseThrow().identifier().toString()));
                tags.add(tag.location().toString(), blocks);
            }
            var providers = new JsonObject();
            var ops = lookup.createSerializationContext(JsonOps.INSTANCE);
            for (var ref : lookup.lookupOrThrow(Registries.BLOCK_STATE_PROVIDER).listElements().toList()) {
                String key = ref.key().identifier().toString();
                if (key.startsWith("minecraft:flower_") || key.equals("minecraft:soil_beneath_tree")) {
                    providers.add(key, BlockStateProvider.DIRECT_CODEC.encodeStart(ops, ref.value()).getOrThrow());
                }
            }
            root.add("providers", providers);
        }
        if (frost) {
            for (var tag : List.of(BlockTags.ICE_SPIKE_REPLACEABLE, BlockTags.CANNOT_SUPPORT_SNOW_LAYER,
                    BlockTags.SUPPORT_OVERRIDE_SNOW_LAYER)) {
                var blocks = new JsonArray();
                BuiltInRegistries.BLOCK.getOrThrow(tag).stream()
                    .forEach(b -> blocks.add(b.unwrapKey().orElseThrow().identifier().toString()));
                tags.add(tag.location().toString(), blocks);
            }
            var weather = new JsonObject();
            for (var ref : lookup.lookupOrThrow(Registries.BIOME).listElements().toList()) {
                var climate = ref.value().climateSettings;
                var entry = new JsonObject();
                entry.addProperty("temperature", climate.temperature());
                entry.addProperty("modifier", climate.temperatureModifier().getSerializedName());
                entry.addProperty("precipitation", climate.hasPrecipitation());
                weather.add(ref.key().identifier().toString(), entry);
            }
            root.add("temperatures", weather);
        }
        if (caverns) {
            for (var tag : List.of(BlockTags.FEATURES_CANNOT_REPLACE, BlockTags.GEODE_INVALID_BLOCKS,
                    BlockTags.LAVA_POOL_STONE_CANNOT_REPLACE)) {
                var blocks = new JsonArray();
                BuiltInRegistries.BLOCK.getOrThrow(tag).stream()
                    .forEach(b -> blocks.add(b.unwrapKey().orElseThrow().identifier().toString()));
                tags.add(tag.location().toString(), blocks);
            }
        }
        if (aquatic) {
            for (var tag : List.of(BlockTags.CANNOT_SUPPORT_SEAGRASS, BlockTags.CANNOT_SUPPORT_KELP,
                    BlockTags.CORALS, BlockTags.WALL_CORALS)) {
                var blocks = new JsonArray();
                BuiltInRegistries.BLOCK.getOrThrow(tag).stream()
                    .forEach(b -> blocks.add(b.unwrapKey().orElseThrow().identifier().toString()));
                tags.add(tag.location().toString(), blocks);
            }
            var pickle = new JsonArray();
            var level = net.minecraft.world.level.EmptyBlockGetter.INSTANCE;
            for (var state : Block.BLOCK_STATE_REGISTRY) {
                boolean face = state.isFaceSturdy(level, BlockPos.ZERO, Direction.UP);
                if (face || !state.getCollisionShape(level,BlockPos.ZERO).getFaceShape(Direction.UP).isEmpty())
                    pickle.add(Block.getId(state));
            }
            root.add("pickle_support",pickle);
            var ops=lookup.createSerializationContext(JsonOps.INSTANCE);
            var coral=new JsonObject();
            for (var ref:lookup.lookupOrThrow(Registries.FEATURE).listElements().toList()) {
                String key=ref.key().identifier().toString();
                if (key.startsWith("minecraft:coral/"))
                    coral.add(key,Feature.DIRECT_CODEC.encodeStart(ops,ref.value()).getOrThrow());
            }
            root.add("coral",coral);
        }
        if (stalks) {
            for (var tag : List.of(BlockTags.SUPPORTS_CACTUS, BlockTags.SUPPORTS_SUGAR_CANE,
                    BlockTags.SUPPORTS_BAMBOO, BlockTags.BENEATH_BAMBOO_PODZOL_REPLACEABLE)) {
                var blocks = new JsonArray();
                BuiltInRegistries.BLOCK.getOrThrow(tag).stream()
                    .forEach(b -> blocks.add(b.unwrapKey().orElseThrow().identifier().toString()));
                tags.add(tag.location().toString(), blocks);
            }
            var liquids = new JsonArray();
            var lava = new JsonArray();
            for (var state:Block.BLOCK_STATE_REGISTRY) {
                if (state.liquid()) liquids.add(Block.getId(state));
                if (state.getFluidState().is(net.minecraft.tags.FluidTags.LAVA)) lava.add(Block.getId(state));
            }
            root.add("liquids",liquids);
            root.add("lava",lava);
        }
        if (netherPatches) {
            for (var tag : List.of(BlockTags.NYLIUM, BlockTags.SUPPORTS_NETHER_SPROUTS,
                    BlockTags.SUPPORTS_WARPED_FUNGUS, BlockTags.SUPPORTS_CRIMSON_FUNGUS,
                    BlockTags.SUPPORTS_WARPED_ROOTS, BlockTags.SUPPORTS_CRIMSON_ROOTS)) {
                var blocks = new JsonArray();
                BuiltInRegistries.BLOCK.getOrThrow(tag).stream()
                    .forEach(b -> blocks.add(b.unwrapKey().orElseThrow().identifier().toString()));
                tags.add(tag.location().toString(), blocks);
            }
        }
        if (netherFeatures) {
            var tag = BlockTags.CANNOT_PLACE_BASALT_PILLAR_ON;
            var blocks = new JsonArray();
            BuiltInRegistries.BLOCK.getOrThrow(tag).stream()
                .forEach(b -> blocks.add(b.unwrapKey().orElseThrow().identifier().toString()));
            tags.add(tag.location().toString(), blocks);
        }
        if (endFeatures) {
            var tag = BlockTags.SUPPORTS_CHORUS_PLANT;
            var blocks = new JsonArray();
            BuiltInRegistries.BLOCK.getOrThrow(tag).stream()
                .forEach(b -> blocks.add(b.unwrapKey().orElseThrow().identifier().toString()));
            tags.add(tag.location().toString(), blocks);
        }
        if (monsterRooms) {
            // UnderwaterMagmaFeature queries face occlusion rather than
            // collision or support. Keep only exceptions to the solid mask.
            var cover = new JsonArray();
            for (var state : Block.BLOCK_STATE_REGISTRY) {
                int mask = 0;
                for (Direction face : Direction.values()) {
                    if (Block.isShapeFullBlock(state.getFaceOcclusionShape(face))) mask |= 1 << face.get3DDataValue();
                }
                if (mask != (state.isSolidRender() ? 63 : 0)) {
                    cover.add((Block.getId(state) << 6) | mask);
                }
            }
            root.add("magma_cover", cover);
            for (var tag : List.of(BlockTags.BENEATH_TREE_PODZOL_REPLACEABLE, BlockTags.MOSS_REPLACEABLE, BlockTags.HUGE_RED_MUSHROOM_CAN_PLACE_ON,
                    BlockTags.HUGE_BROWN_MUSHROOM_CAN_PLACE_ON, BlockTags.REPLACEABLE_BY_MUSHROOMS,
                    BlockTags.SUPPORTS_MANGROVE_PROPAGULE, BlockTags.MANGROVE_LOGS_CAN_GROW_THROUGH,
                    BlockTags.MANGROVE_ROOTS_CAN_GROW_THROUGH, BlockTags.LUSH_GROUND_REPLACEABLE,
                    BlockTags.DRIPSTONE_REPLACEABLE, BlockTags.SULFUR_SPIKE_REPLACEABLE,
                    BlockTags.SUPPORTS_SMALL_DRIPLEAF, BlockTags.AZALEA_GROWS_ON, BlockTags.AZALEA_ROOT_REPLACEABLE)) {
                var blocks = new JsonArray();
                BuiltInRegistries.BLOCK.getOrThrow(tag).stream()
                    .forEach(b -> blocks.add(b.unwrapKey().orElseThrow().identifier().toString()));
                tags.add(tag.location().toString(), blocks);
            }
        }
        root.add("tags", tags);
        if (common) root.add("solid_states", solidStates());
        var biomes = lookup.lookupOrThrow(Registries.BIOME);
        var ids = new IdMapper<Holder<Biome>>();
        biomes.listElements().forEach(ids::add);
        palettes = new PalettedContainerFactory(Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY),
            Blocks.AIR.defaultBlockState(), null, Strategy.createForBiomes(ids),
            biomes.getOrThrow(Biomes.PLAINS), null, null);
        for (var key : List.of(NoiseGeneratorSettings.OVERWORLD, NoiseGeneratorSettings.NETHER,
                NoiseGeneratorSettings.END)) {
            var preset = key == NoiseGeneratorSettings.NETHER ? MultiNoiseBiomeSourceParameterList.Preset.NETHER
                : MultiNoiseBiomeSourceParameterList.Preset.OVERWORLD;
            BiomeSource source = key == NoiseGeneratorSettings.END ? TheEndBiomeSource.create(biomes)
                : MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(preset, biomes).parameters());
            var settings = lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(key);
            var generator = new NoiseBasedChunkGenerator(source, settings);
            var steps = FeatureSorter.buildFeaturesPerStep(List.copyOf(source.possibleBiomes()),
                b -> b.value().getGenerationSettings().features(), true);
            String dimension = key.identifier().toString();
            var placements = features(source, steps);
            if (((netherFeatures && key == NoiseGeneratorSettings.NETHER) || (endFeatures && key == NoiseGeneratorSettings.END))
                    && placements.size() != steps.stream().mapToInt(s -> s.features().size()).sum()) {
                throw new AssertionError("unhandled placement in the pinned biome lists");
            }
            root.add(dimension, placements);
            if (monsterRooms && Arrays.asList(args).contains("trace")) {
                if (key != NoiseGeneratorSettings.OVERWORLD) continue;
                List<Holder<Biome>> plains = List.of(biomes.getOrThrow(Biomes.PLAINS));
                trace(dimension, generator, steps, plains, 0, 0, 0);
                trace(dimension, generator, steps, plains, -123456789, -115, 16);
                trace(dimension, generator, steps, plains, Long.MAX_VALUE, 1874995, -1874995);
                trace(dimension, generator, steps, List.of(biomes.getOrThrow(Biomes.DEEP_DARK)), 0, 0, 0);
                trace(dimension, generator, steps, List.copyOf(source.possibleBiomes()), 7821, 17, -31);
                continue;
            }
            if (endFeatures && Arrays.asList(args).contains("trace")) {
                if (key != NoiseGeneratorSettings.END) continue;
                List<Holder<Biome>> main = List.of(biomes.getOrThrow(Biomes.THE_END));
                List<Holder<Biome>> small = List.of(biomes.getOrThrow(Biomes.SMALL_END_ISLANDS));
                List<Holder<Biome>> highlands = List.of(biomes.getOrThrow(Biomes.END_HIGHLANDS));
                for (int x : new int[]{-2, 0, 2}) for (int z : new int[]{-2, 2}) {
                    trace(dimension, generator, steps, main, 0, x, z);
                }
                trace(dimension, generator, steps, main, 0, 2, 0);
                trace(dimension, generator, steps, main, 0, 6, 0);
                trace(dimension, generator, steps, main, -123456789, -2, 0);
                trace(dimension, generator, steps, main, Long.MAX_VALUE, 2, 0);
                trace(dimension, generator, steps, highlands, 0, -188, 62);
                trace(dimension, generator, steps, highlands, -123456789, -129, 89);
                trace(dimension, generator, steps, highlands, Long.MAX_VALUE, -178, 63);
                trace(dimension, generator, steps, small, 0, 26, 60);
                trace(dimension, generator, steps, small, -123456789, 57, 60);
                trace(dimension, generator, steps, small, Long.MAX_VALUE, 241, 60);
                trace(dimension, generator, steps, highlands, 0, 1874995, -1874995);
                trace(dimension, generator, steps, List.copyOf(source.possibleBiomes()), 0, -47, 62);
                continue;
            }
            if (Arrays.asList(args).contains("trace")) {
                // Synthetic mixtures expose every ore variant, including cave and mountain filters.
                var options = (key == NoiseGeneratorSettings.END ? List.of(Biomes.THE_END)
                    : key == NoiseGeneratorSettings.NETHER ? List.of(Biomes.NETHER_WASTES,
                        Biomes.BASALT_DELTAS, Biomes.WARPED_FOREST, Biomes.SOUL_SAND_VALLEY)
                    : common ? List.of(Biomes.PLAINS, Biomes.MANGROVE_SWAMP, Biomes.SWAMP, Biomes.FROZEN_PEAKS,
                        Biomes.STONY_PEAKS, Biomes.SNOWY_SLOPES, Biomes.LUSH_CAVES, Biomes.BADLANDS, Biomes.DRIPSTONE_CAVES, Biomes.ICE_SPIKES)
                    : List.of(Biomes.PLAINS, Biomes.LUSH_CAVES, Biomes.BADLANDS,
                        Biomes.STONY_PEAKS, Biomes.DRIPSTONE_CAVES, Biomes.SNOWY_SLOPES))
                    .stream().map(b -> (Holder<Biome>)biomes.getOrThrow(b)).toList();
                if (vegetation && key == NoiseGeneratorSettings.OVERWORLD) {
                    options = List.copyOf(source.possibleBiomes());
                }
                trace(dimension, generator, steps, options, 0, 0, 0);
                trace(dimension, generator, steps, options, -123456789L, -115, 16);
                trace(dimension, generator, steps, vegetation && key == NoiseGeneratorSettings.OVERWORLD ?
                    List.of(biomes.getOrThrow(Biomes.PLAINS)) : options.subList(0, 1), Long.MAX_VALUE, 1874995, -1874995);
                if (netherPatches && key == NoiseGeneratorSettings.NETHER) {
                    int i = 0;
                    for (var id : List.of(Biomes.BASALT_DELTAS, Biomes.NETHER_WASTES,
                            Biomes.WARPED_FOREST, Biomes.CRIMSON_FOREST, Biomes.SOUL_SAND_VALLEY)) {
                        for (int repeat = 0; repeat < 3; ++repeat, ++i) {
                            trace(dimension, generator, steps, List.of(biomes.getOrThrow(id)),
                                -21917L + 61L * i, 51 - i * 7, i * 13 - 91);
                        }
                    }
                }
                if (vegetation && key == NoiseGeneratorSettings.OVERWORLD && !netherPatches) {
                    if (stalks) {
                        int i=0;
                        for (var k:List.of(Biomes.DESERT,Biomes.DESERT,Biomes.DESERT,Biomes.BADLANDS,Biomes.BADLANDS,
                                Biomes.RIVER,Biomes.SWAMP,Biomes.BAMBOO_JUNGLE,Biomes.JUNGLE,Biomes.BAMBOO_JUNGLE,
                                Biomes.SPARSE_JUNGLE,Biomes.DESERT)) {
                            trace(dimension, generator, steps, List.of(biomes.getOrThrow(k)),
                                -9655L + 89*i, 21-7*i, 11*i-13);
                            i++;
                        }
                        continue;
                    }
                    if (aquatic) {
                        int i=0;
                        for (var k:List.of(Biomes.WARM_OCEAN, Biomes.WARM_OCEAN, Biomes.WARM_OCEAN, Biomes.WARM_OCEAN,
                                Biomes.LUKEWARM_OCEAN, Biomes.DEEP_LUKEWARM_OCEAN, Biomes.OCEAN, Biomes.DEEP_OCEAN,
                                Biomes.COLD_OCEAN, Biomes.DEEP_COLD_OCEAN, Biomes.RIVER, Biomes.SWAMP)) {
                            trace(dimension, generator, steps, List.of(biomes.getOrThrow(k)),
                                -96215L + 77*i, 20-7*i, 11*i-13);
                            i++;
                        }
                        continue;
                    }
                    if (caverns) {
                        // Surface and underground lakes, cracked and intact geodes.
                        for (long seed : new long[]{9L, 64L, 195L, 505L, 12L, 15L, 100L}) {
                            trace(dimension, generator, steps, List.of(biomes.getOrThrow(Biomes.PLAINS)),
                                seed, 0, 0);
                        }
                        trace(dimension, generator, steps, List.of(biomes.getOrThrow(Biomes.RIVER)), 12L, 0, 0);
                        continue;
                    }
                    if (frost) {
                        // Exercise both iceberg states, cap choices and shape paths.
                        for (long seed : new long[]{13L, 56L, 85L, 9934L}) {
                            trace(dimension, generator, steps, List.of(biomes.getOrThrow(Biomes.FROZEN_OCEAN)),
                                seed, 0, 0);
                        }
                        int i = 0;
                        for (var name : List.of(Biomes.ICE_SPIKES, Biomes.SNOWY_PLAINS, Biomes.GROVE,
                                Biomes.FROZEN_OCEAN, Biomes.DEEP_FROZEN_OCEAN, Biomes.TAIGA,
                                Biomes.WINDSWEPT_FOREST, Biomes.FROZEN_RIVER)) {
                            trace(dimension, generator, steps, List.of(biomes.getOrThrow(name)),
                                -92779L + i * 77, 200 - 41 * i, 70 * i - 33);
                            i++;
                        }
                        continue;
                    }
                    var swamp = List.<Holder<Biome>>of(biomes.getOrThrow(Biomes.SWAMP));
                    trace(dimension, generator, steps, swamp, 74539L, 7, 11);
                    trace(dimension, generator, steps, swamp, Long.MIN_VALUE, -28, 19);
                    trace(dimension, generator, steps, swamp, 999333L, 1874998, -1874998);
                    trace(dimension, generator, steps, List.of(biomes.getOrThrow(Biomes.MEADOW)), 12341L, -3, -8);
                    trace(dimension, generator, steps, List.of(biomes.getOrThrow(Biomes.FLOWER_FOREST)), 23452L, 19, 1);
                    trace(dimension, generator, steps, List.of(biomes.getOrThrow(Biomes.JUNGLE)), -23456L, -93, 0);
                    if (woodlands) {
                        for (long seed : new long[]{495L, 1847L, 1943L}) {
                            trace(dimension, generator, steps, List.of(biomes.getOrThrow(Biomes.MEADOW)), seed, 0, 0);
                        }
                        int i = 0;
                        for (var name : List.of(Biomes.FOREST, Biomes.BIRCH_FOREST, Biomes.OLD_GROWTH_BIRCH_FOREST,
                                Biomes.TAIGA, Biomes.WINDSWEPT_FOREST, Biomes.WOODED_BADLANDS, Biomes.RIVER,
                                Biomes.GROVE, Biomes.SNOWY_PLAINS)) {
                            trace(dimension, generator, steps, List.of(biomes.getOrThrow(name)),
                                -129719L + i * 113, 19 - 37 * i, 17 * i - 4);
                            i++;
                        }
                    }
                }
            }
        }
        Path target = Path.of(args[0]);
        Files.createDirectories(target.getParent());
        Path temp = Files.createTempFile(target.getParent(), "ores-", ".tmp");
        try {
            var checksum = new CRC32();
            try (var out = new DataOutputStream(new CheckedOutputStream(
                    new BufferedOutputStream(Files.newOutputStream(temp)), checksum))) {
                out.writeBytes(vegetation ? "RVEG" : common ? "RDEC" : "RORE");
                out.writeInt(monsterRooms ? 12 : endFeatures ? 9 : netherFeatures ? 8 : netherPatches ? 7 : stalks ? 6 : aquatic ? 5 : caverns ? 4 : frost ? 3 : woodlands ? 2 : 1);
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

    @SuppressWarnings("deprecation")
    private static JsonArray features(BiomeSource source, List<FeatureSorter.StepFeatureData> steps) {
        var ops = lookup.createSerializationContext(JsonOps.INSTANCE);
        var result = new JsonArray();
        for (int step = 0; step < steps.size(); step++) {
            var features = steps.get(step).features();
            for (int index = 0; index < features.size(); index++) {
                var feature = features.get(index);
                var configured = feature.feature().value();
                if (!included(feature, step)) continue;
                var row = new JsonObject();
                row.addProperty("step", step);
                row.addProperty("index", index);
                row.addProperty("name", Objects.requireNonNull(names.get(feature)));
                row.add("placement", PlacedFeature.DIRECT_CODEC.encodeStart(ops, feature).getOrThrow()
                    .getAsJsonObject().get("placement"));
                row.add("definition", Feature.DIRECT_CODEC.encodeStart(ops, configured).getOrThrow());
                var nested = new ArrayList<PlacedFeature>();
                if (configured instanceof RandomSelectorFeature selector) {
                    selector.features().forEach(child -> nested.add(child.feature().value()));
                    nested.add(selector.defaultFeature().value());
                } else if (configured instanceof SimpleRandomSelectorFeature selector) {
                    selector.features().stream().forEach(child -> nested.add(child.value()));
                } else if (configured instanceof RandomBooleanSelectorFeature selector) {
                    nested.add(selector.featureTrue().value());
                    nested.add(selector.featureFalse().value());
                } else if (configured instanceof WeightedRandomSelectorFeature selector) {
                    selector.features().unwrap().forEach(child -> nested.add(child.value().value()));
                }
                if (!nested.isEmpty()) {
                    var options = new JsonArray();
                    for (var child : nested) {
                        var option = new JsonObject();
                        option.add("placement", PlacedFeature.DIRECT_CODEC.encodeStart(ops, child).getOrThrow()
                            .getAsJsonObject().get("placement"));
                        option.add("definition", Feature.DIRECT_CODEC.encodeStart(ops, child.feature().value()).getOrThrow());
                        options.add(option);
                    }
                    row.add("options", options);
                }
                var biomes = new JsonArray();
                for (var biome : source.possibleBiomes()) {
                    if (biome.value().getGenerationSettings().hasFeature(feature)) {
                        biomes.add(biome.unwrapKey().orElseThrow().identifier().toString());
                    }
                }
                row.add("biomes", biomes);
                result.add(row);
            }
        }
        return result;
    }

    // Five by five lets the nine central source chunks overlap in one stable
    // pass. The ore feature itself always accesses real canvas chunk sections.
    static String entityNbt(net.minecraft.world.level.block.entity.BlockEntity nest) {
        var bytes = new ByteArrayOutputStream();
        try {
            net.minecraft.nbt.NbtIo.writeAnyTag(nest.saveWithFullMetadata(lookup), new DataOutputStream(bytes));
        } catch (IOException ex) {
            throw new UncheckedIOException(ex);
        }
        return HexFormat.of().formatHex(bytes.toByteArray());
    }

    static PositionalRandomFactory regionRandom(RandomState state) {
        return state.getOrCreateRandomFactory(Identifier.withDefaultNamespace("worldgen_region_random"));
    }

    private record Tick(BlockPos pos, int state) {}
    private record BlockTick(BlockPos pos, String id) {}
    record Grid(ProtoChunk[] chunks, int cx, int cz, long seed, LevelHeightAccessor heights,
            List<Tick> ticks, List<BeehiveBlockEntity> nests, List<BlockTick> blockTicks,
            List<net.minecraft.world.level.block.entity.TheEndGatewayBlockEntity> gateways, List<String> crystals, Map<BlockPos,BlockEntity> rooms) {
        Grid(int cx, int cz, long seed, LevelHeightAccessor heights) {
            this(new ProtoChunk[25], cx, cz, seed, heights, new ArrayList<>(), new ArrayList<>(),
                new ArrayList<>(), new ArrayList<>(), new ArrayList<>(), new LinkedHashMap<>());
        }

        ProtoChunk chunk(int x, int z) {
            if (Math.abs(x-cx) > 2 || Math.abs(z-cz) > 2) throw new AssertionError("outside test grid");
            return chunks[(z-cz+2) * 5 + x-cx+2];
        }

        @SuppressWarnings({"unchecked","rawtypes"})
        WorldGenLevel level(BiomeManager manager, NoiseBasedChunkGenerator generator, RandomSource shapeRandom) {
            var server = levelFactory != null && (monsterRooms || endFeatures || (netherFeatures && generator.getSeaLevel() == 32))
                ? levelFactory.apply(generator) : null;
            return (WorldGenLevel)Proxy.newProxyInstance(WorldGenLevel.class.getClassLoader(),
                new Class<?>[]{WorldGenLevel.class}, (proxy, method, args) -> switch (method.getName()) {
                    case "getMinY" -> heights.getMinY();
                    case "getSeaLevel" -> server != null ? generator.getSeaLevel() : 63;
                    case "environmentAttributes" -> net.minecraft.world.attribute.EnvironmentAttributeReader.EMPTY;
                    case "getSeed" -> seed;
                    case "registryAccess" -> lookup;
                    case "getMaxY" -> heights.getMaxY();
                    case "getRawBrightness", "getBrightness" -> 0;
                    case "getRandom" -> shapeRandom;
                    case "addFreshEntity" -> {
                        if (!(args[0] instanceof net.minecraft.world.entity.boss.enderdragon.EndCrystal crystal)) {
                            throw new AssertionError(args[0]);
                        }
                        var p = crystal.blockPosition();
                        crystals.add(p.getX()+","+p.getY()+","+p.getZ()+","+Float.floatToIntBits(crystal.getYRot()));
                        yield true;
                    }
                    case "getBlockEntity" -> {
                        var p = (BlockPos)args[0];
                        var state = chunk(p.getX() >> 4, p.getZ() >> 4).getBlockState(p);
                        if (monsterRooms && args.length == 1) {
                            if (state.is(Blocks.CHEST)) yield rooms.computeIfAbsent(p.immutable(), pos -> new ChestBlockEntity(pos, state));
                            if (state.is(Blocks.SPAWNER)) yield rooms.computeIfAbsent(p.immutable(), pos -> new SpawnerBlockEntity(pos, state));
                            yield null;
                        }
                        if (state.is(Blocks.END_GATEWAY)) {
                            var gateway = new net.minecraft.world.level.block.entity.TheEndGatewayBlockEntity(p.immutable(), state);
                            gateways.add(gateway);
                            yield gateway;
                        }
                        if (!state.is(Blocks.BEE_NEST)) throw new AssertionError(state);
                        var nest = new BeehiveBlockEntity(p.immutable(), state);
                        nests.add(nest);
                        yield Optional.of(nest);
                    }
                    case "getHeightmapPos" -> {
                        var p = (BlockPos)args[1];
                        int y = chunk(p.getX() >> 4, p.getZ() >> 4)
                            .getHeight((Heightmap.Types)args[0], p.getX() & 15, p.getZ() & 15) + 1;
                        yield p.atY(y);
                    }
                    case "isStateAtPosition" -> {
                        var p = (BlockPos)args[0];
                        yield ((java.util.function.Predicate)args[1]).test(chunk(p.getX() >> 4, p.getZ() >> 4).getBlockState(p));
                    }
                    case "isFluidAtPosition" -> {
                        var p = (BlockPos)args[0];
                        yield ((java.util.function.Predicate)args[1]).test(chunk(p.getX() >> 4, p.getZ() >> 4).getFluidState(p));
                    }
                    case "getFluidState" -> {
                        var p = (BlockPos)args[0];
                        yield chunk(p.getX() >> 4, p.getZ() >> 4).getFluidState(p);
                    }
                    case "isInsideBuildHeight" -> args[0] instanceof BlockPos p
                        ? heights.isInsideBuildHeight(p) : heights.isInsideBuildHeight((int)args[0]);
                    case "getHeight" -> {
                        if (args == null) yield heights.getHeight();
                        int x = (int)args[1], z = (int)args[2];
                        yield chunk(x >> 4, z >> 4).getHeight((Heightmap.Types)args[0], x & 15, z & 15) + 1;
                    }
                    case "isOutsideBuildHeight" -> args[0] instanceof BlockPos p
                        ? heights.isOutsideBuildHeight(p) : heights.isOutsideBuildHeight((int)args[0]);
                    case "getSectionIndex" -> heights.getSectionIndex((int)args[0]);
                    case "getSectionsCount" -> heights.getSectionsCount();
                    case "getChunk" -> args[0] instanceof BlockPos p
                        ? chunk(p.getX() >> 4, p.getZ() >> 4) : chunk((int)args[0], (int)args[1]);
                    case "isEmptyBlock" -> {
                        BlockPos p = (BlockPos)args[0];
                        yield chunk(p.getX() >> 4, p.getZ() >> 4).getBlockState(p).isAir();
                    }
                    case "scheduleTick" -> {
                        if (vegetation && (int)args[2] > 0) yield null;
                        if ((int)args[2] != 0) throw new AssertionError("unexpected delay");
                        if (args[1] instanceof Block block) {
                            blockTicks.add(new BlockTick(((BlockPos)args[0]).immutable(),
                                BuiltInRegistries.BLOCK.getKey(block).toString()));
                            yield null;
                        }
                        var state = ((Fluid)args[1]).defaultFluidState().createLegacyBlock();
                        ticks.add(new Tick(((BlockPos)args[0]).immutable(), Block.getId(state)));
                        yield null;
                    }
                    case "getBlockState" -> {
                        BlockPos pos = (BlockPos)args[0];
                        yield chunk(pos.getX() >> 4, pos.getZ() >> 4).getBlockState(pos);
                    }
                    case "setBlock", "setBlockAndUpdate" -> {
                        BlockPos p = (BlockPos)args[0];
                        if (heights.isOutsideBuildHeight(p)) yield false;
                        var target = chunk(p.getX() >> 4, p.getZ() >> 4);
                        if (monsterRooms && !rooms.isEmpty() && target.getBlockState(p).getBlock() != ((BlockState)args[1]).getBlock()) {
                            rooms.remove(p);
                        }
                        target.getSection(heights.getSectionIndex(p.getY()))
                            .setBlockState(p.getX() & 15, p.getY() & 15, p.getZ() & 15, (BlockState)args[1], false);
                        target.getOrCreateHeightmapUnprimed(Heightmap.Types.OCEAN_FLOOR_WG)
                            .update(p.getX() & 15, p.getY(), p.getZ() & 15, (BlockState)args[1]);
                        target.getOrCreateHeightmapUnprimed(Heightmap.Types.MOTION_BLOCKING)
                            .update(p.getX() & 15, p.getY(), p.getZ() & 15, (BlockState)args[1]);
                        if (vegetation) for (var type : VEGETATION_MAPS) {
                            target.getOrCreateHeightmapUnprimed(type)
                                .update(p.getX() & 15, p.getY(), p.getZ() & 15, (BlockState)args[1]);
                        }
                        yield true;
                    }
                    case "getBiome" -> manager.getBiome((BlockPos)args[0]);
                    case "ensureCanWrite" -> true;
                    case "getLevel", "getMinecraftWorld" -> server;
                    default -> throw new AssertionError(method);
                });
        }
    }

    private static final List<Heightmap.Types> VEGETATION_MAPS = List.of(
        Heightmap.Types.WORLD_SURFACE_WG, Heightmap.Types.MOTION_BLOCKING_NO_LEAVES,
        Heightmap.Types.WORLD_SURFACE, Heightmap.Types.OCEAN_FLOOR);

    private static BlockState state(String dimension, int x, int y, int z, Holder<Biome> biome) {
        if (monsterRooms) {
            // Two-block openings in repeated strata. Gaps in the substrate
            // and protected blocks test both wall and safe replacement paths.
            if (y > 63) return Blocks.AIR.defaultBlockState();
            if (y == 63) return Blocks.GRASS_BLOCK.defaultBlockState();
            if (Math.floorMod(x + 7*z + 3*y, 101) == 0) return Blocks.BEDROCK.defaultBlockState();
            if (Math.floorMod(y, 7) < 2 && Math.floorMod(x + 5*z, 23) == 0)
                return Blocks.CAVE_AIR.defaultBlockState();
            if (Math.floorMod(y, 7) == 5 && Math.floorMod(x - 3*z, 19) == 0)
                return Blocks.WATER.defaultBlockState();
            return (y < 0 ? Blocks.DEEPSLATE : Blocks.STONE).defaultBlockState();
        }
        if (endFeatures && dimension.equals("minecraft:end")) {
            if (biome != null && biome.is(Biomes.SMALL_END_ISLANDS)) return Blocks.AIR.defaultBlockState();
            int top = x > 29_990_000 ? 126 : 63 + Math.floorMod(3*x - 5*z, 9);
            return (y < top ? Blocks.END_STONE : Blocks.AIR).defaultBlockState();
        }
        if (netherPatches && dimension.equals("minecraft:nether")) {
            if (y < 2 || y >= 126) return Blocks.BEDROCK.defaultBlockState();
            int layer = Math.floorMod(y, 19);
            int band = Math.floorMod(x * 3 - z * 7 + y / 19, 29);
            if (layer < 6 || layer == 18) return (band < 3 ? Blocks.BASALT : Blocks.NETHERRACK).defaultBlockState();
            if (layer == 6) {
                if (band < 5) return Blocks.SOUL_SOIL.defaultBlockState();
                if (band < 9) return Blocks.NETHERRACK.defaultBlockState();
                if (band < 11) return Blocks.SOUL_SAND.defaultBlockState();
                if (band < 20) return Blocks.WARPED_NYLIUM.defaultBlockState();
                return Blocks.CRIMSON_NYLIUM.defaultBlockState();
            }
            if (band == 0 && layer < 10) return Blocks.LAVA.defaultBlockState();
            if (band == 1 && layer < 8) return Blocks.WATER.defaultBlockState();
            if (band == 2) return Blocks.BLACKSTONE.defaultBlockState();
            return (band % 4 == 0 ? Blocks.CAVE_AIR : Blocks.AIR).defaultBlockState();
        }
        boolean grove = biome != null && biome.is(Biomes.GROVE);
        if (stalks && dimension.equals("minecraft:overworld") && biome!=null && !biome.is(Biomes.PLAINS)) {
            int k=Math.floorMod(x+7*z,37);
            if (y>63) {
                if (y==64 && k==4) return Blocks.LAVA.defaultBlockState();
                if (y==64 && k==9 || y==67 && k==17 || y==72 && k==19) return Blocks.STONE.defaultBlockState();
                return Blocks.AIR.defaultBlockState();
            }
            if (y==63) {
                if (Math.floorMod(x+z,11)==1) return Blocks.WATER.defaultBlockState()
                    .setValue(net.minecraft.world.level.block.LiquidBlock.LEVEL,(x&1)==0?0:4);
                return (biome.is(Biomes.DESERT)||biome.is(Biomes.BADLANDS) ? Blocks.SAND : Blocks.GRASS_BLOCK).defaultBlockState();
            }
            return (y<0 ? Blocks.DEEPSLATE : y<59 ? Blocks.STONE : Blocks.DIRT).defaultBlockState();
        }
        if (aquatic && dimension.equals("minecraft:overworld") && biome!=null && !biome.is(Biomes.PLAINS)) {
            int top = 42 + Math.floorMod(x + 2*z,20);
            if (y>62) return Blocks.AIR.defaultBlockState();
            if (y>top && y<=top+2 && Math.floorMod(3*x-z+y,7)==0)
                return Blocks.WATER.defaultBlockState().setValue(net.minecraft.world.level.block.LiquidBlock.LEVEL,(x&1)==0?4:8);
            if (y>top) return Blocks.WATER.defaultBlockState();
            if (y==top) return (Math.floorMod(x+7*z,19)==0 ? Blocks.MAGMA_BLOCK : Blocks.SAND).defaultBlockState();
            return (y<0?Blocks.DEEPSLATE:Blocks.STONE).defaultBlockState();
        }
        if (caverns && biome != null && biome.is(Biomes.PLAINS)) {
            if (y>63) return Blocks.AIR.defaultBlockState();
            if (y==63) return Blocks.GRASS_BLOCK.defaultBlockState();
            return (y<0?Blocks.DEEPSLATE:Blocks.STONE).defaultBlockState();
        }
        if (caverns && biome != null && biome.is(Biomes.RIVER) && y >= -47 && y <= -12) {
            // The geode's four distribution points are surrounded by water.
            return (Math.abs(x-10) <= 2 && Math.abs(z-8) <= 2 ?
                Blocks.DEEPSLATE : Blocks.WATER).defaultBlockState();
        }
        if (frost && biome != null) {
            if ((biome.is(Biomes.FROZEN_OCEAN) || biome.is(Biomes.DEEP_FROZEN_OCEAN)) && y >= 28) {
                if (y > 62) return Blocks.AIR.defaultBlockState();
                return (Math.floorMod(x + z * 3, 11) == 1 ? Blocks.PACKED_ICE : Blocks.WATER).defaultBlockState();
            }
            if (biome.is(Biomes.ICE_SPIKES) && y >= 63) {
                return (y == 63 ? Blocks.SNOW_BLOCK : Blocks.AIR).defaultBlockState();
            }
            if ((biome.is(Biomes.TAIGA) || biome.is(Biomes.WINDSWEPT_FOREST)) && y >= 60) {
                int top = 115 + Math.floorMod(x + z, 90);
                return (y > top ? Blocks.AIR : y == top ? Blocks.GRASS_BLOCK : Blocks.STONE).defaultBlockState();
            }
        }
        boolean overworld = dimension.equals("minecraft:overworld");
        int height = overworld ? 76 + Math.floorMod(x * 13 - z * 17, 205) : 119;
        if (vegetation && overworld && y >= 58) {
            int region = Math.floorMod(x + z, 13);
            if (y >= 65) return Blocks.AIR.defaultBlockState();
            if (grove && y == 64) return (region < 4 ? Blocks.POWDER_SNOW : Blocks.AIR).defaultBlockState();
            if (grove && y == 63) return Blocks.SNOW_BLOCK.defaultBlockState();
            if (region < 2 && y >= 63) return Blocks.WATER.defaultBlockState();
            if (y == 64) return Blocks.AIR.defaultBlockState();
            if (y == 63) return (region == 2 ? Blocks.SAND : Blocks.GRASS_BLOCK).defaultBlockState();
            return Blocks.DIRT.defaultBlockState();
        }
        if (common && overworld) {
            int region = Math.floorMod(x + z, 7);
            if (y > 64) return Blocks.AIR.defaultBlockState();
            if (region == 6 && y >= 58) return Blocks.SNOW_BLOCK.defaultBlockState();
            if (y > 61) return (region < 5 ? Blocks.WATER : Blocks.AIR).defaultBlockState();
            if (y == 59) return Blocks.AIR.defaultBlockState();
            if (y >= 58) return (region < 5 ? Blocks.DIRT : Blocks.MUD).defaultBlockState();
            if (y == 57) return Blocks.AIR.defaultBlockState();
        }
        if (y >= height) return Blocks.AIR.defaultBlockState();
        int value = Math.floorMod(x * 3 - z * 7 + y * 5, 53);
        if (value == 0) return Blocks.CAVE_AIR.defaultBlockState();
        if (value == 7) return Blocks.WATER.defaultBlockState();
        if (overworld) {
            if (value % 5 == 0) return Blocks.TUFF.defaultBlockState();
            return (y < 0 ? Blocks.DEEPSLATE : Blocks.STONE).defaultBlockState();
        }
        if (dimension.equals("minecraft:end")) return Blocks.END_STONE.defaultBlockState();
        return (value % 5 == 0 ? Blocks.BASALT : Blocks.NETHERRACK).defaultBlockState();
    }

    private static long checksum(ProtoChunk chunk, int height) {
        var crc = new CRC32();
        byte[] column = new byte[height * 4];
        for (int z = 0; z < 16; z++) for (int x = 0; x < 16; x++) {
            for (int y = 0; y < height; y++) {
                int id = Block.getId(chunk.getSection(y >> 4).getBlockState(x, y & 15, z));
                for (int i = 0; i < 4; i++) column[y * 4 + i] = (byte)(id >>> (8*i));
            }
            crc.update(column);
        }
        return crc.getValue();
    }

    private static void trace(String dimension, NoiseBasedChunkGenerator generator,
            List<FeatureSorter.StepFeatureData> steps, List<Holder<Biome>> biomes, long seed, int cx, int cz) {
        int min = generator.getMinY(), depth = generator.getGenDepth();
        var singleBiome = biomes.size() == 1 ? biomes.getFirst() : null;
        var heights = LevelHeightAccessor.create(min, min == 0 ? 256 : 384);
        Grid grid = new Grid(cx, cz, seed, heights);
        var posts = new ArrayList<BlockPos>();
        for (int i = 0; i < 25; ++i) {
            int x = cx + i % 5 - 2, z = cz + i / 5 - 2;
            var chunk = new ProtoChunk(new ChunkPos(x, z), UpgradeData.EMPTY, heights, palettes, null) {
                @Override public void markPosForPostProcessing(BlockPos pos) {
                    posts.add(pos.immutable());
                    super.markPosForPostProcessing(pos);
                }
            };
            var floor = chunk.getOrCreateHeightmapUnprimed(Heightmap.Types.OCEAN_FLOOR_WG);
            var motion = chunk.getOrCreateHeightmapUnprimed(Heightmap.Types.MOTION_BLOCKING);
            var extras = VEGETATION_MAPS.stream().map(chunk::getOrCreateHeightmapUnprimed).toList();
            grid.chunks[i] = chunk;
            for (int dz = 0; dz < 16; ++dz) for (int dx = 0; dx < 16; ++dx) {
                for (int dy = depth - 1; dy >= 0; --dy) {
                    var state = state(dimension, x * 16 + dx, min + dy, z * 16 + dz, singleBiome);
                    if (state.is(Blocks.AIR)) continue;
                    chunk.getSection(dy >> 4).setBlockState(dx, dy & 15, dz, state, false);
                    floor.update(dx, min + dy, dz, state);
                    motion.update(dx, min + dy, dz, state);
                    if (vegetation) for (var extra : extras) extra.update(dx, min + dy, dz, state);
                }
            }
        }
        BiomeResolver resolver = (x,y,z) -> {
            int clamped = Math.clamp(y, min >> 2, (min + heights.getHeight() - 1) >> 2);
            return biomes.get(Math.floorMod(x * 7 + clamped * 5 + z, biomes.size()));
        };
        var manager = new BiomeManager(resolver, BiomeManager.obfuscateSeed(seed));
        var state = RandomState.create(lookup.lookupOrThrow(Registries.NOISE), seed, generator.generatorSettings().value());
        var regionRandom = regionRandom(state);
        Bootstrap.realStdoutPrintln("GRID " + dimension + " " + seed + " " + cx + " " + cz);
        if (vegetation) {
            Bootstrap.realStdoutPrintln("BIOMES " + String.join(" ",biomes.stream()
                .map(b -> b.unwrapKey().orElseThrow().identifier().toString()).toList()));
        }
        for (int z = cz - 1; z <= cz + 1; z++) for (int x = cx - 1; x <= cx + 1; x++) {
            var world = grid.level(manager, generator, regionRandom.at(new ChunkPos(x, z).getWorldPosition()));
            var placer = new FeaturePlacer(world, generator);
            var random = new WorldgenRandom(new XoroshiroRandomSource(0L));
            var origin = new BlockPos(x * 16, min, z * 16);
            long populationSeed = random.setDecorationSeed(seed, x * 16, z * 16);
            int active = 0, success = 0;
            for (int step = 0; step < steps.size(); step++) {
                var features = steps.get(step).features();
                for (int index = 0; index < features.size(); index++) {
                    var feature = features.get(index);
                    if (!included(feature, step)) continue;
                    if (biomes.stream().noneMatch(b -> b.value().getGenerationSettings().hasFeature(feature))) continue;
                    active++;
                    random.setFeatureSeed(populationSeed, index, step);
                    if (placer.placeWithBiomeCheck(feature, random, origin)) {
                        success++;
                        if (monsterRooms && feature.feature().value() instanceof MonsterRoomFeature)
                            Bootstrap.realStdoutPrintln("MONSTER_ROOMS "+names.get(feature));
                        if (endFeatures && END_FEATURES.contains(names.get(feature)))
                            Bootstrap.realStdoutPrintln("END_FEATURES "+names.get(feature));
                        if (netherFeatures && NETHER_FEATURES.contains(names.get(feature)))
                            Bootstrap.realStdoutPrintln("NETHER_FEATURES "+names.get(feature));
                        if (netherPatches && NETHER_PATCHES.contains(names.get(feature)))
                            Bootstrap.realStdoutPrintln("NETHER_PATCHES "+names.get(feature));
                        if (stalks && STALKS.contains(names.get(feature)))
                            Bootstrap.realStdoutPrintln("STALKS "+names.get(feature));
                        if (aquatic && AQUATIC.contains(names.get(feature)))
                            Bootstrap.realStdoutPrintln("AQUATIC "+names.get(feature));
                    }
                }
            }
            var row = new StringBuilder("SOURCE " + x + " " + z + " " + active + " " + success + " " + random.getCount());
            for (int dz = -1; dz <= 1; dz++) for (int dx = -1; dx <= 1; dx++) {
                row.append(' ').append(checksum(grid.chunk(x + dx, z + dz),
                    (netherPatches && dimension.equals("minecraft:nether")) || endFeatures ? heights.getHeight() : depth));
            }
            if (common) {
                for (Tick t : grid.ticks) {
                    var p = t.pos();
                    row.append(" T,").append(p.getX()).append(',').append(p.getY()).append(',').append(p.getZ())
                        .append(',').append(t.state());
                }
                for (var t : grid.blockTicks) {
                    var p = t.pos();
                    row.append(" K,").append(p.getX()).append(',').append(p.getY()).append(',').append(p.getZ())
                        .append(',').append(t.id()).append(",0,0");
                }
                grid.blockTicks.clear();
                for (var p : posts) {
                    row.append(" P,").append(p.getX()).append(',').append(p.getY()).append(',').append(p.getZ());
                }
                for (var nest : grid.nests) row.append(" B,").append(entityNbt(nest));
                for (var gateway : grid.gateways) row.append(" G,").append(entityNbt(gateway));
                for (var crystal : grid.crystals) row.append(" C,").append(crystal);
                for (var entity : grid.rooms.values()) row.append(" R,").append(entityNbt(entity));
                grid.rooms.clear();
                grid.gateways.clear();
                grid.crystals.clear();
                grid.nests.clear();
                grid.ticks.clear();
                posts.clear();
            }
            Bootstrap.realStdoutPrintln(row.toString());
        }
    }
}
