import java.util.*;
import java.util.stream.*;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.core.*;
import net.minecraft.core.registries.*;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.tags.TagKey;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.data.worldgen.*;
import net.minecraft.data.worldgen.biome.*;
import net.minecraft.data.worldgen.features.*;
import net.minecraft.data.worldgen.placement.*;
import net.minecraft.data.worldgen.material.*;
import net.minecraft.data.loot.LootTableProvider;
import net.minecraft.data.loot.packs.*;
import net.minecraft.advancements.Advancement;
import net.minecraft.data.advancements.AdvancementProvider;
import net.minecraft.data.advancements.AdvancementSubProvider;
import net.minecraft.data.advancements.packs.*;
import net.minecraft.world.level.storage.loot.BuiltInLootTables;
import net.minecraft.world.level.storage.loot.LootTable;
import net.minecraft.util.*;
import net.minecraft.world.level.biome.BiomeGenerationSettings;
import com.mojang.serialization.JsonOps;
import java.lang.reflect.Modifier;

class WorldgenOracle {
    static final java.io.PrintStream TRACE = System.out;
    record Coord(int index) implements BoundedFloatFunction<float[]> {
        public float apply(float[] v) { return v[index]; }
        public Interval range() { return Interval.INFINITE; }
    }

    static long add(long hash, int value) { return (hash ^ Integer.toUnsignedLong(value)) * 1099511628211L; }
    static long splineHash(long hash, CubicSpline<Coord> s) {
        if (s instanceof CubicSpline.Constant<Coord> c) return add(add(hash, 0), Float.floatToIntBits(c.value()));
        var m = (CubicSpline.Multipoint<Coord>) s;
        hash = add(add(add(hash, 1), m.coordinate().index()), m.locations().length);
        for (int i = 0; i < m.locations().length; i++) {
            hash = add(add(hash, Float.floatToIntBits(m.locations()[i])), Float.floatToIntBits(m.derivatives()[i]));
            hash = splineHash(hash, m.values().get(i));
        }
        return hash;
    }

    record Trace<T>(HolderLookup.Provider registries, String pack, String target) implements BootstrapContext<T> {
        public Holder.Reference<T> register(ResourceKey<T> key, T value) {
            String sources = StackWalker.getInstance().walk(frames -> frames.map(StackWalker.StackFrame::getClassName)
                .filter(name -> name.startsWith("net.minecraft.data.")).map(name -> name.substring("net.minecraft.data.".length()).split("\\$")[0])
                .distinct().collect(Collectors.joining(",")));
            TRACE.printf("ENTRY\t%s\t%s\t%s\t%s%n", pack, key.registry(), key.identifier(), sources);
            return registries.lookupOrThrow(ResourceKey.<T>createRegistryKey(key.registry())).getOrThrow(key);
        }
        public <S> HolderGetter<S> lookup(ResourceKey<? extends Registry<? extends S>> key) {
            var backing = registries.lookupOrThrow(key);
            if (target == null) return backing;
            return new HolderGetter<S>() {
                public Optional<Holder.Reference<S>> get(ResourceKey<S> id) {
                    TRACE.printf("DEPENDENCY\t%s\t%s\t%s%n", target, id.registry(), id.identifier());
                    return backing.get(id);
                }
                public Optional<HolderSet.Named<S>> get(TagKey<S> id) {
                    TRACE.printf("DEPENDENCY\t%s\t%s\t#%s%n", target, id.registry().identifier(), id.location());
                    return backing.get(id);
                }
            };
        }
        public <S> Stream<Holder.Reference<S>> listContextElements(ResourceKey<? extends Registry<? extends S>> key) {
            return registries.lookupOrThrow(key).listElements();
        }
    }
    static <T> void trace(HolderLookup.Provider registries, String pack, String target, SingleRegistryBootstrap<T> bootstrap) {
        bootstrap.run(new Trace<T>(registries, pack, target));
    }

    static void dumpBiomeDefaults(HolderLookup.Provider world) throws ReflectiveOperationException {
        var methods = Arrays.stream(BiomeDefaultFeatures.class.getDeclaredMethods())
            .filter(method -> Modifier.isPublic(method.getModifiers())
                && method.getParameterCount() > 0
                && method.getParameterTypes()[0] == BiomeGenerationSettings.Builder.class)
            .sorted(Comparator.comparing(java.lang.reflect.Method::toString)).toList();
        for (var method : methods) {
            for (boolean option : method.getParameterCount() == 1 ? new boolean[]{false} : new boolean[]{false, true}) {
                var builder = new BiomeGenerationSettings.Builder(world.lookupOrThrow(Registries.PLACED_FEATURE), world.lookupOrThrow(Registries.CARVER));
                var name = method.getName();
                if (method.getParameterCount() == 1) {
                    method.invoke(null, builder);
                } else {
                    method.invoke(null, builder, option);
                    name += ":" + option;
                }
                var data = BiomeGenerationSettings.CODEC.codec()
                    .encodeStart(world.createSerializationContext(JsonOps.INSTANCE), builder.build()).getOrThrow();
                TRACE.printf("BIOME_DEFAULT\t%s\t%s%n", name, data);
            }
        }
    }

    static void expectFailure(String name, String reason, Runnable action) {
        try {
            action.run();
        } catch (IllegalStateException error) {
            if (Arrays.stream(error.getSuppressed()).anyMatch(cause -> cause.getMessage().contains(reason))) {
                TRACE.println("CHECK\t" + name);
                return;
            }
            throw error;
        }
        throw new AssertionError("Expected validation failure for " + name);
    }

    static void checkBootstrapValidation(HolderLookup.Provider world) {
        var id = ResourceKey.create(Registries.LOOT_TABLE, Identifier.parse("test:bootstrap"));
        var table = LootTable.lootTable().build();
        var built = new RegistrySetBuilder().add(Registries.LOOT_TABLE, context -> {
            var forward = context.lookup(Registries.LOOT_TABLE).getOrThrow(id);
            if (forward.isBound() || context.register(id, table) != forward) {
                throw new AssertionError("Registration changed the forward holder's identity");
            }
        }).build(RegistryAccess.EMPTY);
        if (built.lookupOrThrow(Registries.LOOT_TABLE).getOrThrow(id).value() != table) {
            throw new AssertionError("Forward holder was not bound");
        }
        TRACE.println("CHECK\tforward_holder");

        expectFailure("missing_required_loot", "No value registered for key test:bootstrap", () ->
            new RegistrySetBuilder().add(Registries.LOOT_TABLE, new LootTableProvider(Set.of(id), List.of())).build(RegistryAccess.EMPTY));

        AdvancementSubProvider.Factory child = output -> new AdvancementSubProvider(output) {
            public void generate() {
                Advancement.Builder.advancement().save(output, "test:duplicate");
            }
        };
        expectFailure("duplicate_advancement", "Duplicate registration", () ->
            new RegistrySetBuilder().add(Registries.ADVANCEMENT, new AdvancementProvider(List.of(child, child))).build(world));
    }

    public static void main(String[] args) throws ReflectiveOperationException {
        var c = new Coord(0);
        var e = new Coord(1);
        var w = new Coord(2);
        var r = new Coord(3);
        for (boolean amplified : new boolean[]{false, true}) {
            for (var spline : List.of(TerrainProvider.overworldOffset(c, e, r, amplified),
                    TerrainProvider.overworldFactor(c, e, w, r, amplified), TerrainProvider.overworldJaggedness(c, e, w, r, amplified))) {
                long hash = splineHash(1469598103934665603L, spline);
                long samples = 1469598103934665603L;
                for (int i = -12; i <= 12; i++)
                    for (int j = -12; j <= 12; j++)
                        for (int k = -12; k <= 12; k++)
                            samples = add(samples, Float.floatToIntBits(CubicSpline.sample(spline, new float[]{i/10f,j/10f,k/10f,TerrainProvider.peaksAndValleys(k/10f)})));
                TRACE.printf("SPLINE\t%b\t%016x\t%016x%n", amplified, hash, samples);
            }
        }
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var world = VanillaRegistries.createWorldLookup();
        var reload = VanillaRegistries.createReloadableLookup(world);
        checkBootstrapValidation(world);
        dumpBiomeDefaults(world);
        trace(world, "Vanilla", "dimension_type", DimensionTypes::bootstrap);
        trace(world, "Vanilla", "worldgen/carver", Carvers::bootstrap);
        trace(world, "Vanilla", "worldgen/feature", FeatureUtils::bootstrap);
        trace(world, "Vanilla", "worldgen/placed_feature", PlacementUtils::bootstrap);
        trace(world, "Vanilla", "worldgen/structure", Structures::bootstrap);
        trace(world, "Vanilla", "worldgen/structure_set", StructureSets::bootstrap);
        trace(world, "Vanilla", "worldgen/processor_list", ProcessorLists::bootstrap);
        trace(world, "Vanilla", "worldgen/template_pool", Pools::bootstrap);
        trace(world, "Vanilla", "worldgen/biome", BiomeData::bootstrap);
        trace(world, "Vanilla", "worldgen/noise", NoiseData::bootstrap);
        trace(world, "Vanilla", "worldgen/material_rule", VanillaMaterialRules::bootstrap);
        trace(world, "Vanilla", "worldgen/material_condition", VanillaMaterialConditions::bootstrap);
        trace(world, "Vanilla", "worldgen/block_state_provider", BlockStateProviders::bootstrap);
        trace(reload, "Vanilla", null, VanillaLootTableProvider.create());
        trace(reload, "Vanilla", null, VanillaAdvancementProvider.create());
        trace(reload, "TradeRebalance", null, TradeRebalanceLootTableProvider.create());
        BuiltInLootTables.all().stream().map(k -> k.identifier().toString()).sorted().forEach(k -> TRACE.println("REQUIRED\t" + k));
        Util.shutdownExecutors();
    }
}
