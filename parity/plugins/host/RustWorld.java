import com.google.common.base.Preconditions;
import io.canvasmc.canvas.event.EntityPostTeleportAsyncEvent;
import io.canvasmc.canvas.event.EntityTeleportAsyncEvent;
import io.papermc.paper.math.Position;
import io.papermc.paper.block.fluid.PaperFluidData;
import io.papermc.paper.raytracing.BlockCollisionMode;
import io.papermc.paper.raytracing.PositionedRayTraceConfigurationBuilder;
import io.papermc.paper.raytracing.PositionedRayTraceConfigurationBuilderImpl;
import io.papermc.paper.raytracing.RayTraceTarget;
import io.papermc.paper.world.MoonPhase;
import io.papermc.paper.world.PaperWorldClock;
import io.papermc.paper.world.WorldClock;
import io.papermc.paper.world.chunk.ChunkGenerationState;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemoryLayout;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SegmentAllocator;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.ref.ReferenceQueue;
import java.lang.ref.WeakReference;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Proxy;
import java.io.ByteArrayInputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Collection;
import java.util.Map;
import java.util.Set;
import java.util.List;
import java.util.Objects;
import java.util.Random;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Consumer;
import java.util.function.IntUnaryOperator;
import java.util.function.Predicate;
import java.util.function.Supplier;
import net.kyori.adventure.text.Component;
import io.papermc.paper.adventure.PaperAdventure;
import org.bukkit.craftbukkit.util.CraftChatMessage;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.Holder;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.IntArrayTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.Tag;
import net.minecraft.world.level.BlockGetter;
import net.minecraft.world.level.ClipContext;
import net.minecraft.world.level.CollisionGetter;
import net.minecraft.world.level.LevelHeightAccessor;
import net.minecraft.world.level.SignalGetter;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.HitResult;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.phys.shapes.VoxelShape;
import net.minecraft.world.phys.shapes.Shapes;
import net.minecraft.world.clock.WorldClocks;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.entity.BlockEntityType;
import net.minecraft.world.level.chunk.PalettedContainer;
import net.minecraft.world.level.chunk.PalettedContainerRO;
import net.minecraft.world.level.chunk.ProtoChunk;
import net.minecraft.world.level.chunk.UpgradeData;
import net.minecraft.world.level.levelgen.Heightmap;
import org.bukkit.Bukkit;
import org.bukkit.Chunk;
import org.bukkit.ChunkSnapshot;
import org.bukkit.FeatureFlag;
import org.bukkit.FluidCollisionMode;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.WorldType;
import org.bukkit.block.Biome;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.block.PistonMoveReaction;
import org.bukkit.block.data.BlockData;
import org.bukkit.boss.BarColor;
import org.bukkit.boss.BarStyle;
import org.bukkit.boss.BossBar;
import org.bukkit.boss.DragonBattle;
import org.bukkit.block.TileState;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftChunkSnapshot;
import org.bukkit.craftbukkit.CraftSoundGroup;
import org.bukkit.craftbukkit.block.CraftBiome;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.block.CraftBlockState;
import org.bukkit.craftbukkit.entity.CraftEntity;
import org.bukkit.entity.AbstractArrow;
import org.bukkit.entity.Arrow;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EnderCrystal;
import org.bukkit.entity.EnderDragon;
import org.bukkit.entity.FallingBlock;
import org.bukkit.entity.Firework;
import org.bukkit.entity.Projectile;
import org.bukkit.entity.TippedArrow;
import org.bukkit.entity.SpectralArrow;
import org.bukkit.entity.Trident;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.EntityTeleportEvent;
import org.bukkit.event.player.PlayerTeleportEvent.TeleportCause;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Item;
import org.bukkit.entity.LightningStrike;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Mob;
import org.bukkit.entity.Player;
import org.bukkit.entity.SpawnCategory;
import org.bukkit.event.world.ClockTimeSkipEvent;
import org.bukkit.event.world.TimeSkipEvent;
import org.bukkit.event.weather.LightningStrikeEvent;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.generator.BiomeProvider;
import org.bukkit.generator.WorldInfo;
import org.bukkit.generator.structure.GeneratedStructure;
import org.bukkit.generator.structure.Structure;
import org.bukkit.generator.structure.StructurePiece;
import org.bukkit.inventory.EntityEquipment;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.craftbukkit.util.CraftMagicNumbers;
import org.bukkit.craftbukkit.util.CraftVoxelShape;
import org.bukkit.util.BoundingBox;
import org.bukkit.util.NumberConversions;
import org.bukkit.util.RayTraceResult;
import org.bukkit.util.Vector;
import org.bukkit.persistence.PersistentDataContainer;
import org.bukkit.plugin.Plugin;
import org.bukkit.craftbukkit.generator.structure.CraftStructure;
import org.bukkit.craftbukkit.persistence.CraftPersistentDataContainer;
import org.bukkit.craftbukkit.persistence.CraftPersistentDataTypeRegistry;

import static java.lang.foreign.ValueLayout.ADDRESS;
import static java.lang.foreign.ValueLayout.JAVA_DOUBLE;
import static java.lang.foreign.ValueLayout.JAVA_INT;
import static java.lang.foreign.ValueLayout.JAVA_LONG;

/**
 * A narrow, fail-closed World adapter. Location objects contain coordinates,
 * never cached block data or an ownership token. Both downcalls recheck the
 * region on the Rust worker. Only loaded chunks and physics-free writes in
 * this probe are supported. Owner snapshots and temporary event previews are
 * read-only. Machine timers come from placed blocks.
 */
final class RustWorld {
    private final BlockTileStates tileStates = new BlockTileStates();
    private final MethodHandle chunkAt, get, set, action, machine, configFlags;
    private final boolean live;
    private volatile org.bukkit.Difficulty fixtureDifficulty = org.bukkit.Difficulty.NORMAL;

    private final Map<Long, Long> inhabitedTimes = new ConcurrentHashMap<>();
    private final WorldMetadata.Settings settings = new WorldMetadata.Settings();
    private final LiveGame.PlayPackets packets;
    private final HashMap<UUID, EntityReference> entityHandles = new HashMap<>();
    private final ReferenceQueue<Entity> collectedEntities = new ReferenceQueue<>();

    private static final class EntityReference extends WeakReference<Entity> {
        final UUID uuid;

        EntityReference(UUID uuid, Entity entity, ReferenceQueue<Entity> collected) {
            super(entity, collected);
            this.uuid = uuid;
        }
    }
    private final AtomicInteger ticketCleanups = new AtomicInteger();
    final World world;
    private volatile net.minecraft.server.level.ServerLevel levelHandle;
    private DragonBattle dragonBattle;
    RuleBridge rules;
    ViewDistances distances;
    ServerLimits limits;
    io.canvasmc.canvas.region.WorldRegionizer regionizer;

    MountedWorlds mounted;
    LiveWorldBorder border;
    // Only expose the original clock snapshot during the skip callback.
    private record ClockSnapshot(WorldClock clock, long current) {}
    private final ThreadLocal<ClockSnapshot> skipping = new ThreadLocal<>();
    private static final ThreadLocal<PluginLightning> pluginLightning = new ThreadLocal<>();

    private static final class PluginLightning {
        final Location at;
        final boolean effect;
        UUID uuid;
        PendingSpawn spawn;
        Consumer<Entity> initialize;
        Throwable failure;

        PluginLightning(Location at, boolean effect) {
            this.at = at;
            this.effect = effect;
        }
    }

    // The native event callback runs synchronously inside the spawning call.
    static LightningStrikeEvent pluginLightningEvent(LightningStrikeEvent event) {
        var pending = pluginLightning.get();
        if (pending == null || event.getCause() != LightningStrikeEvent.Cause.COMMAND
            || !pending.at.equals(event.getLightning().getLocation())) {
            return event;
        }
        pluginLightning.remove();
        var bolt = event.getLightning();
        pending.uuid = bolt.getUniqueId();
        org.mockito.Mockito.doReturn(pending.effect).when(bolt).isEffect();
        if (pending.spawn != null) {
            var spark = pending.spawn;
            spark.id = bolt.getEntityId();
            spark.uuid = pending.uuid;
            try {
                if (pending.initialize != null) pending.initialize.accept(spark.entity);
            } catch (RuntimeException | Error failure) {
                spark.removed = true;
                pending.failure = failure;
                throw failure;
            }
            if (spark.removed) {
                // Abort the native event exchange before dispatching Bukkit listeners.
                throw new IllegalStateException("Lightning discarded by initializer");
            }
            return new LightningStrikeEvent(event.getWorld(), (LightningStrike) spark.entity,
                    LightningStrikeEvent.Cause.CUSTOM) {
                @Override public boolean isCancelled() {
                    return spark.removed || super.isCancelled();
                }
            };
        }
        return new LightningStrikeEvent(event.getWorld(), bolt, LightningStrikeEvent.Cause.CUSTOM);
    }

    String nightSkip(org.bukkit.plugin.PluginManager manager, long current, long amount) {
        var clock = PaperWorldClock.minecraftHolderToBukkit(
            CraftRegistry.getMinecraftRegistry(Registries.WORLD_CLOCK).getOrThrow(WorldClocks.OVERWORLD));
        // CraftEventFactory uses the per-world subclass under Paper's default.
        var reason = ClockTimeSkipEvent.SkipReason.NIGHT_SKIP;
        var config = io.papermc.paper.configuration.GlobalConfiguration.get();
        var event = config != null && config.time != null && config.time.affectsAllWorlds
            ? new ClockTimeSkipEvent(clock, reason, amount)
            : new TimeSkipEvent(world, clock, reason, amount);
        skipping.set(new ClockSnapshot(clock, current));
        try {
            manager.callEvent(event);
            return event.isCancelled() ? "cancel" : Long.toString(event.getSkipAmount());
        } finally {
            skipping.remove();
        }
    }

    private final RustApiBridge api;
    private final int dimension;
    final RaidEvents raids;
    private final MethodHandle loadedChunks;

    private final WorldBlockReader blockReader = new WorldBlockReader();

    private final class WorldBlockReader implements SignalGetter, CollisionGetter {
        @Override public int getMinY() { return world.getMinHeight(); }
        @Override public int getHeight() { return world.getMaxHeight() - getMinY(); }
        @Override public net.minecraft.world.level.block.entity.BlockEntity getBlockEntity(BlockPos pos) { return null; }
        @Override public BlockState getBlockStateIfLoaded(BlockPos pos) {
            if (pos.getY() < getMinY() || pos.getY() >= world.getMaxHeight()) return Blocks.VOID_AIR.defaultBlockState();
            int id = rawStateIdAt(pos.getX(), pos.getY(), pos.getZ());
            return id < 0 ? null : net.minecraft.world.level.block.Block.stateById(id);
        }
        @Override public BlockState getBlockState(BlockPos pos) {
            return Objects.requireNonNullElse(getBlockStateIfLoaded(pos), Blocks.VOID_AIR.defaultBlockState());
        }
        @Override public net.minecraft.world.level.material.FluidState getFluidIfLoaded(BlockPos pos) {
            var state = getBlockStateIfLoaded(pos);
            return state == null ? null : state.getFluidState();
        }
        @Override public net.minecraft.world.level.material.FluidState getFluidState(BlockPos pos) {
            return getBlockState(pos).getFluidState();
        }
        @Override public BlockGetter getChunkForCollisions(int x, int z) {
            return world.isChunkLoaded(x, z) ? this : null;
        }

        @Override public net.minecraft.world.level.border.WorldBorder getWorldBorder() {
            return levelHandle((org.bukkit.craftbukkit.CraftWorld) world).getWorldBorder();
        }

        @Override public List<VoxelShape> getEntityCollisions(net.minecraft.world.entity.Entity except, AABB bounds) {
            if (!live) return List.of();
            var box = new BoundingBox(bounds.minX, bounds.minY, bounds.minZ, bounds.maxX, bounds.maxY, bounds.maxZ);
            return nearbyEntities(box, entity -> entity instanceof org.bukkit.entity.Boat
                || entity instanceof org.bukkit.entity.HappyGhast || entity instanceof org.bukkit.entity.Shulker)
                .stream().map(entity -> {
                    var body = entity.getBoundingBox();
                    return Shapes.create(new AABB(body.getMinX(), body.getMinY(), body.getMinZ(),
                        body.getMaxX(), body.getMaxY(), body.getMaxZ()));
                }).toList();
        }
    }

    RustWorld(SymbolLookup symbols, ThreadLocal<Long> clock) {
        this(symbols, clock, null, 0);
    }

    boolean isLive() { return live; }

    org.bukkit.Difficulty fixtureDifficulty() { return fixtureDifficulty; }

    void fixtureDifficulty(org.bukkit.Difficulty value) {
        if (value == null) throw new IllegalArgumentException("Difficulty is required");
        fixtureDifficulty = value;
    }

    private static final Map<World, WeakReference<RustWorld>> LIVE_LEVELS =
        java.util.Collections.synchronizedMap(new java.util.WeakHashMap<>());

    static RustWorld liveLevel(World world) {
        var ref = LIVE_LEVELS.get(world);
        return ref == null ? null : ref.get();
    }

    static RustWorld live(SymbolLookup symbols, RustApiBridge api, int dimension) {
        return new RustWorld(symbols, null, api, dimension);
    }

    private RustWorld(SymbolLookup symbols, ThreadLocal<Long> clock, RustApiBridge api, int dimension) {
        var linker = Linker.nativeLinker();
        this.api = api;
        this.dimension = dimension;
        live = api != null;
        packets = live ? new LiveGame.PlayPackets(symbols) : null;
        raids = new RaidEvents(this, live ? symbols : null, dimension);
        loadedChunks = live ? linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_loaded_chunks"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS)) : null;
        var soundWriter = live ? new ComponentWriter(symbols, "rustolia_live_feedback", 1024 * 1024) : null;
        var viewerChanges = live ? new ViewerChanges(symbols) : null;
        configFlags = live ? RustApiBridge.configFlagsHandle(symbols) : null;
        if (live) {
            chunkAt = MethodHandles.insertArguments(linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_chunk_at"),
                FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT)), 0, dimension);
            get = MethodHandles.insertArguments(linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_block_get"),
                FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT)), 0, dimension);
            set = MethodHandles.insertArguments(linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_set_block_physics"),
                FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT)), 0, dimension);
            machine = MethodHandles.insertArguments(linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_machine"),
                FunctionDescriptor.of(MemoryLayout.structLayout(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT,
                    JAVA_DOUBLE, JAVA_LONG), JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT)), 1, dimension);
        } else {
            chunkAt = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_chunk_at"),
                FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
            get = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_block_get"),
                FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
            set = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_block_set"),
                FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
            machine = null;
        }
        action = live ? null : linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_block_action"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        var key = org.bukkit.NamespacedKey.minecraft(switch (dimension) {
            case 1 -> "the_nether";
            case 2 -> "the_end";
            default -> "overworld";
        });
        var levelName = System.getenv().getOrDefault("RUSTOLIA_PLUGIN_LEVEL_NAME", "fixture");
        var properties = live ? PluginProbe.serverProperties(PluginLibraries.serverRoot()) : new java.util.Properties();
        settings.hardcore = Boolean.parseBoolean(properties.getProperty("hardcore", "false"));
        var worldType = switch (properties.getProperty("level-type", "minecraft:normal")) {
            case "minecraft:flat", "flat" -> dimension == 0 ? WorldType.FLAT : WorldType.NORMAL;
            default -> WorldType.NORMAL;
        };
        var worldName = switch (dimension) {
            case 1 -> levelName + "_nether";
            case 2 -> levelName + "_the_end";
            default -> levelName;
        };
        world = CraftHandles.world((proxy, method, args) -> switch (method.getName()) {
            case "getHandle" -> levelHandle((org.bukkit.craftbukkit.CraftWorld) proxy);
            case "isHardcore" -> live ? readSetting(0) == 1 : settings.hardcore;
            case "setHardcore" -> {
                if (live) writeSetting(0, (boolean) args[0] ? 1 : 0);
                else settings.hardcore = (boolean) args[0];
                yield null;
            }
            case "getKeepSpawnInMemory" -> settings.keepSpawnInMemory;
            case "setKeepSpawnInMemory" -> { settings.keepSpawnInMemory = (boolean) args[0]; yield null; }
            case "setAllowMonsterSpawning" -> {
                if (live) writeSetting(1, (boolean) args[0] ? 1 : 0);
                else settings.monsters = (boolean) args[0];
                yield null;
            }
            case "setSpawnFlags" -> {
                if (live) writeSetting(2, ((boolean) args[0] ? 1 : 0) | ((boolean) args[1] ? 2 : 0));
                else {
                    settings.monsters = (boolean) args[0];
                    settings.animals = (boolean) args[1];
                }
                yield null;
            }
            case "getPersistentDataContainer" -> {
                requireLive();
                yield new LivePersistentData(api, RustApiBridge.PersistentHolder.WORLD, dimension, 0, 0);
            }
            case "toString" -> "CraftWorld{key=" + key + "}";
            case "getName" -> worldName;
            case "getWorldPath", "getWorldFolder" -> {
                var worldPath = worldPath(levelName, worldName, dimension);
                yield method.getName().equals("getWorldPath") ? worldPath : worldPath.toFile();
            }
            case "getKey", "key" -> key;
            case "getEnvironment" -> dimension == 0 ? World.Environment.NORMAL
                : dimension == 1 ? World.Environment.NETHER : World.Environment.THE_END;
            case "getSeaLevel" -> dimension == 1 ? 32 : dimension == 2 ? 0 : 63;
            case "getMinHeight" -> dimension == 0 ? -64 : 0;
            case "getMaxHeight" -> dimension == 0 ? 320 : 256;
            case "getLogicalHeight" -> dimension == 0 ? 384 : dimension == 1 ? 128 : 256;
            case "canGenerateStructures" -> !live || generationProperties().get(0) != 0;
            case "hasBonusChest" -> live && generationProperties().get(1) != 0;
            case "hasStructureAt" -> hasStructureAt((Position) args[0], (Structure) args[1]);
            case "getWorldType" -> worldType;
            case "getFeatureFlags" -> featureFlags();
            case "getAllowAnimals" -> live ? readSetting(2) == 1 : !Boolean.FALSE.equals(settings.animals);
            case "getAllowMonsters" -> live ? readSetting(1) == 1 : !Boolean.FALSE.equals(settings.monsters);
            case "isAutoSave" -> !live || readSetting(3) == 1;
            case "setAutoSave" -> { writeSetting(3, (boolean) args[0] ? 1 : 0); yield null; }
            case "isVoidDamageEnabled" -> !live || readSetting(4) == 1;
            case "setVoidDamageEnabled" -> { writeSetting(4, (boolean) args[0] ? 1 : 0); yield null; }
            case "getVoidDamageAmount" -> live ? Float.intBitsToFloat((int) readSetting(5)) : 4.0F;
            case "setVoidDamageAmount" -> {
                float amount = (float) args[0];
                Preconditions.checkArgument(Float.isFinite(amount), "Void damage must be finite");
                writeSetting(5, Integer.toUnsignedLong(Float.floatToRawIntBits(amount)));
                yield null;
            }
            case "getVoidDamageMinBuildHeightOffset" -> live ? Double.longBitsToDouble(readSetting(6)) : -64.0;
            case "setVoidDamageMinBuildHeightOffset" -> {
                double offset = (double) args[0];
                Preconditions.checkArgument(Double.isFinite(offset), "Void damage offset must be finite");
                writeSetting(6, Double.doubleToLongBits(offset == 0.0 ? 0.0 : offset));
                yield null;
            }
            case "getGenerator", "getBiomeProvider" -> null;
            case "getEnderDragonBattle" -> dragonBattle();
            case "getRaid" -> raids.get((int) args[0]);
            case "getRaids" -> raids.list();
            case "locateNearestRaid" -> raids.nearest((Location) args[0], (int) args[1]);
            case "getStructures" -> generatedStructures((int) args[0], (int) args[1],
                args.length == 2 ? null : structureArgument(args[2]));
            case "save" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                if (regionizer != null) {
                    boolean flush = (boolean) args[0];
                    regionizer.computeForAllChunkRegionsUnsynchronized(region ->
                        region.getTickData().propagateSaveAllTicket(flush).whenComplete((ignored, error) -> {
                            if (error != null) Bukkit.getLogger().log(java.util.logging.Level.WARNING,
                                "Could not save region " + region.getId() + " in " + worldName, error);
                        }));
                }
                yield null;
            }
            case "sendGameEvent" -> {
                sendGameEvent((Entity) args[0], (org.bukkit.GameEvent) args[1], (Vector) args[2]);
                yield null;
            }
            case "playEffect" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                playEffect((Location) args[0], (org.bukkit.Effect) args[1], args[2],
                    method.getParameterTypes()[2] == int.class, (int) args[3]);
                yield null;
            }
            case "sendPluginMessage" -> {
                PlayerChannels.broadcast((World) proxy, (Plugin) args[0], (String) args[1], (byte[]) args[2]);
                yield null;
            }
            case "getListeningPluginChannels" -> PlayerChannels.listening((World) proxy);
            case "audiences" -> ((World) proxy).getPlayers();
            case "getChunkCount" -> ((World) proxy).getLoadedChunks().length;
            case "getEntityCount" -> ((World) proxy).getEntities().size();
            case "getTileEntityCount", "getTickableTileEntityCount" ->
                tileEntityCount(method.getName().equals("getTickableTileEntityCount"));
            case "getPlayers", "getPlayerCount", "players" -> {
                var result = new java.util.ArrayList<org.bukkit.entity.Player>();
                if (mounted != null) {
                    for (var player : org.bukkit.Bukkit.getOnlinePlayers()) {
                        if (mounted.contains(dimension, player)) result.add(player);
                    }
                }
                if (method.getName().equals("getPlayerCount")) yield result.size();
                yield result;
            }
            case "getEntity" -> {
                var uuid = (UUID) args[0];
                var entity = org.bukkit.Bukkit.getEntity(uuid);
                if (entity instanceof Player player)
                    yield mounted != null && mounted.contains(dimension, player) ? player : null;
                yield entity != null && entity.getWorld() == proxy ? entity : null;
            }
            case "getEntities" -> entityList();
            case "getLivingEntities" -> entityList().stream()
                .filter(LivingEntity.class::isInstance).map(LivingEntity.class::cast)
                .collect(java.util.stream.Collectors.toCollection(ArrayList::new));
            case "getEntitiesByClass", "getEntitiesByClasses" -> {
                Class<?>[] classes;
                if (method.getParameterTypes()[0].isArray()) {
                    classes = (Class<?>[]) args[0];
                } else {
                    Preconditions.checkArgument(args[0] != null, "cls");
                    classes = new Class<?>[] { (Class<?>) args[0] };
                }
                var result = new ArrayList<Entity>();
                for (var entity : entityList()) {
                    for (var cls : classes) {
                        if (cls.isInstance(entity)) {
                            result.add(entity);
                            break;
                        }
                    }
                }
                yield result;
            }
            case "playSound" -> {
                var origin = method.getParameterTypes()[0];
                if (!live || (origin != Location.class && origin != Entity.class)) {
                    throw new UnsupportedOperationException(method.toString());
                }
                if (method.isDefault() && args.length == 4) {
                    PlayerSounds.playWorld((World) proxy, soundWriter,
                        new Object[] {args[0], args[1], org.bukkit.SoundCategory.MASTER, args[2], args[3]});
                    yield null;
                }
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                PlayerSounds.playWorld((World) proxy, soundWriter, args);
                yield null;
            }
            case "spawnParticle" -> {
                if (!live) throw new UnsupportedOperationException(method.toString());
                ViewerEffects.spawnWorldParticle((World) proxy, viewerChanges, api, dimension, method, args);
                yield null;
            }
            case "spawnEntity", "spawn" -> spawn(method, args);
            case "createExplosion" -> {
                if (!live) throw new UnsupportedOperationException(method.toString());
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                var first = method.getParameterTypes()[0];
                boolean sourceFirst = first == Entity.class;
                double x, y, z;
                int powerIndex;
                Entity source;
                if (first == double.class) {
                    x = (double) args[0];
                    y = (double) args[1];
                    z = (double) args[2];
                    powerIndex = 3;
                } else {
                    var at = sourceFirst ? (Location) args[1] : worldLocation((Location) args[0]);
                    x = at.getX();
                    y = at.getY();
                    z = at.getZ();
                    powerIndex = sourceFirst ? 2 : 1;
                }
                source = (Entity) args[sourceFirst ? 0 : powerIndex + 3];
                float power = (float) args[powerIndex];
                if (!Double.isFinite(x) || !Double.isFinite(y) || !Double.isFinite(z)
                    || !Float.isFinite(power) || power < 0) {
                    throw new IllegalArgumentException("Explosion requires finite coordinates and finite non-negative power");
                }
                boolean fire = (boolean) args[powerIndex + 1];
                boolean blocks = (boolean) args[powerIndex + 2];
                boolean exclude = !sourceFirst || (boolean) args[5];
                Entity previous = explosionSource.get();
                int result;
                try {
                    if (source != null) explosionSource.set(source);
                    result = api.createExplosion(dimension, x, y, z, power, fire, blocks, source, exclude);
                } finally {
                    if (previous == null) explosionSource.remove();
                    else explosionSource.set(previous);
                }
                if (result == -2) throw new IllegalStateException("Explosion requires the destination region owner");
                yield result == 1;
            }
            case "strikeLightning", "strikeLightningEffect" -> {
                if (!live) throw new UnsupportedOperationException(method.toString());
                var at = worldLocation((Location) args[0]).clone();
                at.checkFinite();
                at.setYaw(0);
                at.setPitch(0);
                boolean effect = method.getName().equals("strikeLightningEffect");
                int id;
                var outer = pluginLightning.get();
                var pending = new PluginLightning(at, effect);
                pluginLightning.set(pending);
                try {
                    id = api.strikeLightning(dimension, at.getX(), at.getY(), at.getZ(), effect);
                } finally {
                    if (outer == null) pluginLightning.remove();
                    else pluginLightning.set(outer);
                }
                if (id == -2) throw new IllegalStateException("Lightning requires the destination region owner");
                if (id <= 0) throw new UnsupportedOperationException("Lightning strike is unavailable");
                var views = api.entityViews(dimension, id);
                // Canvas returns the allocated bolt even when the event cancels insertion.
                var view = views.isEmpty() ? detachedLightning(id, pending) : views.getFirst();
                yield (LightningStrike) entityHandle(view);
            }
            case "dropItem", "dropItemNaturally" -> {
                requireLive();
                yield dropItem(worldLocation((Location) args[0]).clone(), (ItemStack) args[1],
                    method.getName().equals("dropItemNaturally"), args.length > 2 ? initializer(args[2]) : null, SpawnReason.CUSTOM);
            }
            case "findLightningRod" -> findLightningRod(worldLocation((Location) args[0]));
            case "findLightningTarget" -> {
                var at = worldLocation((Location) args[0]);
                var rod = findLightningRod(at);
                if (rod != null) yield rod;
                if (!live || !isChunkLoaded(at.getBlockX() >> 4, at.getBlockZ() >> 4)) yield null;
                int y = api.highestBlockY(dimension, at.getBlockX(), at.getBlockZ());
                var target = (World) proxy;
                yield y < target.getMinHeight() ? null : new Location(target, at.getBlockX(), y, at.getBlockZ());
            }
            case "generateTree" -> generateTree(args);
            case "locateNearestBiome" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                yield locateBiome((Location) args[0], (int) args[1], (int) args[2], (int) args[3], (Biome[]) args[4]);
            }
            case "locateNearestStructure" -> locateStructure((Location) args[0], args[1],
                (int) args[2], (boolean) args[3]);
            case "locateNearestPoi" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                var target = Objects.requireNonNull((io.papermc.paper.entity.poi.PoiType) args[1], "poiType");
                var matches = locatePois((Location) args[0], target::equals, (int) args[2],
                    (io.papermc.paper.entity.poi.PoiType.Occupancy) args[3]);
                yield matches.isEmpty() ? null : matches.getFirst().location();
            }
            case "locateAllPoiInRange" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                yield locatePois((Location) args[0], poiFilter(args[1]), (int) args[2],
                    (io.papermc.paper.entity.poi.PoiType.Occupancy) args[3]);
            }
            case "spawnArrow" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                yield spawnArrow((Location) args[0], (Vector) args[1], (float) args[2], (float) args[3],
                    (Class<?>) args[4]);
            }
            case "spawnFallingBlock" -> spawnFallingBlock((Location) args[0], args);
            case "getHighestBlockYAt", "getHighestBlockAt" -> {
                if (!live) throw new UnsupportedOperationException(method.toString());
                int x, z, mapIndex;
                if (args[0] instanceof Integer blockX) {
                    x = blockX;
                    z = (int) args[1];
                    mapIndex = 2;
                } else {
                    var at = worldLocation((Location) args[0]);
                    x = at.getBlockX();
                    z = at.getBlockZ();
                    mapIndex = 1;
                }
                var heightMap = args.length > mapIndex ? (org.bukkit.HeightMap) args[mapIndex]
                    : org.bukkit.HeightMap.WORLD_SURFACE;
                Preconditions.checkArgument(heightMap != null, "HeightMap cannot be null");
                int y = api.highestBlockY(dimension, x, z, heightMap);
                if (y == RustApiBridge.HEIGHT_WRONG_OWNER) {
                    throw new IllegalStateException("Surface lookup requires the region owner");
                }
                if (y == RustApiBridge.HEIGHT_UNAVAILABLE) {
                    throw new UnsupportedOperationException("Surface lookup is unavailable");
                }
                yield method.getName().equals("getHighestBlockAt") ? block(x, y, z) : y;
            }
            case "getNearbyLivingEntities", "getNearbyEntitiesByType" ->
                CraftHandles.WORLD_DEFAULT;
            case "getNearbyEntities" -> {
                if (!live) throw new UnsupportedOperationException(method.toString());
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                BoundingBox bounds;
                Object filter;
                if (method.getParameterTypes()[0] == Location.class) {
                    var center = worldLocation((Location) args[0]);
                    double x = (double) args[1], y = (double) args[2], z = (double) args[3];
                    Preconditions.checkArgument(validRadius(x) && validRadius(y) && validRadius(z),
                        "Radii must be finite and non-negative");
                    bounds = BoundingBox.of(center, x, y, z);
                    filter = args[4];
                } else {
                    Preconditions.checkArgument(args[0] != null, "BoundingBox cannot be null");
                    bounds = (BoundingBox) args[0];
                    filter = args[1];
                }
                yield nearbyEntities(bounds, entityFilter(filter));
            }
            case "rayTraceBlocks", "rayTraceEntities", "rayTrace" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                requireLive();
                if (args.length == 1) {
                    @SuppressWarnings("unchecked")
                    var configure = (Consumer<PositionedRayTraceConfigurationBuilder>) args[0];
                    yield rayTrace(configure);
                }
                var start = (Position) args[0];
                var direction = (Vector) args[1];
                double distance = (double) args[2];
                validateRay(start, direction);
                if (method.getName().equals("rayTraceEntities")) {
                    yield rayTraceEntities(start, direction, distance, (double) args[3], entityFilter(args[4]));
                }
                boolean combined = method.getName().equals("rayTrace");
                var mode = (boolean) args[4] ? BlockCollisionMode.COLLIDER : BlockCollisionMode.OUTLINE;
                var blocks = rayTraceBlocks(start, direction, distance, (FluidCollisionMode) args[3],
                    mode, blockFilter(args[combined ? 7 : 5]));
                yield combined ? nearestRayHit(blocks, start, direction, distance, (double) args[5],
                    entityFilter(args[6])) : blocks;
            }
            case "getNearbyPlayers" -> CraftHandles.WORLD_DEFAULT;
            case "getFluidData" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                int x = (int) args[0], y = (int) args[1], z = (int) args[2];
                var target = (World) proxy;
                var state = y < target.getMinHeight() || y >= target.getMaxHeight()
                    ? Blocks.VOID_AIR.defaultBlockState() : read(x, y, z);
                yield PaperFluidData.createData(state.getFluidState());
            }
            case "getMoonPhase" -> dimension == 0
                ? MoonPhase.getPhase(Math.floorMod(Math.floorDiv(((World) proxy).getFullTime(), 24_000L), 8))
                : MoonPhase.FULL_MOON;
            case "lineOfSightExists" -> lineOfSightExists((Location) args[0], (Location) args[1]);
            case "hasCollisionsIn" -> hasCollisionsIn((BoundingBox) args[0]);
            case "vanillaBiomeProvider" -> vanillaBiomeProvider();
            case "getWorldBorder" -> {
                if (border == null) throw new UnsupportedOperationException(method.toString());
                yield border;
            }
            case "getCoordinateScale" -> dimension == 1 ? 8.0 : 1.0;
            case "isFixedTime" -> dimension != 0;
            case "hasCeiling", "isPiglinSafe", "isRespawnAnchorWorks", "isUltraWarm" -> dimension == 1;
            case "hasSkyLight", "hasRaids" -> dimension != 1;
            case "isNatural" -> {
                // The Overworld's creaking and eyeblossom tracks overlap
                // during this interval. Other dimensions disable portal spawns.
                long ticks = dimension == 0 ? ((World) proxy).getTime() : 0;
                yield ticks >= 12600 && ticks < 23401;
            }
            case "isBedWorks" -> dimension == 0 && !((World) proxy).isDayTime();
            case "getInfiniburn" -> {
                var tag = switch (dimension) {
                    case 1 -> net.minecraft.tags.BlockTags.INFINIBURN_NETHER;
                    case 2 -> net.minecraft.tags.BlockTags.INFINIBURN_END;
                    default -> net.minecraft.tags.BlockTags.INFINIBURN_OVERWORLD;
                };
                var result = new java.util.HashSet<org.bukkit.Material>();
                for (var holder : CraftRegistry.getMinecraftRegistry(Registries.BLOCK).getOrThrow(tag)) {
                    result.add(org.bukkit.craftbukkit.block.CraftBlockType.minecraftToBukkit(holder.value()));
                }
                yield result;
            }
            case "isDayTime", "hasStorm", "isThundering", "isClearWeather",
                 "getWeatherDuration", "getThunderDuration", "getClearWeatherDuration",
                 "setStorm", "setThundering", "setWeatherDuration", "setThunderDuration", "setClearWeatherDuration" -> {
                if (!live) {
                    switch (method.getName()) {
                        case "isDayTime" -> {
                            long time = Math.floorMod(((World) proxy).getTime(), 24_000L);
                            yield time < 12_000L;
                        }
                        case "hasStorm", "isThundering" -> { yield false; }
                        case "isClearWeather" -> { yield true; }
                        case "getWeatherDuration", "getThunderDuration", "getClearWeatherDuration" -> { yield 0; }
                    }
                }
                if (mounted == null) throw new UnsupportedOperationException(method.toString());
                yield mounted.metadata.weather((World) proxy, dimension, method.getName(), args);
            }
            case "setMonsterSpawnLimit", "setAnimalSpawnLimit", "setWaterAnimalSpawnLimit", "setWaterAmbientSpawnLimit",
                 "setWaterUndergroundCreatureSpawnLimit", "setAmbientSpawnLimit", "setTicksPerMonsterSpawns",
                 "setTicksPerAnimalSpawns", "setTicksPerWaterSpawns", "setTicksPerWaterAmbientSpawns",
                 "setTicksPerWaterUndergroundCreatureSpawns", "setTicksPerAmbientSpawns" -> CraftHandles.WORLD_DEFAULT;
            case "getSpawnLimit", "getTicksPerSpawns", "setSpawnLimit", "setTicksPerSpawns" -> {
                if (limits != null) yield limits.invoke(dimension, method.getName(), args);
                yield settings.spawn(method.getName(), (SpawnCategory) args[0], args.length == 2 ? (int) args[1] : 0);
            }
            case "getViewDistance", "getNoTickViewDistance", "getSendViewDistance",
                 "setViewDistance", "setNoTickViewDistance", "setSendViewDistance",
                 "getSimulationDistance", "setSimulationDistance" -> {
                if (distances == null) throw new UnsupportedOperationException(method.toString());
                yield distances.invoke(dimension, method.getName(), args);
            }
            case "getGameRules", "getGameRuleValue", "getGameRuleDefault", "isGameRule",
                 "setGameRule", "setGameRuleValue", "getPVP", "setPVP", "getDifficulty", "setDifficulty" -> {
                if (!live && rules == null) {
                    if (method.getName().equals("getDifficulty")) yield fixtureDifficulty;
                    if (method.getName().equals("setDifficulty")) {
                        fixtureDifficulty((org.bukkit.Difficulty) args[0]);
                        yield null;
                    }
                }
                if (rules == null) throw new UnsupportedOperationException(method.toString());
                yield rules.invoke(this, dimension, method, args);
            }
            case "getTime", "getFullTime", "getDefaultClock", "setTime", "setFullTime", "getGameTime",
                 "isClockPaused", "setClockPaused", "getClockRate", "setClockRate",
                 "getSpawnLocation", "setSpawnLocation", "getSeed", "getUID" -> {
                if (!live) {
                    switch (method.getName()) {
                        case "getTime", "getFullTime", "getGameTime" -> { yield Objects.requireNonNullElse(clock.get(), 0L); }
                        case "getSeed" -> { yield 0L; }
                        case "getSpawnLocation" -> { yield new Location((World) proxy, 0, 0, 0); }
                    }
                }
                var snapshot = skipping.get();
                if (snapshot != null && (args == null || snapshot.clock().equals(args[0]))) {
                    if (method.getName().equals("getDefaultClock")) yield snapshot.clock();
                    if (method.getName().equals("getTime")) yield Math.floorMod(snapshot.current(), 24_000L);
                    if (method.getName().equals("getFullTime")) yield snapshot.current();
                }
                if (mounted == null) throw new UnsupportedOperationException(method.toString());
                yield mounted.metadata.call((World) proxy, dimension, method.getName(), args);
            }
            case "addPluginChunkTicket" -> addPluginChunkTicket((int) args[0], (int) args[1], (Plugin) args[2]);
            case "removePluginChunkTicket" -> {
                var plugin = Preconditions.checkNotNull((Plugin) args[2], "null plugin");
                if (!live) throw new UnsupportedOperationException(method.toString());
                int id = mounted.ticketId(plugin, false);
                yield id != 0 && api.chunkTicket(dimension, (int) args[0], (int) args[1],
                    RustApiBridge.ChunkTicketOperation.REMOVE, id);
            }
            case "removePluginChunkTickets" -> {
                var plugin = Preconditions.checkNotNull((Plugin) args[0], "null plugin");
                if (live) {
                    synchronized (mounted) {
                        int id = mounted.ticketId(plugin, false);
                        if (id != 0) api.chunkTicket(dimension, 0, 0, RustApiBridge.ChunkTicketOperation.REMOVE_ALL, id);
                    }
                }
                ticketCleanups.incrementAndGet();
                yield null;
            }
            case "getPluginChunkTickets" -> {
                if (!live) throw new UnsupportedOperationException(method.toString());
                if (args != null && args.length == 2) yield pluginChunkTickets((int) args[0], (int) args[1]);
                Map<Plugin, Collection<Chunk>> tickets = new HashMap<>();
                for (var row : api.chunkTicketRows(dimension, 0, 0, RustApiBridge.ChunkTicketRows.ALL_PLUGINS)) {
                    tickets.computeIfAbsent(mounted.ticketOwner(row.plugin()), ignored -> new ArrayList<>())
                        .add(chunkView(row.x(), row.z()));
                }
                tickets.replaceAll((plugin, chunks) -> List.copyOf(chunks));
                yield Map.copyOf(tickets);
            }
            case "isChunkForceLoaded" -> isChunkForceLoaded((int) args[0], (int) args[1]);
            case "setChunkForceLoaded" -> {
                setChunkForceLoaded((int) args[0], (int) args[1], (boolean) args[2]);
                yield null;
            }
            case "getForceLoadedChunks" -> {
                requireLive();
                MountedWorlds.requireGlobal("Cannot read force-loaded chunks off global region");
                Set<Chunk> chunks = new HashSet<>();
                for (var row : api.chunkTicketRows(dimension, 0, 0, RustApiBridge.ChunkTicketRows.FORCE_LOADED)) {
                    chunks.add(chunkView(row.x(), row.z()));
                }
                yield Set.copyOf(chunks);
            }
            case "getRegionizer" -> {
                if (regionizer == null) throw new UnsupportedOperationException(method.toString());
                yield regionizer;
            }
            case "getChunkAt" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                if (args.length == 1) {
                    Preconditions.checkArgument(args[0] instanceof Block, "null block");
                    var at = (Block) args[0];
                    yield chunk(at.getX() >> 4, at.getZ() >> 4);
                }
                int x = (int) args[0], z = (int) args[1];
                yield args.length == 3 && !(boolean) args[2] ? chunkView(x, z) : chunk(x, z);
            }
            // The Canvas defaults decode block keys with Block's static coordinate methods.
            case "isPositionLoaded", "getBlockAtKey", "getLocationAtKey" -> CraftHandles.WORLD_DEFAULT;
            case "getPlayersSeeingChunk" -> {
                if (args.length == 2) yield playersSeeingChunk((int) args[0], (int) args[1]);
                Preconditions.checkArgument(args[0] != null, "chunk cannot be null");
                var chunk = (Chunk) args[0];
                yield playersSeeingChunk(chunk.getX(), chunk.getZ());
            }
            case "loadChunk" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                if (args.length == 1) {
                    Preconditions.checkArgument(args[0] != null, "null chunk");
                    var chunk = (Chunk) args[0];
                    loadChunk(chunk.getX(), chunk.getZ(), true);
                    yield null;
                }
                yield loadChunk((int) args[0], (int) args[1], (boolean) args[2]);
            }
            case "getChunksAtAsync" -> {
                loadChunksAsync((int) args[0], (int) args[1], (int) args[2], (int) args[3],
                    (boolean) args[4], Objects.requireNonNull((Runnable) args[5], "callback"));
                yield null;
            }
            case "getChunkGenerationState", "getChunkGenerationStateAsync" -> {
                int x = (int) args[0], z = (int) args[1];
                boolean async = method.getName().endsWith("Async");
                var target = (World) proxy;
                boolean loaded = target.isChunkLoaded(x, z);
                if (loaded || !live) {
                    var state = loaded ? ChunkGenerationState.GENERATED
                        : ChunkGenerationState.NOT_GENERATED;
                    yield async ? CompletableFuture.completedFuture(state) : state;
                }
                var handle = ((org.bukkit.craftbukkit.CraftWorld) proxy).getHandle();
                if (async) {
                    yield io.papermc.paper.FeatureHooks.getChunkGenerationStateAsync(handle, x, z)
                        .thenApply(state -> residentGenerationState(x, z, state));
                }
                yield residentGenerationState(x, z, io.papermc.paper.FeatureHooks.getChunkGenerationState(handle, x, z));
            }
            case "getEmptyChunkSnapshot" ->
                emptyChunkSnapshot((int) args[0], (int) args[1], (boolean) args[2] || (boolean) args[3]);
            case "getIntersectingChunks" -> {
                var box = (BoundingBox) args[0];
                var result = new ArrayList<Chunk>();
                int maxX = NumberConversions.floor(box.getMaxX()) >> 4;
                int maxZ = NumberConversions.floor(box.getMaxZ()) >> 4;
                for (int x = NumberConversions.floor(box.getMinX()) >> 4; x <= maxX; x++) {
                    for (int z = NumberConversions.floor(box.getMinZ()) >> 4; z <= maxZ; z++) {
                        result.add(chunkView(x, z));
                    }
                }
                yield result;
            }
            case "getChunkAtAsync", "getChunkAtAsyncUrgently" -> {
                requireLive();
                // All Paper overloads delegate to either the future or consumer entry point.
                if (method.getReturnType() == CompletableFuture.class && args.length == 4
                        && method.getParameterTypes()[0] == int.class) {
                    var future = new CompletableFuture<Chunk>();
                    requestChunk((int) args[0], (int) args[1], (boolean) args[2], (boolean) args[3],
                        future::complete);
                    yield future;
                }
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                int x = (int) args[0], z = (int) args[1];
                boolean generate = (boolean) args[2], urgent = (boolean) args[3];
                @SuppressWarnings("unchecked")
                var callback = (java.util.function.Consumer<? super Chunk>) args[4];
                Preconditions.checkArgument(callback != null, "callback cannot be null");
                requestChunk(x, z, generate, urgent, callback);
                yield null;
            }
            case "isChunkGenerated" -> {
                yield live ? api.worldChunkGenerated(dimension, (int) args[0], (int) args[1])
                    : isChunkLoaded((int) args[0], (int) args[1]);
            }
            case "getLoadedChunks" -> {
                if (!live) {
                    // The native test fixture has three columns and grants access per owner.
                    var chunks = new ArrayList<Chunk>(3);
                    for (int x : new int[] {0, 7, 96}) {
                        if (isChunkLoaded(x, 0)) chunks.add(chunkView(x, 0));
                    }
                    yield chunks.toArray(Chunk[]::new);
                }
                var positions = LiveHost.readWords(loadedChunks, dimension);
                var chunks = new Chunk[positions.length];
                for (int i = 0; i < positions.length; ++i) {
                    chunks[i] = chunkView((int) (positions[i] >> 32), (int) positions[i]);
                }
                yield chunks;
            }
            case "isChunkInUse" -> !playersSeeingChunk((int) args[0], (int) args[1]).isEmpty();
            case "refreshChunk" -> live
                ? api.worldChunkSync(dimension, (int) args[0], (int) args[1], RustApiBridge.SyncChunk.REFRESH)
                : isChunkLoaded((int) args[0], (int) args[1]);
            case "regenerateChunk" -> false;
            case "unloadChunk", "unloadChunkRequest" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                requireLive();
                var operation = method.getName().equals("unloadChunkRequest")
                    ? RustApiBridge.SyncChunk.UNLOAD_REQUEST
                    : (boolean) args[2] ? RustApiBridge.SyncChunk.UNLOAD_SAVE : RustApiBridge.SyncChunk.UNLOAD_DISCARD;
                yield api.worldChunkSync(dimension, (int) args[0], (int) args[1], operation);
            }
            case "isChunkLoaded" -> {
                if (args.length == 2) yield isChunkLoaded((int) args[0], (int) args[1]);
                var chunk = (Chunk) args[0];
                Preconditions.checkArgument(chunk != null, "null chunk");
                yield chunk.getWorld() == proxy && isChunkLoaded(chunk.getX(), chunk.getZ());
            }
            case "getBiome" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                yield biome((int) args[0], (int) args[1], (int) args[2]);
            }
            case "getTemperature", "getHumidity" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                var biome = biomeHolder((int) args[0], (int) args[1], (int) args[2]).value();
                yield (double) (method.getName().equals("getTemperature")
                    ? biome.getBaseTemperature() : biome.climateSettings.downfall());
            }
            case "setBiome" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                int id = biomeId((Biome) args[args.length - 1]);
                int x = (int) args[0];
                if (args.length == 3) {
                    int z = (int) args[1];
                    var target = (World) proxy;
                    for (int y = target.getMinHeight(); y < target.getMaxHeight(); y += 4) {
                        api.biome(dimension, x, y, z, id);
                    }
                } else {
                    api.biome(dimension, x, (int) args[1], (int) args[2], id);
                }
                yield null;
            }
            case "getBlockData" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                yield read((int) args[0], (int) args[1], (int) args[2]).asBlockData();
            }
            case "getBlockAt" -> {
                if (args.length == 1 && args[0] instanceof org.bukkit.Location at) {
                    yield block(at.getBlockX(), at.getBlockY(), at.getBlockZ());
                }
                if (args.length != 3) throw new UnsupportedOperationException(method.toString());
                yield block((int) args[0], (int) args[1], (int) args[2]);
            }
            default -> {
                // Bukkit's legacy per-category aliases delegate to the two
                // typed accessors above, including the world setters.
                if (method.isDefault() && (method.getName().endsWith("SpawnLimit")
                    || method.getName().endsWith("Spawns")
                        && (method.getName().startsWith("getTicksPer") || method.getName().startsWith("setTicksPer"))))
                    yield CraftHandles.WORLD_DEFAULT;
                throw new UnsupportedOperationException(method.toString());
            }
        });
        if (live) LIVE_LEVELS.put(world, new WeakReference<>(this));
    }

    private Location findLightningRod(Location at) throws Throwable {
        if (!live) return null;
        int radius = 128;
        at.checkFinite();
        int centerX = at.getBlockX(), centerZ = at.getBlockZ();
        if (Math.abs((long) centerX) >= 30_000_000 || Math.abs((long) centerZ) >= 30_000_000) return null;
        double bestDistance = radius * radius;
        Location nearest = null;
        for (int cx = (centerX - radius) >> 4; cx <= (centerX + radius) >> 4; cx++) {
            for (int cz = (centerZ - radius) >> 4; cz <= (centerZ + radius) >> 4; cz++) {
                if (!isChunkLoaded(cx, cz) || !Bukkit.isOwnedByCurrentRegion(world, cx, cz)) continue;
                for (int x = cx << 4; x < (cx << 4) + 16; x++) {
                    for (int z = cz << 4; z < (cz << 4) + 16; z++) {
                        double dx = x - at.getX(), dz = z - at.getZ();
                        double horizontalDistance = dx * dx + dz * dz;
                        if (horizontalDistance > bestDistance) continue;
                        int y = api.highestBlockY(dimension, x, z);
                        if (y < world.getMinHeight()) continue;
                        double dy = y - at.getY();
                        double distance = horizontalDistance + dy * dy;
                        if (distance > bestDistance) continue;
                        int id = rawStateIdAt(x, y, z);
                        if (id >= 0 && net.minecraft.world.level.block.Block.stateById(id).getBlock()
                                instanceof net.minecraft.world.level.block.LightningRodBlock) {
                            bestDistance = distance;
                            nearest = new Location(world, x, y, z);
                        }
                    }
                }
            }
        }
        return nearest;
    }

    private static byte[] playerSpawnRequest(Player player, boolean flag, byte[] payload) {
        return java.nio.ByteBuffer.allocate(5 + payload.length).putInt(player.getEntityId())
            .put((byte) (flag ? 1 : 0)).put(payload).array();
    }

    Item dropFromPlayer(Player player, ItemStack stack, boolean random, boolean fromInventory,
            Consumer<Entity> initialize) {
        var at = player.getEyeLocation().subtract(0, 0.3F, 0);
        checkSpawnOwner(at);
        var spawn = new PendingSpawn(EntityType.ITEM, at, SpawnReason.CUSTOM);
        spawn.playerDrop = player;
        spawn.callPlayerDrop = fromInventory;
        spawn.pickupDelay = 40;
        var payload = PlayerInventoryView.stackPayload(CraftItemStack.asNMSCopy(stack));
        var result = (Item) spawn.initializeNative(3, playerSpawnRequest(player, random, payload), initialize);
        return spawn.playerDropCancelled ? null : result;
    }

    Projectile launchFromPlayer(Player player, Class<?> projectile, Vector velocity, Consumer<Entity> initialize) {
        Preconditions.checkArgument(projectile != null, "Projectile class is required");
        var type = projectileType(projectile);
        if (type == EntityType.FIREWORK_ROCKET)
            return playerFirework(player, ItemStack.empty(), false, velocity, initialize);
        var at = player.getEyeLocation();
        float speed = switch (type) {
            case ARROW, SPECTRAL_ARROW -> 3.0F;
            case TRIDENT -> 2.5F;
            case SPLASH_POTION, LINGERING_POTION -> 0.5F;
            case EXPERIENCE_BOTTLE -> 0.7F;
            case FIREBALL, SMALL_FIREBALL, WITHER_SKULL, DRAGON_FIREBALL -> 0.1F;
            default -> 1.5F;
        };
        boolean thrown = switch (type) {
            case ARROW, SPECTRAL_ARROW, TRIDENT, SNOWBALL, EGG, ENDER_PEARL,
                 SPLASH_POTION, LINGERING_POTION, EXPERIENCE_BOTTLE -> true;
            default -> false;
        };
        if (thrown) at.subtract(0, 0.1F, 0);
        checkSpawnOwner(at);
        var spawn = new PendingSpawn(type, at, SpawnReason.DEFAULT, projectile == TippedArrow.class ? TippedArrow.class : type.getEntityClass());
        spawn.shooter = player;
        var motion = velocity != null ? velocity.clone()
            : type == EntityType.FISHING_BOBBER ? null : type == EntityType.SHULKER_BULLET ? new Vector()
            : projectileMotion(player, at, type, speed);
        if (motion != null) motion.checkFinite();
        String name = projectile == TippedArrow.class ? "minecraft:tipped_arrow" : type.getKey().toString();
        var payload = name.getBytes(java.nio.charset.StandardCharsets.UTF_8);
        return (Projectile) spawn.initializeNative(4, playerSpawnRequest(player, false, payload), entity -> {
            if (motion != null) entity.setVelocity(motion);
            if (initialize != null) initialize.accept(entity);
        });
    }

    private static EntityType projectileType(Class<?> type) {
        if (type == AbstractArrow.class || type == TippedArrow.class) return EntityType.ARROW;
        if (type == org.bukkit.entity.ThrownPotion.class) return EntityType.SPLASH_POTION;
        if (type == org.bukkit.entity.Fireball.class) return EntityType.FIREBALL;
        if (type == org.bukkit.entity.AbstractWindCharge.class) return EntityType.WIND_CHARGE;
        for (var candidate : EntityType.values()) {
            if (candidate.getEntityClass() != type) continue;
            switch (candidate) {
                case ARROW, SPECTRAL_ARROW, TRIDENT, SNOWBALL, EGG, ENDER_PEARL, SPLASH_POTION,
                     LINGERING_POTION, EXPERIENCE_BOTTLE, FIREBALL, SMALL_FIREBALL, WITHER_SKULL,
                     DRAGON_FIREBALL, LLAMA_SPIT, WIND_CHARGE, BREEZE_WIND_CHARGE, FIREWORK_ROCKET,
                     FISHING_BOBBER, SHULKER_BULLET -> {
                    return candidate;
                }
                default -> { }
            }
        }
        throw new IllegalArgumentException("Unsupported projectile class " + type.getName());
    }

    private static Vector projectileMotion(Player player, Location at, EntityType type, float speed) {
        var aim = at.getDirection();
        if (type == EntityType.FIREBALL || type == EntityType.SMALL_FIREBALL
                || type == EntityType.WITHER_SKULL || type == EntityType.DRAGON_FIREBALL)
            return aim.multiply(speed);
        if (type == EntityType.SPLASH_POTION || type == EntityType.LINGERING_POTION
                || type == EntityType.EXPERIENCE_BOTTLE) {
            aim.setY(-Math.sin(Math.toRadians(at.getPitch() - 20)));
            aim.normalize();
        }
        var random = java.util.concurrent.ThreadLocalRandom.current();
        var spread = new Vector(random.nextDouble() - random.nextDouble(),
            random.nextDouble() - random.nextDouble(), random.nextDouble() - random.nextDouble());
        var motion = aim.add(spread.multiply(type == EntityType.LLAMA_SPIT ? 0.172275 : 0.0172275))
            .multiply(speed);
        if (type != EntityType.LLAMA_SPIT && type != EntityType.FIREWORK_ROCKET) {
            var inherited = player.getVelocity();
            if (player.isOnGround()) inherited.setY(0);
            motion.add(inherited);
        }
        return motion;
    }

    Firework playerFirework(Player player, ItemStack booster, boolean attached, Vector velocity,
            Consumer<Entity> initialize) {
        Preconditions.checkArgument(booster != null, "boosterItem cannot be null");
        var at = attached ? player.getLocation() : player.getEyeLocation().subtract(0, 0.15F, 0);
        checkSpawnOwner(at);
        var stack = new ItemStack(Material.FIREWORK_ROCKET);
        if (!booster.isEmpty()) {
            stack.copyDataFrom(booster, type -> type == io.papermc.paper.datacomponent.DataComponentTypes.FIREWORKS);
            if (booster.getType() == Material.FIREWORK_ROCKET) stack = booster.clone();
        }
        var spawn = new PendingSpawn(EntityType.FIREWORK_ROCKET, at, attached ? SpawnReason.CUSTOM : SpawnReason.DEFAULT);
        spawn.shooter = player;
        spawn.attached = attached;
        spawn.stack = stack.asOne();
        var payload = PlayerInventoryView.stackPayload(CraftItemStack.asNMSCopy(spawn.stack));
        var rocket = (Firework) spawn.initializeNative(5, playerSpawnRequest(player, attached, payload), entity -> {
            if (velocity != null) entity.setVelocity(velocity);
            else if (!attached) entity.setVelocity(projectileMotion(player, at, EntityType.FIREWORK_ROCKET, 1.6F));
            if (initialize != null) initialize.accept(entity);
        });
        return attached && !rocket.isValid() ? null : rocket;
    }

    private AbstractArrow spawnArrow(Location location, Vector direction, float speed, float spread, Class<?> type) {
        Preconditions.checkArgument(direction != null && type != null, "Direction and arrow class are required");
        direction.checkFinite();
        Preconditions.checkArgument(Float.isFinite(speed) && Float.isFinite(spread), "Invalid speed or spread");
        var at = worldLocation(location).clone();
        if (direction.lengthSquared() > 0) at.setDirection(direction);
        EntityType entityType;
        if (type == Arrow.class) entityType = EntityType.ARROW;
        else if (type == SpectralArrow.class) entityType = EntityType.SPECTRAL_ARROW;
        else if (type == Trident.class) entityType = EntityType.TRIDENT;
        else throw new IllegalArgumentException("Unsupported arrow class " + type.getName());
        checkSpawnOwner(at);
        var motion = direction.isZero() ? new Vector() : direction.clone().normalize();
        var random = java.util.concurrent.ThreadLocalRandom.current();
        double noise = 0.0172275 * spread;
        motion.add(new Vector(random.nextDouble() - random.nextDouble(), random.nextDouble() - random.nextDouble(),
            random.nextDouble() - random.nextDouble()).multiply(noise)).multiply(speed);
        var spawn = new PendingSpawn(entityType, at, SpawnReason.CUSTOM);
        return (AbstractArrow) spawn.initializeNative(1, entityType.getKey().toString()
            .getBytes(java.nio.charset.StandardCharsets.UTF_8), arrow -> arrow.setVelocity(motion));
    }

    @SuppressWarnings("removal")
    private FallingBlock spawnFallingBlock(Location location, Object[] args) {
        var at = worldLocation(location);
        BlockData data;
        if (args.length == 3) data = CraftMagicNumbers.getBlock((Material) args[1], (byte) args[2]).asBlockData();
        else if (args[1] instanceof org.bukkit.material.MaterialData legacy) {
            data = CraftMagicNumbers.getBlock(legacy).asBlockData();
        } else data = (BlockData) args[1];
        Preconditions.checkArgument(data != null && data.getMaterial().isBlock() && !data.getMaterial().isAir(),
            "A non-air block is required");
        // Native generic spawning creates a sand falling block and accepts no block state.
        if (data.getMaterial() != Material.SAND) {
            throw new IllegalStateException("The native falling-block spawn currently supports sand");
        }
        return (FallingBlock) world.spawnEntity(at, EntityType.FALLING_BLOCK);
    }

    private ByteBuffer generationProperties() {
        return api.worldOperation(dimension, RustApiBridge.WorldOperation.GENERATION_PROPERTIES,
            0, 0, 0, 0, new byte[0]).rows();
    }

    private Set<FeatureFlag> featureFlags() {
        if (!live) return Set.of(FeatureFlag.VANILLA);
        var data = generationProperties().position(2);
        var result = new HashSet<FeatureFlag>();
        StandardCharsets.UTF_8.decode(data).toString().lines().forEach(key -> {
            var flag = FeatureFlag.ALL_FLAGS.value(net.kyori.adventure.key.Key.key(key));
            if (flag != null) result.add(flag);
        });
        return Set.copyOf(result);
    }

    private BiomeProvider vanillaBiomeProvider() {
        if (!live) {
            var biome = CraftBiome.minecraftHolderToBukkit(defaultBiome());
            return new BiomeProvider() {
                @Override public Biome getBiome(WorldInfo info, int x, int y, int z) { return biome; }
                @Override public List<Biome> getBiomes(WorldInfo info) { return List.of(biome); }
            };
        }
        return new BiomeProvider() {
            @Override public Biome getBiome(WorldInfo info, int x, int y, int z) {
                return sourceBiomes(x, y, z, true).getFirst();
            }

            @Override public List<Biome> getBiomes(WorldInfo info) {
                return sourceBiomes(0, 0, 0, false);
            }
        };
    }

    private List<Biome> sourceBiomes(int x, int y, int z, boolean sample) {
        var data = api.worldOperation(dimension, RustApiBridge.WorldOperation.SOURCE_BIOMES,
            x, y, z, sample ? 1 : 0, new byte[0]).rows();
        return StandardCharsets.UTF_8.decode(data).toString().lines()
            .map(key -> org.bukkit.Registry.BIOME.getOrThrow(org.bukkit.NamespacedKey.fromString(key)))
            .toList();
    }

    private static Tag readWorldTag(ByteBuffer data) {
        try (var input = new DataInputStream(new ByteArrayInputStream(data.array(), 0, data.limit()))) {
            return NbtIo.readAnyTag(input, NbtAccounter.create(32L * 1024 * 1024));
        } catch (IOException error) {
            throw new IllegalStateException("Could not read native world data", error);
        }
    }

    private static final CraftPersistentDataTypeRegistry STRUCTURE_DATA_TYPES = new CraftPersistentDataTypeRegistry();

    private record StructureSnapshot(Structure type, BoundingBox bounds, List<StructurePiece> pieces,
                                     PersistentDataContainer data) implements GeneratedStructure {
        @Override public Structure getStructure() { return type; }
        @Override public BoundingBox getBoundingBox() { return bounds.clone(); }
        @Override public List<StructurePiece> getPieces() { return pieces; }
        @Override public PersistentDataContainer getPersistentDataContainer() { return data; }
    }

    private static Structure structureArgument(Object value) {
        Preconditions.checkArgument(value instanceof Structure, "Structure cannot be null");
        return (Structure) value;
    }

    private List<GeneratedStructure> generatedStructures(int x, int z, Structure filter) {
        if (!live) return List.of();
        byte[] key = filter == null ? new byte[0]
            : org.bukkit.Registry.STRUCTURE.getKeyOrThrow(filter).toString().getBytes(StandardCharsets.UTF_8);
        var data = api.worldOperation(dimension, RustApiBridge.WorldOperation.GENERATED_STRUCTURES, x, 0, z, 0, key).rows();
        var starts = (ListTag) readWorldTag(data);
        var result = new ArrayList<GeneratedStructure>(starts.size());
        for (Tag entry : starts) {
            var start = (CompoundTag) entry;
            var type = org.bukkit.Registry.STRUCTURE.get(org.bukkit.NamespacedKey.fromString(start.getStringOr("id", "")));
            if (type == null) continue;
            var pieces = new ArrayList<StructurePiece>();
            BoundingBox bounds = null;
            for (Tag piece : start.getListOrEmpty("pieces")) {
                int[] bb = ((IntArrayTag) piece).getAsIntArray();
                var box = new BoundingBox(bb[0], bb[1], bb[2], bb[3], bb[4], bb[5]);
                pieces.add(box::clone);
                bounds = bounds == null ? box.clone() : bounds.union(box);
            }
            if (bounds == null) continue;
            var adjusted = CraftStructure.bukkitToMinecraft(type).adjustBoundingBox(
                new net.minecraft.world.level.levelgen.structure.BoundingBox(
                    (int) bounds.getMinX(), (int) bounds.getMinY(), (int) bounds.getMinZ(),
                    (int) bounds.getMaxX(), (int) bounds.getMaxY(), (int) bounds.getMaxZ()));
            var persistent = new CraftPersistentDataContainer(STRUCTURE_DATA_TYPES);
            persistent.putAll(start.getCompoundOrEmpty("StructureBukkitValues"));
            result.add(new StructureSnapshot(type, new BoundingBox(adjusted.minX(), adjusted.minY(), adjusted.minZ(),
                adjusted.maxX(), adjusted.maxY(), adjusted.maxZ()), List.copyOf(pieces), persistent));
        }
        return result;
    }

    private boolean hasStructureAt(Position at, Structure structure) {
        Preconditions.checkArgument(at != null && at.isFinite(), "Position must be finite");
        int x = at.blockX(), y = at.blockY(), z = at.blockZ();
        for (var start : generatedStructures(x >> 4, z >> 4, structureArgument(structure))) {
            for (var piece : start.getPieces()) {
                var box = piece.getBoundingBox();
                // Structure piece bounds include both end blocks.
                if (x >= box.getMinX() && x <= box.getMaxX() && y >= box.getMinY() && y <= box.getMaxY()
                    && z >= box.getMinZ() && z <= box.getMaxZ()) return true;
            }
        }
        return false;
    }

    private DragonBattle dragonBattle() {
        if (!live || dimension != 2 || battleState() == null) return null;
        synchronized (this) {
            if (dragonBattle == null) dragonBattle = new DragonBattleView();
            return dragonBattle;
        }
    }

    private CompoundTag battleState() {
        var data = api.worldOperation(dimension, RustApiBridge.WorldOperation.DRAGON_BATTLE,
            0, 0, 0, 0, new byte[0]);
        return data.success() ? (CompoundTag) readWorldTag(data.rows()) : null;
    }

    private final class DragonBattleView implements DragonBattle {
        private final BossBar bar = new org.bukkit.craftbukkit.boss.CraftBossBar(
            "Ender Dragon", BarColor.PINK, BarStyle.SOLID);

        private CompoundTag state() {
            var state = battleState();
            if (state == null) throw new IllegalStateException("Dragon battle is unavailable");
            return state;
        }

        private Entity battleEntity(int id) {
            var entry = id == 0 ? List.<RustApiBridge.EntityView>of() : api.entityViews(dimension, id);
            return entry.isEmpty() ? null : entityHandle(entry.getFirst());
        }

        @Override public EnderDragon getEnderDragon() {
            return (EnderDragon) battleEntity(state().getIntOr("dragon", 0));
        }

        @Override public BossBar getBossBar() {
            var state = state();
            bar.setVisible(state.getIntOr("dragon", 0) != 0);
            bar.setProgress(Math.clamp(state.getFloatOr("health", 0) / 200.0, 0, 1));
            return bar;
        }

        @Override public Location getEndPortalLocation() {
            return state().getIntArray("portal").map(pos -> new Location(world, pos[0], pos[1], pos[2])).orElse(null);
        }

        @Override public boolean hasBeenPreviouslyKilled() {
            return state().getBooleanOr("previously_killed", false);
        }

        @Override public RespawnPhase getRespawnPhase() {
            return RespawnPhase.valueOf(state().getStringOr("stage", "none").toUpperCase(java.util.Locale.ROOT));
        }

        @Override public int getGatewayCount() { return state().getIntOr("gateway_count", 0); }

        private List<EnderCrystal> crystals(String key) {
            return Arrays.stream(state().getIntArray(key).orElseGet(() -> new int[0]))
                .mapToObj(this::battleEntity).filter(EnderCrystal.class::isInstance).map(EnderCrystal.class::cast).toList();
        }

        @Override public List<EnderCrystal> getRespawnCrystals() { return crystals("respawning"); }
        @Override public List<EnderCrystal> getHealingCrystals() { return crystals("healing"); }

        @Override public boolean generateEndPortal(boolean portals) { throw new UnsupportedOperationException(); }
        @Override public void setPreviouslyKilled(boolean killed) { throw new UnsupportedOperationException(); }
        @Override public void initiateRespawn() { throw new UnsupportedOperationException(); }
        @Override public boolean initiateRespawn(Collection<EnderCrystal> crystals) { throw new UnsupportedOperationException(); }
        @Override public boolean setRespawnPhase(RespawnPhase phase) { throw new UnsupportedOperationException(); }
        @Override public void resetCrystals() { throw new UnsupportedOperationException(); }
        @Override public boolean spawnNewGateway() { throw new UnsupportedOperationException(); }
        @Override public void spawnNewGateway(Position position) { throw new UnsupportedOperationException(); }
    }

    private Biome biome(int x, int y, int z) {
        return CraftBiome.minecraftHolderToBukkit(biomeHolder(x, y, z));
    }

    Holder<net.minecraft.world.level.biome.Biome> biomeHolder(int x, int y, int z) {
        if (!live) return defaultBiome();
        int id = api.biome(dimension, x, y, z, -1);
        var registry = CraftRegistry.getMinecraftRegistry(Registries.BIOME);
        return registry.get(id).orElseThrow();
    }

    private Holder.Reference<net.minecraft.world.level.biome.Biome> defaultBiome() {
        return CraftRegistry.getMinecraftRegistry(Registries.BIOME).getOrThrow(switch (dimension) {
            case 1 -> net.minecraft.world.level.biome.Biomes.NETHER_WASTES;
            case 2 -> net.minecraft.world.level.biome.Biomes.THE_END;
            default -> net.minecraft.world.level.biome.Biomes.PLAINS;
        });
    }

    private int biomeId(Biome biome) {
        if (!live) throw new UnsupportedOperationException("Biomes require a live world");
        Preconditions.checkArgument(biome instanceof CraftBiome, "Cannot set the biome to %s", biome);
        var holder = CraftBiome.bukkitToMinecraftHolder(biome);
        var key = holder == null ? null : holder.unwrapKey().orElse(null);
        Preconditions.checkArgument(key != null, "Cannot set the biome to %s", biome);
        int id = api.registryId("minecraft:worldgen/biome", key.identifier().toString());
        Preconditions.checkArgument(id >= 0, "Cannot set the biome to %s", biome);
        return id;
    }

    private void playEffect(Location at, org.bukkit.Effect effect, Object value, boolean raw, int radius) {
        Preconditions.checkArgument(effect != null, "Effect cannot be null");
        Preconditions.checkArgument(at != null && at.getWorld() != null, "Effect needs a world location");
        if (!live || at.getWorld() != world) return;
        int data;
        if (raw) {
            data = (int) value;
        } else {
            Preconditions.checkArgument(value == null ? effect.getData() == null || effect == org.bukkit.Effect.ELECTRIC_SPARK
                : effect.getData() != null && effect.isApplicable(value), "Invalid data for %s", effect);
            data = org.bukkit.craftbukkit.CraftEffect.getDataValue(effect, value,
                CraftRegistry.getMinecraftRegistry());
        }
        sendLevelEffect(at,
            new BlockPos(at.getBlockX(), at.getBlockY(), at.getBlockZ()), effect.getId(), data, radius);
    }

    private void sendLevelEffect(Location at, BlockPos pos,
                                 int effect, int data, int radius) {
        var packet = new net.minecraft.network.protocol.game.ClientboundLevelEventPacket(effect, pos, data, false);
        double limit = (double) radius * radius;
        for (var viewer : world.getPlayers()) {
            if (viewerDistanceSquared(world, viewer, at.getX(), at.getY(), at.getZ()) < limit + 1.0) {
                packets.send(viewer.getEntityId(), packet);
            }
        }
    }

    private void sendGameEvent(Entity source, org.bukkit.GameEvent event, Vector position) {
        Objects.requireNonNull(event, "gameEvent");
        Objects.requireNonNull(position, "position").checkFinite();
        if (source != null && (source.getWorld() != world || !Bukkit.isOwnedByCurrentRegion(source))) {
            throw new IllegalStateException("Game event source requires the region owner");
        }
        var at = BlockPos.containing(position.getX(), position.getY(), position.getZ());
        worldOperation(RustApiBridge.WorldOperation.GAME_EVENT, at,
            source == null ? 0 : source.getEntityId(), utf8(event.getKey().toString()));
    }

    private RustApiBridge.WorldResult worldOperation(RustApiBridge.WorldOperation operation, BlockPos at,
                                                      int parameter, byte[] request) {
        requireLive();
        return api.worldOperation(dimension, operation, at.getX(), at.getY(), at.getZ(), parameter, request);
    }

    private static byte[] utf8(String text) {
        return text.getBytes(java.nio.charset.StandardCharsets.UTF_8);
    }

    private record Located(Location position, org.bukkit.NamespacedKey key) {}

    private Located readLocated(ByteBuffer rows) {
        var at = new Location(world, rows.getInt(), rows.getInt(), rows.getInt());
        var key = new byte[Short.toUnsignedInt(rows.getShort())];
        rows.get(key);
        return new Located(at, org.bukkit.NamespacedKey.fromString(new String(key, java.nio.charset.StandardCharsets.UTF_8)));
    }

    private org.bukkit.util.BiomeSearchResult locateBiome(Location origin, int radius, int horizontal,
                                                          int vertical, Biome[] biomes) {
        var at = worldLocation(origin);
        Preconditions.checkArgument(radius >= 0 && horizontal > 0 && vertical > 0, "Invalid biome search intervals or radius");
        byte[] names = utf8(Arrays.stream(biomes).map(biome -> biome.getKey().toString())
            .collect(java.util.stream.Collectors.joining(" ")));
        var request = ByteBuffer.allocate(8 + names.length).putInt(horizontal).putInt(vertical).put(names);
        var reply = worldOperation(RustApiBridge.WorldOperation.BIOME,
            new BlockPos(at.getBlockX(), at.getBlockY(), at.getBlockZ()), radius, request.array());
        if (!reply.success()) return null;
        var found = readLocated(reply.rows());
        return new org.bukkit.craftbukkit.util.CraftBiomeSearchResult(org.bukkit.Registry.BIOME.getOrThrow(found.key()),
            found.position());
    }

    private Object locateStructure(Location origin, Object target, int radius, boolean unexplored) {
        var at = worldLocation(origin);
        Preconditions.checkArgument(radius >= 0, "Structure search radius cannot be negative");
        Objects.requireNonNull(target, "structure");
        var registry = io.papermc.paper.registry.RegistryAccess.registryAccess()
            .getRegistry(io.papermc.paper.registry.RegistryKey.STRUCTURE);
        var names = new ArrayList<String>();
        if (target instanceof org.bukkit.generator.structure.Structure structure) {
            names.add(registry.getKeyOrThrow(structure).toString());
        } else {
            var key = target instanceof org.bukkit.Keyed keyed ? keyed.getKey() : null;
            String legacy = key == null ? "" : key.getKey();
            String type = switch (legacy) {
                case "nether_fortress" -> "fortress";
                case "jungle_pyramid" -> "jungle_temple";
                default -> legacy;
            };
            for (var structure : registry) {
                String name = registry.getKeyOrThrow(structure).getKey();
                if (structure.getStructureType() == target || target instanceof org.bukkit.StructureType
                    && (name.equals(type) || name.startsWith(type + "_"))) {
                    names.add(registry.getKeyOrThrow(structure).toString());
                }
            }
        }
        if (names.isEmpty()) return null;
        var operation = unexplored ? RustApiBridge.WorldOperation.UNEXPLORED_STRUCTURE
            : RustApiBridge.WorldOperation.STRUCTURE;
        var reply = worldOperation(operation, new BlockPos(at.getBlockX(), at.getBlockY(), at.getBlockZ()),
            radius, utf8(String.join(" ", names)));
        if (!reply.success()) return null;
        var found = readLocated(reply.rows());
        return target instanceof org.bukkit.StructureType ? found.position()
            : new org.bukkit.craftbukkit.util.CraftStructureSearchResult(registry.getOrThrow(found.key()), found.position());
    }

    @SuppressWarnings("unchecked")
    private static Predicate<io.papermc.paper.entity.poi.PoiType> poiFilter(Object value) {
        return (Predicate<io.papermc.paper.entity.poi.PoiType>) value;
    }

    private List<io.papermc.paper.entity.poi.PoiSearchResult> locatePois(Location origin,
            Predicate<io.papermc.paper.entity.poi.PoiType> filter, int radius,
            io.papermc.paper.entity.poi.PoiType.Occupancy occupancy) {
        var at = worldLocation(origin);
        Objects.requireNonNull(filter, "poi predicate");
        Objects.requireNonNull(occupancy, "occupancy");
        Preconditions.checkArgument(radius > 0, "POI radius must be positive");
        var operation = occupancy.equals(io.papermc.paper.entity.poi.PoiType.Occupancy.HAS_SPACE)
            ? RustApiBridge.WorldOperation.POI_HAS_SPACE
            : occupancy.equals(io.papermc.paper.entity.poi.PoiType.Occupancy.IS_OCCUPIED)
                ? RustApiBridge.WorldOperation.POI_OCCUPIED : RustApiBridge.WorldOperation.POI_ANY;
        var reply = worldOperation(operation, new BlockPos(at.getBlockX(), at.getBlockY(), at.getBlockZ()),
            radius, new byte[0]);
        var registry = io.papermc.paper.registry.RegistryAccess.registryAccess()
            .getRegistry(io.papermc.paper.registry.RegistryKey.POINT_OF_INTEREST_TYPE);
        var result = new ArrayList<io.papermc.paper.entity.poi.PoiSearchResult>();
        while (reply.rows().hasRemaining()) {
            var found = readLocated(reply.rows());
            var type = registry.get(found.key());
            if (type != null && filter.test(type)) {
                result.add(new io.papermc.paper.entity.poi.PaperPoiSearchResult(type, found.position()));
            }
        }
        return List.copyOf(result);
    }

    private boolean generateTree(Object[] args) {
        requireLive();
        var at = worldLocation((Location) args[0]);
        var origin = new BlockPos(at.getBlockX(), at.getBlockY(), at.getBlockZ());
        if (!Bukkit.isOwnedByCurrentRegion(world, origin.getX() >> 4, origin.getZ() >> 4)) {
            throw new IllegalStateException("Tree generation requires the region owner");
        }
        boolean hasRandom = args.length >= 3 && args[2] instanceof org.bukkit.TreeType;
        var random = hasRandom
            ? new org.bukkit.craftbukkit.util.RandomSourceWrapper(Objects.requireNonNull((java.util.Random) args[1], "random"))
            : net.minecraft.util.RandomSource.create();
        var tree = Objects.requireNonNull((org.bukkit.TreeType) args[hasRandom ? 2 : 1], "tree");
        var level = ((org.bukkit.craftbukkit.CraftWorld) world).getHandle();
        var capture = new org.bukkit.craftbukkit.util.BlockStateListPopulator(level) {
            @Override public net.minecraft.server.level.ServerLevel getMinecraftWorld() {
                return level;
            }
        };
        if (tree == org.bukkit.TreeType.CHORUS_PLANT) {
            net.minecraft.world.level.block.ChorusFlowerBlock.generatePlant(capture, origin, random, 8);
        } else {
            var feature = org.bukkit.craftbukkit.CraftTreeType.toFeature(tree, true);
            var registries = level.registryAccess();
            var stemKey = switch (dimension) {
                case 1 -> net.minecraft.world.level.dimension.LevelStem.NETHER;
                case 2 -> net.minecraft.world.level.dimension.LevelStem.END;
                default -> net.minecraft.world.level.dimension.LevelStem.OVERWORLD;
            };
            var generator = registries.lookup(Registries.LEVEL_STEM).flatMap(stems -> stems.get(stemKey))
                .map(stem -> stem.value().generator()).orElseGet(() ->
                    net.minecraft.world.level.levelgen.presets.WorldPresets.createNormalWorldDimensions(registries)
                        .get(stemKey).orElseThrow().generator());
            var holder = registries.lookupOrThrow(Registries.FEATURE).get(feature).orElse(null);
            if (holder == null || !holder.value().place(capture, generator, random, origin)) return false;
        }
        var snapshots = capture.getSnapshotBlocks();
        var expected = new int[snapshots.size()];
        for (int i = 0; i < snapshots.size(); i++) {
            var pos = snapshots.get(i).getPosition();
            expected[i] = rawStateIdAt(pos.getX(), pos.getY(), pos.getZ());
            if (expected[i] < 0) return false;
        }
        Object callback = args.length > (hasRandom ? 3 : 2) ? args[args.length - 1] : null;
        if (callback instanceof org.bukkit.BlockChangeDelegate delegate) {
            for (var state : snapshots) {
                delegate.setBlockData(state.getX(), state.getY(), state.getZ(), state.getBlockData());
            }
            return true;
        }
        var edits = ByteBuffer.allocate(snapshots.size() * 20);
        for (int i = 0; i < snapshots.size(); i++) {
            var state = snapshots.get(i);
            if (approveTreeBlock(callback, state)) {
                edits.putInt(state.getX()).putInt(state.getY()).putInt(state.getZ()).putInt(expected[i])
                    .putInt(net.minecraft.world.level.block.Block.getId(state.getHandle()));
            }
        }
        return worldOperation(RustApiBridge.WorldOperation.TREE, origin, 0,
            Arrays.copyOf(edits.array(), edits.position())).success();
    }

    @SuppressWarnings("unchecked")
    private static boolean approveTreeBlock(Object callback, org.bukkit.block.BlockState state) {
        if (callback instanceof Predicate<?> predicate) {
            return ((Predicate<org.bukkit.block.BlockState>) predicate).test(state);
        }
        if (callback instanceof java.util.function.Consumer<?> consumer) {
            ((java.util.function.Consumer<org.bukkit.block.BlockState>) consumer).accept(state);
        }
        return true;
    }

    private Location worldLocation(Location location) {
        if (location == null || location.getWorld() != world) {
            throw new IllegalArgumentException("Location must be in this world");
        }
        return location;
    }

    static double viewerDistanceSquared(World world, Player viewer, double x, double y, double z) {
        if (viewer == null || !viewer.isOnline()) return Double.POSITIVE_INFINITY;
        Location at;
        try {
            at = viewer.getLocation();
        } catch (IllegalStateException disconnected) {
            return Double.POSITIVE_INFINITY;
        }
        if (at.getWorld() != world) return Double.POSITIVE_INFINITY;
        double dx = at.getX() - x, dy = at.getY() - y, dz = at.getZ() - z;
        return dx * dx + dy * dy + dz * dz;
    }

    private static boolean validRadius(double radius) {
        return Double.isFinite(radius) && radius >= 0;
    }

    @SuppressWarnings("unchecked")
    private static Predicate<? super Entity> entityFilter(Object filter) {
        return (Predicate<? super Entity>) filter;
    }

    private List<Entity> entityList() {
        var result = new ArrayList<Entity>(world.getPlayers());
        if (api != null) {
            for (var view : api.entityViews(dimension, 0)) result.add(entityHandle(view));
        }
        return result;
    }

    private void validateRay(Position start, Vector direction) {
        Preconditions.checkArgument(start != null, "Location start cannot be null");
        Preconditions.checkArgument(!(start instanceof Location location) || world.equals(location.getWorld()),
            "Location start cannot be in a different world");
        Preconditions.checkArgument(start.isFinite(), "Location start is not finite");
        Preconditions.checkArgument(direction != null, "Vector direction cannot be null");
        direction.checkFinite();
        Preconditions.checkArgument(direction.lengthSquared() > 0,
            "Direction's magnitude (%s) need to be greater than 0", direction.lengthSquared());
    }

    @SuppressWarnings("unchecked")
    private static Predicate<? super Block> blockFilter(Object filter) {
        return (Predicate<? super Block>) filter;
    }

    private RayTraceResult rayTrace(Consumer<PositionedRayTraceConfigurationBuilder> configure) {
        var builder = new PositionedRayTraceConfigurationBuilderImpl();
        Objects.requireNonNull(configure, "builderConsumer").accept(builder);
        Preconditions.checkArgument(builder.maxDistance.isPresent(), "Max distance must be set");
        Preconditions.checkArgument(!builder.targets.isEmpty(), "At least one target");
        validateRay(builder.start, builder.direction);

        double distance = builder.maxDistance.getAsDouble();
        var blockHit = builder.targets.contains(RayTraceTarget.BLOCK)
            ? rayTraceBlocks(builder.start, builder.direction, distance, builder.fluidCollisionMode,
                builder.blockCollisionMode, builder.blockFilter)
            : null;
        return builder.targets.contains(RayTraceTarget.ENTITY)
            ? nearestRayHit(blockHit, builder.start, builder.direction, distance, builder.raySize, builder.entityFilter)
            : blockHit;
    }

    private RayTraceResult nearestRayHit(RayTraceResult blockHit, Position start, Vector direction,
                                         double distance, double raySize, Predicate<? super Entity> filter) {
        var origin = start.toVector();
        double limit = blockHit == null ? distance : origin.distance(blockHit.getHitPosition());
        var entityHit = rayTraceEntities(start, direction, limit, raySize, filter);
        return blockHit == null || entityHit != null
            && origin.distanceSquared(entityHit.getHitPosition()) < limit * limit ? entityHit : blockHit;
    }

    private BlockHitResult clipBlocks(Vec3 from, Vec3 to, FluidCollisionMode fluids,
                                      BlockCollisionMode mode, Predicate<? super Block> filter) {
        var context = new ClipContext(from, to, ClipContext.Block.valueOf(mode.name()),
            org.bukkit.craftbukkit.CraftFluidCollisionMode.toFluid(fluids),
            net.minecraft.world.phys.shapes.CollisionContext.empty());
        // Limit cell traversal to the world's build height. Keep the
        // original segment in ClipContext for exact shape intersections.
        double minY = world.getMinHeight(), maxY = world.getMaxHeight();
        double dy = to.y - from.y;
        Vec3 first = from, last = to;
        if (dy == 0) {
            if (from.y < minY || from.y >= maxY) return null;
        } else {
            double bottom = (minY - from.y) / dy;
            double top = (maxY - from.y) / dy;
            double enter = Math.max(0, Math.min(bottom, top));
            double exit = Math.min(1, Math.max(bottom, top));
            if (!(enter < exit)) return null;
            if (enter > 0) first = from.lerp(to, enter);
            if (exit < 1) last = from.lerp(to, exit);
        }
        return BlockGetter.traverseBlocks(first, last, context, (ray, pos) -> {
            if (pos.getY() < world.getMinHeight() || pos.getY() >= world.getMaxHeight()) return null;
            var state = blockReader.getBlockStateIfLoaded(pos);
            if (state == null) return BlockHitResult.miss(from, Direction.UP, pos.immutable());
            if (filter != null && !state.isAir() && !filter.test(block(pos.getX(), pos.getY(), pos.getZ()))) {
                return null;
            }
            return blockReader.clip(ray, pos, null);
        }, ray -> null);
    }

    private RayTraceResult rayTraceBlocks(Position start, Vector direction, double distance,
                                          FluidCollisionMode fluids, BlockCollisionMode mode,
                                          Predicate<? super Block> filter) {
        Preconditions.checkArgument(fluids != null, "FluidCollisionMode cannot be null");
        if (!Double.isFinite(distance) || distance < 0) return null;
        var offset = direction.clone().normalize().multiply(distance);
        var from = new Vec3(start.x(), start.y(), start.z());
        var to = from.add(offset.getX(), offset.getY(), offset.getZ());
        if (!Double.isFinite(to.x) || !Double.isFinite(to.y) || !Double.isFinite(to.z)) return null;
        var hit = clipBlocks(from, to, fluids, mode, filter);
        if (hit == null || hit.getType() == HitResult.Type.MISS) return null;
        var pos = hit.getBlockPos();
        var at = hit.getLocation();
        return new RayTraceResult(new Vector(at.x, at.y, at.z), block(pos.getX(), pos.getY(), pos.getZ()),
            org.bukkit.craftbukkit.block.CraftBlock.notchToBlockFace(hit.getDirection()));
    }

    private boolean lineOfSightExists(Location from, Location to) {
        Preconditions.checkArgument(from != null && to != null, "Both locations are required");
        if (from.getWorld() != world || to.getWorld() != world) return false;
        from.checkFinite();
        to.checkFinite();
        var start = new Vec3(from.getX(), from.getY(), from.getZ());
        var end = new Vec3(to.getX(), to.getY(), to.getZ());
        return start.distanceToSqr(end) <= 128.0 * 128.0
            && clipBlocks(start, end, FluidCollisionMode.NEVER, BlockCollisionMode.COLLIDER, null) == null;
    }

    private boolean hasCollisionsIn(BoundingBox box) {
        Preconditions.checkArgument(box != null, "BoundingBox cannot be null");
        var bounds = new AABB(box.getMinX(), box.getMinY(), box.getMinZ(), box.getMaxX(), box.getMaxY(), box.getMaxZ());
        return !blockReader.noCollision(bounds);
    }

    private RayTraceResult rayTraceEntities(Position start, Vector direction, double distance,
                                            double raySize, Predicate<? super Entity> filter) {
        if (!Double.isFinite(distance) || distance < 0 || !Double.isFinite(raySize)) return null;
        var origin = start.toVector();
        var delta = direction.clone().normalize().multiply(distance);
        var search = BoundingBox.of(origin, origin).expandDirectional(delta).expand(Math.max(0, raySize) + 1.0e-7);
        double nearest = Double.MAX_VALUE;
        RayTraceResult result = null;
        for (var entity : nearbyEntities(search, filter)) {
            var hit = entity.getBoundingBox().expand(raySize).rayTrace(origin, direction, distance);
            if (hit == null) continue;
            double squared = origin.distanceSquared(hit.getHitPosition());
            if (squared < nearest) {
                nearest = squared;
                result = new RayTraceResult(hit.getHitPosition(), entity, hit.getHitBlockFace());
            }
        }
        return result;
    }

    private List<Entity> nearbyEntities(BoundingBox area, Predicate<? super Entity> filter) {
        var result = new ArrayList<Entity>();
        for (var player : potentialViewers(area)) {
            BoundingBox body;
            try {
                if (player.getWorld() != world) continue;
                body = player.getBoundingBox();
            } catch (IllegalStateException disconnected) {
                continue;
            }
            if (area.overlaps(body) && (filter == null || filter.test(player))) result.add(player);
        }
        for (var view : api.entityViewsInBox(dimension, area.getMinX(), area.getMinY(), area.getMinZ(),
                area.getMaxX(), area.getMaxY(), area.getMaxZ())) {
            var entity = entityHandle(view);
            if (filter == null || filter.test(entity)) result.add(entity);
        }
        return result;
    }

    private List<Player> potentialViewers(BoundingBox area) {
        double x = area.getCenterX(), y = area.getCenterY(), z = area.getCenterZ();
        // Include players whose feet are outside the box while their body overlaps it.
        double dx = area.getWidthX() * 0.5 + 0.31;
        double dy = area.getHeight() * 0.5 + 1.81;
        double dz = area.getWidthZ() * 0.5 + 0.31;
        double distanceSquared = dx * dx + dy * dy + dz * dz;
        if (!Double.isFinite(distanceSquared) || !Double.isFinite(x)
            || !Double.isFinite(y) || !Double.isFinite(z)) return world.getPlayers();
        return playersById(api.nearbyPlayers(dimension, x, y, z, distanceSquared));
    }

    private static List<Player> playersById(int[] ids) {
        if (ids.length == 0) return List.of();
        var players = new ArrayList<Player>(ids.length);
        for (var player : Bukkit.getOnlinePlayers()) {
            if (Arrays.binarySearch(ids, player.getEntityId()) >= 0) players.add(player);
        }
        return players;
    }

    private static BoundingBox entityBounds(RustApiBridge.EntityView view) {
        return new BoundingBox(view.minX(), view.minY(), view.minZ(), view.maxX(), view.maxY(), view.maxZ());
    }

    private Location entityLocation(RustApiBridge.EntityView view) {
        return new Location(world, view.x(), view.y(), view.z(), view.yaw(), view.pitch());
    }

    static final ThreadLocal<Entity> explosionSource = new ThreadLocal<>();

    Entity liveEntity(UUID uuid) {
        if (api == null) return null;
        int id = api.entityId(dimension, uuid);
        if (id <= 0) return null;
        var views = api.entityViews(dimension, id);
        return views.isEmpty() || !views.getFirst().uuid().equals(uuid) ? null : entityHandle(views.getFirst());
    }

    boolean ownsLiving(org.bukkit.entity.LivingEntity entity) {
        if (entity.getWorld() != world || entity.getEntityId() <= 0) return false;
        if (entity instanceof Player player)
            return host() != null && host().ownsEntity(player) && liveEntity(player.getEntityId()) == player;
        return entity instanceof Mob && api.livingView(dimension, entity.getEntityId(), RustApiBridge.MOB_AI) != null
            && liveEntity(entity.getEntityId()) instanceof Mob current
            && current.getUniqueId().equals(entity.getUniqueId());
    }

    Object mobAI(Mob mob, String name, Object[] args) {
        int id = mob.getEntityId();
        if (name.equals("setTarget")) {
            var target = (org.bukkit.entity.LivingEntity) args[0];
            if (target != null && target.getEntityId() == id) return null;
            Preconditions.checkArgument(target == null || ownsLiving(target), "Target is not a live local entity");
            return api.editLiving(dimension, id, RustApiBridge.TARGET, target == null ? 0 : target.getEntityId(), null);
        }
        if (name.equals("setAware") || name.equals("setAggressive"))
            return api.editLiving(dimension, id, name.equals("setAware") ? RustApiBridge.AWARE : RustApiBridge.AGGRESSIVE,
                (boolean) args[0] ? 1 : 0, null);
        var state = api.livingView(dimension, id, RustApiBridge.MOB_AI);
        if (state == null) throw new IllegalStateException("Mob is unavailable on this owner");
        return switch (name) {
            case "getTarget" -> liveEntity(state.getInt()) instanceof org.bukkit.entity.LivingEntity target ? target : null;
            case "isAware" -> state.getInt(4) != 0;
            case "isAggressive" -> state.getInt(8) != 0;
            default -> throw new UnsupportedOperationException(name);
        };
    }

    private record EntityBinding(RustWorld level, RustApiBridge.EntityView view) {}

    Entity liveEntity(int id) {
        if (id <= 0 || api == null) return null;
        for (var player : world.getPlayers()) {
            if (player.getEntityId() == id) return player;
        }
        var views = api.entityViews(dimension, id);
        if (views.isEmpty()) return null;
        var view = views.getFirst();
        return entityHandle(view);
    }

    net.minecraft.nbt.CompoundTag entityFields(Entity entity, RustApiBridge.PersistentHolder kind) {
        var bytes = api.persistentDataIfAvailable(kind, dimension, entity.getEntityId(), entity.getUniqueId().hashCode());
        return bytes == null ? null : LivePersistentData.decode(bytes);
    }

    void editEntityFields(Entity entity, RustApiBridge.PersistentHolder kind, net.minecraft.nbt.CompoundTag fields) {
        api.setPersistentData(kind, dimension, entity.getEntityId(), entity.getUniqueId().hashCode(),
            LivePersistentData.encode(fields));
    }

    org.bukkit.craftbukkit.persistence.CraftPersistentDataContainer entityPersistentData(Entity entity) {
        // An unpublished entity or a simulation lock held by the callback can make native data unavailable.
        var holder = RustApiBridge.PersistentHolder.ENTITY;
        int id = entity.getEntityId();
        if (EntityAdapterDefaults.eventHolder(entity) && entity.getUniqueId() != null) {
            var event = RustApiBridge.PersistentHolder.EVENT;
            int hash = entity.getUniqueId().hashCode();
            if (api.persistentDataIfAvailable(event, dimension, id, hash) != null)
                return new LivePersistentData(
                    () -> LivePersistentData.decode(api.persistentData(event, dimension, id, hash)),
                    tag -> {
                        var at = entity.getLocation();
                        if (!Bukkit.isOwnedByCurrentRegion(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
                            throw new IllegalStateException("Wrong persistent data owner");
                        api.setPersistentData(event, dimension, id, hash, LivePersistentData.encode(tag));
                    });
        }
        if (EntityAdapterDefaults.hasNativePersistentData(entity)
            && api.persistentDataIfAvailable(holder, dimension, id, 0) != null) {
            return new LivePersistentData(api, holder, dimension, id, 0);
        }
        return EntityAdapterDefaults.detachedData(entity);
    }

    @SuppressWarnings("unchecked")
    private static Consumer<Entity> initializer(Object value) {
        return (Consumer<Entity>) value;
    }

    private Entity spawn(java.lang.reflect.Method method, Object[] args) {
        requireLive();
        var at = worldLocation((Location) args[0]).clone();
        var params = method.getParameterTypes();
        EntityType type;
        if (params[1] == Class.class) {
            var entityClass = (Class<?>) args[1];
            Preconditions.checkArgument(entityClass != null, "Entity class cannot be null");
            if (entityClass == AbstractArrow.class) entityClass = Arrow.class;
            if (entityClass == org.bukkit.entity.AbstractHorse.class) entityClass = org.bukkit.entity.Horse.class;
            if (entityClass == org.bukkit.entity.AbstractCow.class) entityClass = org.bukkit.entity.Cow.class;
            if (entityClass == org.bukkit.entity.AbstractCubeMob.class) entityClass = org.bukkit.entity.Slime.class;
            if (entityClass == org.bukkit.entity.Fireball.class || entityClass == org.bukkit.entity.SizedFireball.class)
                entityClass = org.bukkit.entity.LargeFireball.class;
            if (entityClass == org.bukkit.entity.ThrownPotion.class) entityClass = org.bukkit.entity.SplashPotion.class;
            if (entityClass == org.bukkit.entity.Minecart.class) entityClass = org.bukkit.entity.minecart.RideableMinecart.class;
            var data = org.bukkit.craftbukkit.entity.CraftEntityTypes.getEntityTypeData(entityClass.asSubclass(Entity.class));
            Preconditions.checkArgument(data != null && data.spawnFunction() != null, "Cannot spawn %s", entityClass);
            type = data.entityType();
        } else {
            type = (EntityType) args[1];
            Preconditions.checkArgument(type != null, "Entity type is required");
            if (type == EntityType.UNKNOWN) throw new UnsupportedOperationException("Unknown entity type");
        }
        var reason = SpawnReason.CUSTOM;
        boolean randomize = true;
        Consumer<Entity> initialize = null;
        for (int i = 2; i < args.length; i++) {
            if (params[i] == boolean.class) randomize = (boolean) args[i];
            else if (params[i] == SpawnReason.class) reason = Objects.requireNonNull((SpawnReason) args[i], "reason");
            else if (params[i] == Consumer.class) initialize = initializer(args[i]);
            else throw new UnsupportedOperationException(method.toString());
        }
        Preconditions.checkArgument(type.getEntityClass() != null && type != EntityType.PLAYER, "Cannot spawn %s", type);
        if (type == EntityType.ITEM) return dropItem(at, ItemStack.of(Material.STONE), false, initialize, reason);
        checkSpawnOwner(at);
        var spawn = new PendingSpawn(type, at, reason);
        if (type == EntityType.LIGHTNING_BOLT) return spawnLightning(spawn, initialize);
        return spawn.initializeNative(randomize ? 1 : 0,
            type.getKey().toString().getBytes(java.nio.charset.StandardCharsets.UTF_8), initialize);
    }

    private Entity spawnLightning(PendingSpawn spawn, Consumer<Entity> initialize) {
        var at = spawn.at;
        at.setYaw(0);
        at.setPitch(0);
        var previous = pluginLightning.get();
        var pending = new PluginLightning(at, false);
        pending.spawn = spawn;
        pending.initialize = initialize;
        pluginLightning.set(pending);
        int id;
        try {
            id = api.strikeLightning(dimension, at.getX(), at.getY(), at.getZ(), false);
        } finally {
            if (previous == null) pluginLightning.remove();
            else pluginLightning.set(previous);
        }
        if (pending.failure instanceof RuntimeException error) throw error;
        if (pending.failure instanceof Error error) throw error;
        if (id == -2) throw new IllegalStateException("Lightning requires the destination region owner");
        if (id <= 0 || spawn.id != id) throw new UnsupportedOperationException("Lightning strike is unavailable");
        if (api.entityViews(dimension, id).isEmpty()) {
            spawn.removed = true;
            return spawn.entity;
        }
        return spawn.attach(id);
    }

    private void checkSpawnOwner(Location at) {
        at.checkFinite();
        if (!mounted.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            throw new IllegalStateException("Entity spawn requires the destination region owner");
        if (at.getY() < world.getMinHeight() || at.getY() >= world.getMaxHeight()
                || !api.worldChunkLoaded(dimension, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            throw new UnsupportedOperationException("Entity spawn is unavailable");
    }

    private Item dropItem(Location at, ItemStack stack, boolean natural, Consumer<Entity> initialize, SpawnReason reason) {
        Preconditions.checkArgument(stack != null && !stack.isEmpty() && !stack.getType().isAir() && stack.getAmount() > 0,
            "A non-empty item stack is required");
        checkSpawnOwner(at);
        if (natural) {
            var random = java.util.concurrent.ThreadLocalRandom.current();
            at.add(random.nextDouble(-0.25, 0.25), random.nextDouble(-0.25, 0.25) - 0.125,
                random.nextDouble(-0.25, 0.25));
            checkSpawnOwner(at);
        }
        at.setYaw(0);
        at.setPitch(0);
        var spawn = new PendingSpawn(EntityType.ITEM, at, reason);
        spawn.stack = stack.clone();
        return (Item) spawn.initializeNative(2,
            PlayerInventoryView.stackPayload(CraftItemStack.asNMSCopy(stack)), initialize);
    }


    // The consumer and spawn event see an unpublished proxy. Switch that
    // same proxy to native reads and writes before EntityAddToWorldEvent.
    private final class PendingSpawn implements InvocationHandler {
        final EntityType type;
        final Location at;
        final SpawnReason reason;
        final Entity entity;
        UUID uuid;
        RustApiBridge.SpawnPreview preview;
        int id = -1;
        volatile InvocationHandler liveHandler;
        boolean removed;
        boolean attached, callPlayerDrop, playerDropCancelled;
        Player shooter, playerDrop;
        final Vector dropMotion = new Vector();
        boolean dropMotionEdited;
        ItemStack stack;
        Component name;
        final boolean[] flags = new boolean[5];
        final boolean[] editedFlags = new boolean[5];
        boolean rotated, nameEdited, healthEdited;
        Boolean gravity, ai, removeWhenFarAway, aware, aggressive;
        LivingEntity target;
        LaunchEvents.Edits launch;
        FishingEvents.HookSettings fishing;
        Integer pickupDelay;
        boolean visible = true;
        Double health;
        EntityEquipment equipment;
        EntityEquipment equipmentHandle;
        final java.util.EnumSet<EquipmentSlot> editedEquipment = java.util.EnumSet.noneOf(EquipmentSlot.class);
        org.bukkit.craftbukkit.persistence.CraftPersistentDataContainer data;
        LivePersistentData dataHandle;

        PendingSpawn(EntityType type, Location at, SpawnReason reason) {
            this(type, at, reason, type.getEntityClass());
        }

        PendingSpawn(EntityType type, Location at, SpawnReason reason, Class<? extends Entity> entityClass) {
            this.type = type;
            this.at = at;
            this.reason = reason;
            this.entity = adapter(entityClass, this);
            if (type == EntityType.FISHING_BOBBER) fishing = FishingEvents.HookSettings.pending();
            if (entity instanceof org.bukkit.entity.Projectile) {
                launch = new LaunchEvents.Edits(new Vector());
                launch.pickup = 0;
                if (entity instanceof Trident) launch.damage = 8;
            }
        }

        private EntityEquipment equipmentHandle(Object entityProxy, java.lang.reflect.Method getter, Object[] getterArgs) {
            if (equipmentHandle != null) return equipmentHandle;
            var snapshot = (EntityEquipment) EntityAdapterDefaults.read(entityProxy, getter, getterArgs);
            equipment = snapshot;
            var handler = java.lang.reflect.Proxy.getInvocationHandler(snapshot);
            equipmentHandle = adapter(EntityEquipment.class, (proxy, method, args) -> {
                if (liveHandler != null) {
                    var live = ((LivingEntity) entity).getEquipment();
                    return java.lang.reflect.Proxy.getInvocationHandler(live).invoke(live, method, args);
                }
                var result = handler.invoke(snapshot, method, args);
                switch (method.getName()) {
                    case "setItem" -> editedEquipment.add((EquipmentSlot) args[0]);
                    case "setItemInHand", "setItemInMainHand" -> editedEquipment.add(EquipmentSlot.HAND);
                    case "setItemInOffHand" -> editedEquipment.add(EquipmentSlot.OFF_HAND);
                    case "setBoots" -> editedEquipment.add(EquipmentSlot.FEET);
                    case "setLeggings" -> editedEquipment.add(EquipmentSlot.LEGS);
                    case "setChestplate" -> editedEquipment.add(EquipmentSlot.CHEST);
                    case "setHelmet" -> editedEquipment.add(EquipmentSlot.HEAD);
                    case "setArmorContents" -> editedEquipment.addAll(List.of(
                        EquipmentSlot.FEET, EquipmentSlot.LEGS, EquipmentSlot.CHEST, EquipmentSlot.HEAD));
                    case "clear" -> editedEquipment.addAll(java.util.EnumSet.allOf(EquipmentSlot.class));
                }
                return result;
            });
            return equipmentHandle;
        }

        @Override public Object invoke(Object proxy, java.lang.reflect.Method method, Object[] args) throws Throwable {
            if (method.getName().equals("getEntitySpawnReason")) return reason;
            if (fishing != null) {
                var eventView = FishingEvents.eventView(proxy);
                if (eventView != null) return FishingEvents.invoke(eventView, method, args);
            }
            if (shooter != null) {
                switch (method.getName()) {
                    case "getShooter": return shooter;
                    case "getOwnerUniqueId": return shooter.getUniqueId();
                    case "getAttachedTo": return attached ? shooter : null;
                    case "getFireworkMeta": return stack.getItemMeta();
                    case "getBasePotionType":
                        if (entity instanceof TippedArrow) return org.bukkit.potion.PotionType.WATER;
                        break;
                    case "getItem": if (stack != null) return stack.clone(); break;
                    default: break;
                }
            }
            if (playerDrop != null && method.getName().equals("getThrower")) return playerDrop.getUniqueId();
            var handler = liveHandler;
            if (handler != null && !((method.getName().equals("getPersistentDataContainer")
                    || method.getName().equals("getPersistentDataView"))
                    && !EntityAdapterDefaults.hasNativePersistentData(entity))) {
                return handler.invoke(proxy, method, args);
            }
            if (fishing != null && FishingEvents.HookSettings.supports(method.getName()))
                return fishing.access(method.getName(), args, world, RustWorld.this::fishingEntity);
            if (launch != null && LaunchEvents.Edits.handles(method.getName()))
                return launch.property(method.getName(), args);
            return switch (method.getName()) {
                case "getWorld" -> world;
                case "getLocation" -> entityLocation(at, args);
                case "getTarget" -> target;
                case "setTarget" -> {
                    var selected = (LivingEntity) args[0];
                    Preconditions.checkArgument(selected == null || ownsLiving(selected), "Target is not a live local entity");
                    target = selected;
                    yield null;
                }
                case "isAware" -> aware == null || aware;
                case "setAware" -> { aware = (boolean) args[0]; yield null; }
                case "isAggressive" -> aggressive != null && aggressive;
                case "setAggressive" -> { aggressive = (boolean) args[0]; yield null; }
                case "getType" -> type;
                case "getEntityId" -> id;
                case "getUniqueId" -> uuid;
                case "isValid", "isInWorld", "isTicking" -> false;
                case "isDead" -> removed;
                case "isEffect" -> false;
                case "remove" -> { removed = true; yield null; }
                case "getVelocity" -> dropMotion.clone();
                case "setVelocity" -> {
                    var motion = (Vector) Objects.requireNonNull(args[0], "velocity");
                    motion.checkFinite();
                    dropMotion.copy(motion);
                    dropMotionEdited = true;
                    yield null;
                }
                case "getItemStack" -> stack;
                case "getPickupDelay" -> pickupDelay == null ? 10 : pickupDelay;
                case "setPickupDelay" -> {
                    pickupDelay = Math.max(0, Math.min(Short.MAX_VALUE, (int) args[0]));
                    yield null;
                }
                case "setItemStack" -> {
                    stack = ((ItemStack) Objects.requireNonNull(args[0])).clone();
                    yield null;
                }
                case "getPersistentDataContainer", "getPersistentDataView" -> {
                    if (EntityAdapterDefaults.eventHolder(entity) && uuid != null)
                        yield entityPersistentData(entity);
                    if (dataHandle == null) {
                        data = new org.bukkit.craftbukkit.persistence.CraftPersistentDataContainer(
                            new org.bukkit.craftbukkit.persistence.CraftPersistentDataTypeRegistry());
                        dataHandle = new LivePersistentData(
                            () -> stagedDataIsLive()
                                ? LivePersistentData.decode(api.persistentData(RustApiBridge.PersistentHolder.ENTITY,
                                    dimension, id, 0))
                                : data.toTagCompound(),
                            value -> {
                                if (stagedDataIsLive()) {
                                    api.setPersistentData(RustApiBridge.PersistentHolder.ENTITY, dimension, id, 0,
                                        LivePersistentData.encode(value));
                                } else {
                                    data.clear();
                                    data.putAll(value);
                                }
                            });
                    }
                    yield dataHandle;
                }
                case "getEquipment" -> equipmentHandle(proxy, method, args);
                case "getMaxHealth" -> preview == null ? EntityAdapterDefaults.read(proxy, method, args)
                    : (double) preview.maxHealth();
                case "getHealth" -> health == null ? ((LivingEntity) entity).getMaxHealth() : health;
                case "setHealth" -> {
                    double value = (double) args[0];
                    Preconditions.checkArgument(value >= 0 && value <= ((LivingEntity) entity).getMaxHealth(), "Invalid health");
                    health = value;
                    healthEdited = true;
                    removed |= value == 0;
                    yield null;
                }
                case "setRotation" -> { rotate(at, args); rotated = true; yield null; }
                case "hasGravity" -> gravity == null || gravity;
                case "setGravity" -> { gravity = (boolean) args[0]; yield null; }
                case "hasAI" -> ai == null || ai;
                case "setAI" -> { ai = (boolean) args[0]; yield null; }
                case "getRemoveWhenFarAway" -> removeWhenFarAway == null || removeWhenFarAway;
                case "setRemoveWhenFarAway" -> { removeWhenFarAway = (boolean) args[0]; yield null; }
                case "isVisibleByDefault" -> visible;
                case "setVisibleByDefault" -> {
                    if (!(entity instanceof Mob)) throw new UnsupportedOperationException(method.toString());
                    visible = (boolean) args[0];
                    yield null;
                }
                case "getCustomName" -> legacyName(name);
                case "customName", "setCustomName" -> {
                    if (args == null) yield name;
                    name = componentName(args[0]);
                    nameEdited = true;
                    yield null;
                }
                case "isCustomNameVisible" -> flags[1];
                case "isGlowing" -> flags[2];
                case "isSilent" -> flags[3];
                case "isMarkedInvulnerable", "isInvulnerable" -> flags[4];
                case "setCustomNameVisible", "setGlowing", "setSilent", "setInvulnerable" -> {
                    int field = flagField(method.getName());
                    flags[field] = (boolean) args[0];
                    editedFlags[field] = true;
                    yield null;
                }
                default -> EntityAdapterDefaults.read(proxy, method, args);
            };
        }

        private boolean stagedDataIsLive() {
            return liveHandler != null && EntityAdapterDefaults.hasNativePersistentData(entity);
        }

        Entity initializeNative(int mode, byte[] request, Consumer<Entity> initialize) {
            int result;
            try {
                result = api.spawnInitialized(dimension, at, mode, request, draft -> {
                    preview = draft;
                    EntityAdapterDefaults.stageTags(entity);
                    id = draft.id();
                    uuid = draft.uuid();
                    at.setX(draft.x());
                    at.setY(draft.y());
                    at.setZ(draft.z());
                    at.setYaw(draft.yaw());
                    at.setPitch(draft.pitch());
                    if (Float.isFinite(draft.health())) health = (double) draft.health();
                    if (type == EntityType.ITEM) {
                        stack = decodeStack(draft.item());
                        dropMotion.copy(new Vector(draft.vx(), draft.vy(), draft.vz()));
                    } else if (launch != null && mode >= 4) {
                        launch.motion.copy(new Vector(draft.vx(), draft.vy(), draft.vz()));
                        stack = decodeStack(draft.item());
                        if (entity instanceof AbstractArrow) launch.pickup = 1;
                    }
                    if (!draft.equipment().isEmpty() && entity instanceof LivingEntity living) {
                        var initial = living.getEquipment();
                        int index = 0;
                        for (var slot : List.of(EquipmentSlot.HAND, EquipmentSlot.OFF_HAND, EquipmentSlot.FEET,
                                EquipmentSlot.LEGS, EquipmentSlot.CHEST, EquipmentSlot.HEAD)) {
                            initial.setItem(slot, decodeStack(draft.equipment().get(index++)));
                        }
                        editedEquipment.clear();
                    }
                    var outerHook = FishingEvents.current.get();
                    if (entity instanceof org.bukkit.entity.FishHook hook) FishingEvents.current.set(hook);
                    try {
                        if (initialize != null) initialize.accept(entity);
                        if (removed) return null;
                        if (callPlayerDrop) {
                            var drop = new org.bukkit.event.player.PlayerDropItemEvent(playerDrop, (Item) entity);
                            Bukkit.getPluginManager().callEvent(drop);
                            playerDropCancelled = drop.isCancelled();
                            if (playerDropCancelled || removed) return null;
                        }
                        org.bukkit.event.Event event = switch (entity) {
                            case Item item -> new org.bukkit.event.entity.ItemSpawnEvent(item);
                            case LivingEntity living -> new CreatureSpawnEvent(living, reason);
                            case Projectile shot -> new org.bukkit.event.entity.ProjectileLaunchEvent(shot);
                            case org.bukkit.entity.Vehicle vehicle -> new org.bukkit.event.vehicle.VehicleCreateEvent(vehicle);
                            default -> new org.bukkit.event.entity.EntitySpawnEvent(entity);
                        };
                        Bukkit.getPluginManager().callEvent(event);
                        return ((org.bukkit.event.Cancellable) event).isCancelled() || removed ? null : spawnEdits();
                    } finally {
                        if (entity instanceof org.bukkit.entity.FishHook) {
                            if (outerHook == null) FishingEvents.current.remove();
                            else FishingEvents.current.set(outerHook);
                        }
                    }
                });
            } catch (RuntimeException | Error failure) {
                removed = true;
                throw failure;
            }
            if (result <= 0) {
                removed = true;
                if (result == 0) return entity;
                if (result == -2) throw new IllegalStateException("Entity spawn requires the destination region owner");
                throw new UnsupportedOperationException("Entity spawn is unavailable");
            }
            return attach(result);
        }

        Entity attach(int result) {
            var view = api.entityViews(dimension, result).getFirst();
            if (result != id || !uuid.equals(view.uuid())) throw new IllegalStateException("Entity identity changed");
            liveHandler = entityHandler(view, type);
            if (preview != null) EntityAdapterDefaults.publishTags(entity);
            cacheEntity(uuid, entity);
            if (!visible) entity.setVisibleByDefault(false);
            PlayerEntityExtraEvents.addedToWorld(Bukkit.getPluginManager(), entity, world);
            return entity;
        }

        private byte[] spawnEdits() {
            var edits = new net.minecraft.nbt.CompoundTag();
            if (type == EntityType.ITEM) {
                Preconditions.checkArgument(!stack.isEmpty() && stack.getAmount() > 0, "A non-empty item stack is required");
                edits.put("Item", savedStack(stack));
                if (pickupDelay != null) edits.putShort("PickupDelay", pickupDelay.shortValue());
                if (dropMotionEdited) edits.put("Motion", savedMotion(dropMotion));
                return LivePersistentData.encode(edits);
            }
            if (fishing != null && fishing.changed) edits.putString("Fishing", fishing.edits());
            if (launch != null) {
                edits.put("Motion", savedMotion(launch.motion));
                if (launch.arrowEdited) {
                    edits.putDouble("damage", launch.damage);
                    edits.putBoolean("crit", launch.critical);
                    edits.putByte("pickup", (byte) launch.pickup);
                    edits.putByte("PierceLevel", (byte) launch.pierce);
                }
                if (launch.fireballEdited) {
                    edits.putFloat("Yield", launch.radius);
                    edits.putBoolean("Incendiary", launch.incendiary);
                }
            }
            if (aware != null) edits.putBoolean("Bukkit.Aware", aware);
            if (aggressive != null) edits.putBoolean("Aggressive", aggressive);
            if (target != null) edits.putInt("Target", target.getEntityId());
            if (healthEdited) edits.putFloat("Health", health.floatValue());
            if (nameEdited && name != null) edits.put("CustomName", AdventureComponents.tag(name));
            var keys = List.of("", "CustomNameVisible", "Glowing", "Silent", "Invulnerable");
            for (int field = 1; field < keys.size(); field++) {
                if (editedFlags[field]) edits.putBoolean(keys.get(field), flags[field]);
            }
            if (gravity != null) edits.putBoolean("NoGravity", !gravity);
            if (ai != null) edits.putBoolean("NoAI", !ai);
            if (removeWhenFarAway != null) edits.putBoolean("PersistenceRequired", !removeWhenFarAway);
            if (rotated) {
                var rotation = new net.minecraft.nbt.ListTag();
                rotation.add(net.minecraft.nbt.FloatTag.valueOf(at.getYaw()));
                rotation.add(net.minecraft.nbt.FloatTag.valueOf(at.getPitch()));
                edits.put("Rotation", rotation);
            }
            if (!editedEquipment.isEmpty()) {
                var slots = new net.minecraft.nbt.CompoundTag();
                var names = List.of("mainhand", "offhand", "feet", "legs", "chest", "head");
                for (var slot : editedEquipment) {
                    int index = equipmentSlot(slot);
                    if (index >= 0) slots.put(names.get(index), savedStack(equipment.getItem(slot)));
                }
                edits.put("equipment", slots);
            }
            if (data != null && !data.isEmpty() && EntityAdapterDefaults.hasNativePersistentData(entity))
                edits.put("BukkitValues", data.toTagCompound());
            return LivePersistentData.encode(edits);
        }

        private net.minecraft.nbt.ListTag savedMotion(Vector motion) {
            var list = new net.minecraft.nbt.ListTag();
            list.add(net.minecraft.nbt.DoubleTag.valueOf(motion.getX()));
            list.add(net.minecraft.nbt.DoubleTag.valueOf(motion.getY()));
            list.add(net.minecraft.nbt.DoubleTag.valueOf(motion.getZ()));
            return list;
        }

        private net.minecraft.nbt.Tag savedStack(ItemStack item) {
            var ops = CraftRegistry.getMinecraftRegistry().createSerializationContext(net.minecraft.nbt.NbtOps.INSTANCE);
            return net.minecraft.world.item.ItemStack.OPTIONAL_CODEC.encodeStart(ops,
                CraftItemStack.asNMSCopy(item)).getOrThrow();
        }

    }

    private static RustApiBridge.EntityView detachedLightning(int id, PluginLightning pending) {
        if (pending.uuid == null) throw new IllegalStateException("Lightning identity is unavailable");
        double x = pending.at.getX(), y = pending.at.getY(), z = pending.at.getZ();
        return new RustApiBridge.EntityView(id, pending.uuid, "minecraft:lightning_bolt", pending.effect ? 16 : 0,
            Float.NaN, Float.NaN, Double.NaN, x, y, z, 0, 0, x, y, z, x, y, z, 0, 0, 0, null, new byte[0]);
    }

    private void cacheEntity(UUID uuid, Entity entity) {
        synchronized (entityHandles) {
            for (EntityReference collected; (collected = (EntityReference) collectedEntities.poll()) != null;) {
                entityHandles.remove(collected.uuid, collected);
            }
            entityHandles.put(uuid, new EntityReference(uuid, entity, collectedEntities));
        }
    }

    org.bukkit.entity.FishHook fishingHook(int id, UUID uuid, Location at, Vector motion) {
        double x = at.getX(), y = at.getY(), z = at.getZ();
        var view = new RustApiBridge.EntityView(id, uuid, "minecraft:fishing_bobber", 0,
            Float.NaN, Float.NaN, Double.NaN, x, y, z, at.getYaw(), at.getPitch(), x - 0.125, y, z - 0.125,
            x + 0.125, y + 0.25, z + 0.125, motion.getX(), motion.getY(), motion.getZ(), null, new byte[0]);
        return (org.bukkit.entity.FishHook) entityHandle(view);
    }

    Entity fishingEntity(int id) {
        var host = host();
        if (host != null) {
            for (var player : host.onlinePlayers()) {
                if (player.getEntityId() == id && player.getWorld() == world) return player;
            }
        }
        var views = api.entityViews(dimension, id);
        return views.isEmpty() ? null : entityHandle(views.getFirst());
    }

    java.nio.ByteBuffer fishingState(int id) {
        return api.livingView(dimension, id, RustApiBridge.FISHING_STATE);
    }

    int retrieveFishingDuringEvent(int id, String request) {
        return api.editEntity(dimension, id, RustApiBridge.FISHING_EDIT, 0, request);
    }

    private Object liveFishing(Entity hook, java.lang.reflect.Method method, Object[] args) throws Throwable {
        String name = method.getName();
        int id = hook.getEntityId();
        var row = fishingState(id);
        if (row == null) throw new IllegalStateException("Fishing hook is no longer available");
        int owner = row.getInt(), flags = row.getInt(), target = row.getInt();
        if (name.equals("getShooter")) return fishingEntity(owner);
        if (name.equals("getOwnerUniqueId")) {
            var shooter = fishingEntity(owner);
            return shooter == null ? null : shooter.getUniqueId();
        }
        if (name.equals("remove")) {
            checkEntityWrite(api.editEntity(dimension, id, RustApiBridge.FISHING_EDIT, 0, "remove"));
            return null;
        }
        if (name.equals("retrieve")) {
            var slot = args[0];
            Preconditions.checkArgument(slot == EquipmentSlot.HAND || slot == EquipmentSlot.OFF_HAND,
                "Equipment slot must be HAND or OFF_HAND");
            int status = api.editEntity(dimension, id, RustApiBridge.FISHING_EDIT, 0, "retrieve " + (slot == EquipmentSlot.HAND ? 0 : 1));
            checkEntityWrite(status);
            return status - 1;
        }
        var settings = new FishingEvents.HookSettings(target, flags, row);
        var result = settings.access(name, args, world, this::fishingEntity);
        if (settings.changed) checkEntityWrite(api.editEntity(dimension, id, RustApiBridge.FISHING_EDIT, 0, "edit " + settings.edits()));
        return result;
    }

    private Entity entityHandle(RustApiBridge.EntityView initial) {
        synchronized (entityHandles) {
            var reference = entityHandles.get(initial.uuid());
            var handle = reference == null ? null : reference.get();
            if (handle != null && handle.getEntityId() == initial.id()) return handle;
            var type = org.bukkit.Registry.ENTITY_TYPE.get(org.bukkit.NamespacedKey.fromString(initial.type()));
            if (type == null) type = EntityType.UNKNOWN;
            Class<? extends Entity> entityClass = type.getEntityClass();
            if (entityClass == null) entityClass = Entity.class;
            handle = adapter(entityClass, entityHandler(initial, type));
            cacheEntity(initial.uuid(), handle);
            return handle;
        }
    }

    private static Component componentName(Object input) {
        if (input == null || input instanceof Component) return (Component) input;
        var legacy = (String) input;
        var converted = CraftChatMessage.fromStringOrNull(legacy.substring(0, Math.min(256, legacy.length())));
        return converted == null ? null : PaperAdventure.asAdventure(converted);
    }

    private static String legacyName(Component name) {
        return name == null ? null : CraftChatMessage.fromComponent(PaperAdventure.asVanilla(name));
    }

    private static int flagField(String name) {
        return switch (name) {
            case "setCustomNameVisible" -> 1;
            case "setGlowing" -> 2;
            case "setSilent" -> 3;
            case "setInvulnerable" -> RustApiBridge.INVULNERABLE;
            case "setGravity" -> RustApiBridge.GRAVITY;
            case "setPersistent" -> RustApiBridge.PERSISTENT;
            case "setAI" -> RustApiBridge.AI;
            case "setCollidable" -> RustApiBridge.COLLIDABLE;
            case "setCanPickupItems" -> RustApiBridge.PICKUP;
            case "setRemoveWhenFarAway" -> RustApiBridge.DESPAWN;
            default -> throw new IllegalArgumentException(name);
        };
    }

    private static void rotate(Location at, Object[] args) {
        float yaw = angle(args[0], at.getYaw()), pitch = angle(args[1], at.getPitch());
        NumberConversions.checkFinite(yaw, "yaw not finite");
        NumberConversions.checkFinite(pitch, "pitch not finite");
        at.setYaw(Location.normalizeYaw(yaw));
        at.setPitch(Location.normalizePitch(pitch));
    }

    private static float angle(Object value, float current) {
        return value instanceof io.papermc.paper.math.Angle angle
            ? angle.degrees() + (angle.relative() ? current : 0) : (float) value;
    }

    // The mounted rule bridge retains the session that owns this world.
    private static final java.lang.invoke.VarHandle RULE_HOST = ruleHost();

    private static java.lang.invoke.VarHandle ruleHost() {
        try {
            var lookup = MethodHandles.privateLookupIn(RuleBridge.class, MethodHandles.lookup());
            return lookup.findVarHandle(RuleBridge.class, "host", LiveHost.class);
        } catch (ReflectiveOperationException failure) {
            throw new IllegalStateException("Cannot access world event context", failure);
        }
    }

    LiveHost host() {
        return rules == null ? null : (LiveHost) RULE_HOST.get(rules);
    }

    private static void withOwner(Entity entity, LiveHost host, Runnable action) {
        var previous = host == null ? null : host.enterEvent(true);
        var previousMob = MobSnapshot.current.get();
        if (entity instanceof Mob mob) MobSnapshot.current.set(mob);
        try {
            action.run();
        } finally {
            if (previousMob == null) MobSnapshot.current.remove();
            else MobSnapshot.current.set(previousMob);
            if (host != null) host.leaveEvent(previous);
        }
    }

    private InvocationHandler entityHandler(RustApiBridge.EntityView initial, EntityType entityType) {
        var lastDamage = new AtomicReference<EntityDamageEvent>();
        var binding = new AtomicReference<>(new EntityBinding(this, initial));
        var dropChances = new EntityAdapterDefaults.DropChances();
        return (proxy, method, args) -> {
            var currentBinding = binding.get();
            var level = currentBinding.level();
            var view = currentBinding.view();
            int dimension = level.dimension;
            String methodName = method.getName();
            if (entityType == EntityType.FISHING_BOBBER) {
                var eventView = FishingEvents.eventView(proxy);
                if (eventView != null) return FishingEvents.invoke(eventView, method, args);
            }
            if (entityType == EntityType.FISHING_BOBBER && (FishingEvents.HookSettings.supports(methodName)
                    || methodName.equals("getShooter") || methodName.equals("getOwnerUniqueId")
                    || methodName.equals("retrieve") || methodName.equals("remove"))) {
                return level.liveFishing((Entity) proxy, method, args);
            }
            return switch (method.getName()) {
                case "getEntityId" -> view.id();
                case "getUniqueId" -> view.uuid();
                case "getPersistentDataContainer", "getPersistentDataView" -> level.entityPersistentData((Entity) proxy);
                case "getType" -> entityType;
                case "getWorld" -> level.world;
                case "isEffect" -> view.flag(4);
                case "remove" -> {
                    if (level.currentEntity(view) != null) {
                        int result = api.removeEntity(dimension, view.id());
                        checkEntityWrite(result);
                    }
                    yield null;
                }
                case "isDead" -> MobDeathEvents.isDying(proxy) || level.currentEntity(view) == null;
                case "isValid" -> level.currentEntity(view) != null;
                case "getLocation" -> entityLocation(level.entityLocation(level.currentOrInitial(view)), args);
                case "getBoundingBox" -> entityBounds(level.currentOrInitial(view));
                case "getDamage", "isCritical", "getPickupStatus", "getPierceLevel", "getYield", "isIncendiary" -> {
                    if (!(proxy instanceof AbstractArrow || proxy instanceof org.bukkit.entity.Fireball))
                        yield EntityAdapterDefaults.read(proxy, method, args);
                    var row = api.livingView(dimension, view.id(), RustApiBridge.PROJECTILE_PROPERTIES);
                    if (row == null) throw new IllegalStateException("Projectile is unavailable");
                    yield switch (method.getName()) {
                        case "getDamage" -> row.getDouble();
                        case "isCritical" -> row.get(8) != 0;
                        case "getPickupStatus" -> AbstractArrow.PickupStatus.values()[row.get(9)];
                        case "getPierceLevel" -> (int) row.get(10);
                        case "getYield" -> row.getFloat();
                        case "isIncendiary" -> row.get(4) != 0;
                        default -> throw new UnsupportedOperationException(method.toString());
                    };
                }
                case "getVelocity", "getPower", "getDirection", "getAcceleration" -> {
                    if (!method.getName().equals("getVelocity") && !(proxy instanceof org.bukkit.entity.Fireball))
                        yield EntityAdapterDefaults.read(proxy, method, args);
                    var current = level.currentOrInitial(view);
                    yield new Vector(current.vx(), current.vy(), current.vz());
                }
                case "setRotation" -> {
                    checkEntityWrite(api.checkEntityOwner(dimension, view.id()));
                    var current = level.currentEntity(view);
                    if (current == null) throw new IllegalStateException("Entity is no longer live");
                    var at = level.entityLocation(current);
                    rotate(at, args);
                    if (current.yaw() != at.getYaw() || current.pitch() != at.getPitch()) {
                        if (Float.isFinite(current.maxHealth())) {
                            api.editLiving(dimension, view.id(), RustApiBridge.ROTATION, 0, at.getYaw() + " " + at.getPitch());
                        } else {
                            checkEntityWrite(api.teleportEntity(dimension, view.id(), at.getX(), at.getY(), at.getZ(),
                                at.getYaw(), at.getPitch()));
                        }
                    }
                    yield null;
                }
                case "isVisibleByDefault" -> !(level.host() instanceof PluginLauncher launcher)
                    || launcher.visibility.mobDefault(view.uuid());
                case "setVisibleByDefault" -> {
                    if (!(proxy instanceof Mob mob) || !(level.host() instanceof PluginLauncher launcher))
                        throw new UnsupportedOperationException(method.toString());
                    checkEntityWrite(api.checkMobOwner(dimension, view.id()));
                    withOwner(mob, launcher, () -> launcher.visibility.setMobDefault(mob, (boolean) args[0]));
                    yield null;
                }
                case "setVelocity" -> {
                    Preconditions.checkArgument(args[0] != null, "velocity");
                    var velocity = (Vector) args[0];
                    velocity.checkFinite();
                    yield api.editLiving(dimension, view.id(), RustApiBridge.MOTION, 0,
                        velocity.getX() + " " + velocity.getY() + " " + velocity.getZ());
                }
                case "hasGravity" -> !level.currentOrInitial(view).flag(5);
                case "hasAI" -> !level.currentOrInitial(view).flag(6);
                case "isPersistent" -> !Float.isFinite(view.maxHealth()) || api.livingState(dimension, view.id()).flag(1);
                case "isCollidable" -> api.livingState(dimension, view.id()).flag(2);
                case "getCanPickupItems" -> api.livingState(dimension, view.id()).flag(3);
                case "getRemoveWhenFarAway" -> api.livingState(dimension, view.id()).flag(4);
                case "getNoDamageTicks" -> api.livingState(dimension, view.id()).ticks();
                case "getMaximumNoDamageTicks" -> api.livingState(dimension, view.id()).maximum();
                case "getLastDamage" -> api.livingState(dimension, view.id()).last();
                case "getAbsorptionAmount" -> api.livingState(dimension, view.id()).absorption();
                case "setGravity", "setPersistent", "setAI", "setCollidable", "setCanPickupItems", "setRemoveWhenFarAway" ->
                    api.editLiving(dimension, view.id(), flagField(method.getName()), (boolean) args[0] ? 1 : 0, null);
                case "setNoDamageTicks", "setMaximumNoDamageTicks" -> api.editLiving(dimension, view.id(),
                    method.getName().equals("setNoDamageTicks") ? RustApiBridge.IMMUNITY : RustApiBridge.MAX_IMMUNITY, (int) args[0], null);
                case "setLastDamage", "setAbsorptionAmount" -> api.editAmount(dimension, view.id(),
                    method.getName().equals("setLastDamage") ? RustApiBridge.LAST_DAMAGE : RustApiBridge.ABSORPTION, (double) args[0]);
                case "setPose", "setTicksLived", "setRemainingAir", "setMaximumAir", "setGliding" -> {
                    checkEntityWrite(api.checkEntityOwner(dimension, view.id()));
                    throw new UnsupportedOperationException("Native entity edit unavailable: " + method.getName());
                }
                case "teleport" -> throw new UnsupportedOperationException("Use teleportAsync for region-threaded worlds");
                case "teleportAsync" -> level.teleportAsync((Entity) proxy, binding, currentBinding, (Location) args[0],
                    args.length < 2 || method.getParameterTypes()[1] != TeleportCause.class
                        ? TeleportCause.PLUGIN : Objects.requireNonNullElse((TeleportCause) args[1], TeleportCause.UNKNOWN));
                case "getEquipment" -> {
                    if (Float.isNaN(view.maxHealth()) && entityType != EntityType.ARMOR_STAND) {
                        throw new UnsupportedOperationException(method.toString());
                    }
                    yield equipment((LivingEntity) proxy, binding, dropChances);
                }
                case "getHealth" -> {
                    if (MobDeathEvents.isDying(proxy)) yield 0.0;
                    var current = level.currentEntity(view);
                    float health = current == null ? view.health() : current.health();
                    if (Float.isNaN(health)) throw new UnsupportedOperationException(method.toString());
                    yield current == null ? 0.0 : (double) health;
                }
                case "getMaxHealth" -> {
                    var current = level.currentOrInitial(view);
                    if (!Float.isFinite(current.maxHealth())) yield EntityAdapterDefaults.read(proxy, method, args);
                    yield (double) current.maxHealth();
                }
                case "getAttribute" -> Float.isFinite(view.maxHealth())
                    ? EntityAdapterDefaults.liveAttribute((LivingEntity) proxy, (org.bukkit.attribute.Attribute) args[0], api,
                        () -> binding.get().level().dimension)
                    : EntityAdapterDefaults.read(proxy, method, args);
                case "setMaxHealth" -> EntityAdapterDefaults.setMaxHealth((LivingEntity) proxy, (double) args[0]);
                case "resetMaxHealth" -> EntityAdapterDefaults.setMaxHealth((LivingEntity) proxy,
                    org.bukkit.attribute.Attribute.MAX_HEALTH.getDefaultValue());
                case "setHealth" -> {
                    checkEntityWrite(api.checkMobOwner(dimension, view.id()));
                    var current = level.currentOrInitial(view);
                    double health = (double) args[0];
                    double max = current.maxHealth();
                    if (!(health >= 0 && health <= max)) {
                        throw new IllegalArgumentException("Health value (%s) must be between 0 and %s. (attribute base value: %s)"
                            .formatted((float) health, max, current.baseHealth()));
                    }
                    checkEntityWrite(api.setMobHealth(dimension, view.id(), health));
                    yield null;
                }
                case "getLastDamageCause" -> lastDamage.get();
                case "setLastDamageCause" -> {
                    lastDamage.set((EntityDamageEvent) args[0]);
                    yield null;
                }
                case "damage" -> {
                    double amount = (double) args[0];
                    if (!Double.isFinite(amount)) throw new IllegalArgumentException("Damage must be finite");
                    checkEntityWrite(api.checkMobOwner(dimension, view.id()));
                    boolean typed = args.length == 2 && method.getParameterTypes()[1] == org.bukkit.damage.DamageSource.class;
                    Entity actor = !typed && args.length == 2 ? (Entity) args[1] : null;
                    var source = typed ? (org.bukkit.damage.DamageSource) args[1] : CommandBridge.damageSource(actor);
                    if (EntityAdapterDefaults.invulnerableTo((Entity) proxy, source)) yield null;
                    var event = CommandBridge.fireDamage(org.bukkit.Bukkit.getPluginManager(), (Entity) proxy, amount, source, actor);
                    double damage = event.getFinalDamage();
                    if (!event.isCancelled() && Double.isFinite(damage) && damage > 0.0
                        && level.currentEntity(view) != null) {
                        var previous = lastDamage.getAndSet(event);
                        try {
                            int status = api.editEntity(dimension, view.id(), RustApiBridge.DAMAGE, 0,
                                CommandBridge.damagePayload(source, actor, damage));
                            if (status == 0) lastDamage.compareAndSet(event, previous);
                            else checkEntityWrite(status);
                        } catch (RuntimeException | Error error) {
                            lastDamage.compareAndSet(event, previous);
                            throw error;
                        }
                    }
                    yield null;
                }
                case "getPickupDelay" -> {
                    var row = api.livingView(dimension, view.id(), RustApiBridge.ITEM_PICKUP_DELAY);
                    if (row == null) throw new IllegalStateException("Item is unavailable");
                    yield (int) row.getShort();
                }
                case "getItemStack" -> {
                    var payload = level.currentOrInitial(view).item();
                    if (payload.length == 0) throw new IllegalStateException("Live item stack is unavailable");
                    yield decodeStack(payload);
                }
                case "customName", "getCustomName", "setCustomName" -> {
                    if (args == null) {
                        var name = level.currentOrInitial(view).customName();
                        yield method.getName().equals("customName") ? name : legacyName(name);
                    }
                    var name = componentName(args[0]);
                    checkEntityWrite(api.editEntity(dimension, view.id(), RustApiBridge.COMPONENT_NAME, -1,
                        name == null ? null : AdventureComponents.hex(name, 16383)));
                    yield null;
                }
                case "isCustomNameVisible" -> level.currentOrInitial(view).flag(0);
                case "isGlowing" -> level.currentOrInitial(view).flag(1);
                case "isSilent" -> level.currentOrInitial(view).flag(2);
                case "isInvulnerable", "isMarkedInvulnerable" -> level.currentOrInitial(view).flag(3);
                case "setCustomNameVisible", "setGlowing", "setSilent", "setInvulnerable" -> {
                    int field = flagField(method.getName());
                    checkEntityWrite(api.editEntity(dimension, view.id(), field, (boolean) args[0] ? 1 : 0, null));
                    yield null;
                }
                default -> EntityAdapterDefaults.read(proxy, method, args);
            };
        };
    }

    private RustApiBridge.EntityView currentEntity(RustApiBridge.EntityView initial) {
        var views = api.entityViews(dimension, initial.id());
        return !views.isEmpty() && views.getFirst().uuid().equals(initial.uuid()) ? views.getFirst() : null;
    }

    private RustApiBridge.EntityView currentOrInitial(RustApiBridge.EntityView initial) {
        return Objects.requireNonNullElse(currentEntity(initial), initial);
    }

    static void checkEntityWrite(int status) {
        if (status == -2) throw new IllegalStateException("Not on entity owner");
        if (status <= 0) throw new UnsupportedOperationException("Entity edit is unavailable");
    }

    private CompletableFuture<Boolean> teleportAsync(Entity entity,
            AtomicReference<EntityBinding> binding, EntityBinding source, Location location, TeleportCause cause) {
        Preconditions.checkArgument(location != null, "location cannot be null");
        var target = location.clone();
        Preconditions.checkArgument(target.getWorld() != null, "Target world cannot be null");
        target.checkFinite();
        var initial = source.view();
        var origin = new AtomicReference<Location>();
        var host = host();
        return api.teleportEntityAsync(dimension, initial, run -> withOwner(entity, host, run), () -> {
            var current = currentEntity(initial);
            if (current == null || binding.get() != source || mounted.level(target.getWorld()) == null) return null;
            var from = entityLocation(current);
            origin.set(from);
            var manager = Bukkit.getPluginManager();
            var canvas = new EntityTeleportAsyncEvent(entity, from.clone(), target.clone(), cause);
            manager.callEvent(canvas);
            if (canvas.isCancelled() || canvas.getTo() == null) return null;
            var edited = canvas.getTo().clone();
            if (edited.getWorld() == null) edited.setWorld(target.getWorld());
            edited.checkFinite();
            if (mounted.level(edited.getWorld()) == null || currentEntity(initial) == null || binding.get() != source)
                return null;

            // Preserve the host's Bukkit veto and pass along the Canvas edits.
            var event = new EntityTeleportEvent(entity, from.clone(), edited);
            manager.callEvent(event);
            var to = event.getTo();
            if (event.isCancelled() || to == null || mounted.level(to.getWorld()) == null
                    || binding.get() != source || currentEntity(initial) == null
                    || api.checkEntityOwner(dimension, initial.id()) != 1) return null;
            to.checkFinite();
            var destination = to.getWorld();
            int cx = to.getBlockX() >> 4, cz = to.getBlockZ() >> 4;
            return new RustApiBridge.EntityDestination(mounted.index(destination),
                to.getX(), to.getY(), to.getZ(), to.getYaw(), to.getPitch(),
                () -> mounted.owns(destination, cx, cz));
        }, (targetWorld, id) -> {
            var level = mounted.level(targetWorld.dimension());
            if (level == null) return null;
            var views = api.entityViews(targetWorld.dimension(), id);
            if (views.isEmpty() || !views.getFirst().uuid().equals(initial.uuid())) return null;
            var moved = new EntityBinding(level, views.getFirst());
            if (!binding.compareAndSet(source, moved)) return null;
            level.cacheEntity(initial.uuid(), entity);
            return () -> {
                // Completion callbacks can remove or teleport the entity again.
                if (binding.get() != moved || api.checkEntityOwner(level.dimension, id) != 1
                        || level.currentEntity(moved.view()) == null) return;
                var to = new Location(level.world, targetWorld.x(), targetWorld.y(), targetWorld.z(),
                    targetWorld.yaw(), targetWorld.pitch());
                Bukkit.getPluginManager().callEvent(new EntityPostTeleportAsyncEvent(entity, origin.get(), to, cause));
            };
        });
    }

    static ItemStack decodeStack(byte[] bytes) {
        var buffer = new net.minecraft.network.RegistryFriendlyByteBuf(
            io.netty.buffer.Unpooled.wrappedBuffer(bytes), CraftRegistry.getMinecraftRegistry());
        try {
            var stack = net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.decode(buffer);
            if (buffer.isReadable()) throw new IllegalStateException("Extra item stack bytes");
            return CraftItemStack.asBukkitCopy(stack);
        } finally {
            buffer.release();
        }
    }

    ItemStack sulfurBodyItem(org.bukkit.entity.SulfurCube cube) {
        var views = api.entityViews(dimension, cube.getEntityId());
        if (views.isEmpty()) return ItemStack.empty();
        var view = views.getFirst();
        return view.uuid().equals(cube.getUniqueId()) && view.item().length != 0
            ? decodeStack(view.item()) : ItemStack.empty();
    }

    private static int equipmentSlot(EquipmentSlot slot) {
        Preconditions.checkArgument(slot != null, "slot must not be null");
        return switch (slot) {
            case HAND -> 0;
            case OFF_HAND -> 1;
            case FEET -> 2;
            case LEGS -> 3;
            case CHEST -> 4;
            case HEAD -> 5;
            case BODY, SADDLE -> -1;
        };
    }

    private EntityEquipment equipment(LivingEntity holder,
            AtomicReference<EntityBinding> binding, EntityAdapterDefaults.DropChances dropChances) {
        return adapter(EntityEquipment.class, (proxy, method, args) -> {
            var current = binding.get();
            var level = current.level();
            int id = current.view().id();
            return switch (method.getName()) {
                case "getHolder" -> holder;
                case "getItem" -> {
                    int slot = equipmentSlot((EquipmentSlot) args[0]);
                    yield slot < 0 ? null : level.readEquipment(id, slot);
                }
                case "setItem" -> {
                    int slot = equipmentSlot((EquipmentSlot) args[0]);
                    if (slot >= 0) level.writeEquipment(id, slot, (ItemStack) args[1]);
                    yield null;
                }
                case "getArmorContents" -> new ItemStack[] {
                    level.readEquipment(id, 2), level.readEquipment(id, 3), level.readEquipment(id, 4), level.readEquipment(id, 5)
                };
                case "setArmorContents" -> {
                    var armor = (ItemStack[]) args[0];
                    for (int i = 0; i < 4; i++) level.writeEquipment(id, i + 2, armor != null && i < armor.length ? armor[i] : null);
                    yield null;
                }
                case "clear" -> {
                    for (int slot = 0; slot < 6; slot++) level.writeEquipment(id, slot, null);
                    yield null;
                }
                default -> {
                    if (method.getName().endsWith("DropChance")) yield dropChances.invoke(method.getName(), args);
                    int slot = switch (method.getName()) {
                        case "getItemInHand", "setItemInHand", "getItemInMainHand", "setItemInMainHand" -> 0;
                        case "getItemInOffHand", "setItemInOffHand" -> 1;
                        case "getBoots", "setBoots" -> 2;
                        case "getLeggings", "setLeggings" -> 3;
                        case "getChestplate", "setChestplate" -> 4;
                        case "getHelmet", "setHelmet" -> 5;
                        default -> throw new UnsupportedOperationException(method.toString());
                    };
                    if (args == null) yield level.readEquipment(id, slot);
                    level.writeEquipment(id, slot, (ItemStack) args[0]);
                    yield null;
                }
            };
        });
    }

    private ItemStack readEquipment(int id, int slot) {
        return decodeStack(api.mobEquipment(dimension, id, slot));
    }

    private void writeEquipment(int id, int slot, ItemStack item) {
        checkEntityWrite(api.writeMobEquipment(dimension, id, slot,
            PlayerInventoryView.stackPayload(CraftItemStack.asNMSCopy(item))));
    }

    private Location entityLocation(Location at, Object[] args) {
        if (args == null) return at.clone();
        var output = (Location) args[0];
        if (output != null) {
            output.setWorld(world);
            output.set(at.getX(), at.getY(), at.getZ());
            output.setYaw(at.getYaw());
            output.setPitch(at.getPitch());
        }
        return output;
    }

    static <T> T adapter(Class<T> type, InvocationHandler operation) {
        return type.cast(Proxy.newProxyInstance(type.getClassLoader(), new Class<?>[] { type },
            (proxy, method, args) -> switch (method.getName()) {
                case "hashCode" -> System.identityHashCode(proxy);
                case "equals" -> proxy == args[0];
                case "toString" -> "Rust " + type.getSimpleName();
                default -> operation.invoke(proxy, method, args);
            }));
    }

    private void requireLive() {
        if (!live) throw new UnsupportedOperationException("This operation requires a live world");
    }

    private boolean addPluginChunkTicket(int x, int z, Plugin plugin) {
        Preconditions.checkArgument(plugin != null, "null plugin");
        requireLive();
        synchronized (mounted) {
            Preconditions.checkArgument(plugin.isEnabled(), "plugin is not enabled");
            return api.chunkTicket(dimension, x, z, RustApiBridge.ChunkTicketOperation.ADD, mounted.ticketId(plugin, true));
        }
    }

    private Collection<Plugin> pluginChunkTickets(int x, int z) {
        return api.chunkTicketRows(dimension, x, z, RustApiBridge.ChunkTicketRows.AT_CHUNK)
            .stream().map(row -> mounted.ticketOwner(row.plugin()))
            .sorted(java.util.Comparator.comparing(Plugin::getName)).toList();
    }

    private boolean isChunkForceLoaded(int x, int z) {
        requireLive();
        MountedWorlds.requireGlobal("Cannot read force-loaded chunk off global region");
        return api.chunkForce(dimension, x, z, RustApiBridge.ChunkForceOperation.QUERY);
    }

    private void setChunkForceLoaded(int x, int z, boolean forced) {
        requireLive();
        MountedWorlds.requireGlobal("Cannot modify force-loaded chunks off global region");
        api.chunkForce(dimension, x, z, forced ? RustApiBridge.ChunkForceOperation.SET : RustApiBridge.ChunkForceOperation.CLEAR);
    }

    private long readSetting(int field) {
        return worldOperation(RustApiBridge.WorldOperation.SETTINGS, BlockPos.ZERO, field, new byte[0]).rows().getLong();
    }

    private void writeSetting(int field, long value) {
        requireLive();
        MountedWorlds.requireGlobal("Cannot modify world settings off the global region");
        worldOperation(RustApiBridge.WorldOperation.SETTINGS, BlockPos.ZERO, field,
            ByteBuffer.allocate(Long.BYTES).putLong(value).array());
    }

    private Chunk chunk(int x, int z) throws Throwable {
        if (!live) checked((int) chunkAt.invokeExact(x, z));
        else if (!api.worldChunkSync(dimension, x, z, RustApiBridge.SyncChunk.GET)) {
            throw new IllegalStateException("Chunk could not be generated");
        }
        return chunkView(x, z);
    }

    private boolean isChunkLoaded(int x, int z) throws Throwable {
        return live ? api.worldChunkLoaded(dimension, x, z) : (int) chunkAt.invokeExact(x, z) >= 0;
    }

    private ChunkGenerationState residentGenerationState(int x, int z, ChunkGenerationState diskState) {
        // Rust can have a full column that hasn't been written to its region file yet.
        return diskState == ChunkGenerationState.NOT_GENERATED && api.worldChunkGenerated(dimension, x, z)
            ? ChunkGenerationState.GENERATED : diskState;
    }

    private boolean loadChunk(int x, int z, boolean generate) {
        if (!live) return world.isChunkLoaded(x, z);
        return api.worldChunkSync(dimension, x, z,
            generate ? RustApiBridge.SyncChunk.LOAD_GENERATE : RustApiBridge.SyncChunk.LOAD_EXISTING);
    }

    private void requestChunk(int x, int z, boolean generate, boolean urgent,
                              java.util.function.Consumer<? super Chunk> complete) {
        mounted.chunkAsync(dimension, x, z, generate, urgent, loaded -> {
            // Failed or rejected requests can complete on the submitting or
            // terrain thread. Only the destination region may expose a live chunk.
            complete.accept(loaded && mounted.owns(world, x, z) ? chunkView(x, z) : null);
        });
    }

    private void loadChunksAsync(int x1, int z1, int x2, int z2, boolean urgent, Runnable callback) {
        if (mounted == null) {
            callback.run();
            return;
        }
        int minX = Math.min(x1, x2), maxX = Math.max(x1, x2);
        int minZ = Math.min(z1, z2), maxZ = Math.max(z1, z2);
        var remaining = new AtomicLong(Math.multiplyExact((long) maxX - minX + 1, (long) maxZ - minZ + 1));
        for (long x = minX; x <= maxX; x++) {
            for (long z = minZ; z <= maxZ; z++) {
                mounted.chunkAsync(dimension, (int) x, (int) z, true, urgent, ignored -> {
                    if (remaining.decrementAndGet() == 0) callback.run();
                });
            }
        }
    }

    private Collection<Player> playersSeeingChunk(int x, int z) {
        if (!world.isChunkLoaded(x, z)) return List.of();
        var viewers = new ArrayList<Player>();
        for (var player : world.getPlayers()) {
            try {
                var at = player.getLocation();
                if (at.getWorld() != world) continue;
                int distance = player.getSendViewDistance();
                if (distance <= 0 && distances != null) distance = world.getSendViewDistance();
                if (Math.abs((long) (at.getBlockX() >> 4) - x) <= distance
                    && Math.abs((long) (at.getBlockZ() >> 4) - z) <= distance) {
                    viewers.add(player);
                }
            } catch (IllegalStateException disconnected) {
                // A player can leave after getPlayers() takes its snapshot.
            }
        }
        return viewers;
    }

    ByteBuffer ownedChunkSnapshot(int x, int z, boolean biomes) {
        // The native snapshot can load a column for callers outside the tick
        // threads. These queries must only inspect already-owned terrain.
        if (!live || !world.isChunkLoaded(x, z) || !Bukkit.isOwnedByCurrentRegion(world, x, z)) return null;
        int cells = (world.getMaxHeight() - world.getMinHeight()) * 256;
        try {
            return api.chunkSnapshot(dimension, x, z, biomes ? 1 : 0, cells * 4 + (biomes ? cells / 16 : 0));
        } catch (IllegalStateException unavailable) {
            return null;
        }
    }

    @SuppressWarnings("unchecked")
    private ChunkSnapshot emptyChunkSnapshot(int x, int z, boolean includeBiomes) throws ReflectiveOperationException {
        int minY = world.getMinHeight(), height = world.getMaxHeight() - minY;
        int sections = height >> 4;
        var factory = net.minecraft.world.level.chunk.PalettedContainerFactory.create(CraftRegistry.getMinecraftRegistry());
        var emptyColumn = new ProtoChunk(new net.minecraft.world.level.ChunkPos(x, z), UpgradeData.EMPTY,
            LevelHeightAccessor.create(minY, height), factory, null);
        var blocks = (PalettedContainer<BlockState>[]) new PalettedContainer<?>[sections];
        var sky = new byte[sections][];
        var emitted = new byte[sections][];
        var empty = new boolean[sections];
        var fullSky = new byte[2048];
        var dark = new byte[2048];
        if (dimension == 0) Arrays.fill(fullSky, (byte) 0xff);
        Arrays.fill(blocks, factory.createForBlockStates());
        Arrays.fill(sky, fullSky);
        Arrays.fill(emitted, dark);
        Arrays.fill(empty, true);
        PalettedContainerRO<Holder<net.minecraft.world.level.biome.Biome>>[] biomes = null;
        if (includeBiomes) {
            biomes = (PalettedContainerRO<Holder<net.minecraft.world.level.biome.Biome>>[]) new PalettedContainerRO<?>[sections];
            var data = ownedChunkSnapshot(x, z, true);
            var fallback = defaultBiome();
            var registry = CraftRegistry.getMinecraftRegistry(Registries.BIOME);
            if (data != null) data.position(height * 256 * Integer.BYTES);
            for (int section = 0; section < sections; section++) {
                var palette = new PalettedContainer<>(fallback, factory.biomeStrategy());
                if (data != null) {
                    for (int i = 0; i < 64; i++) {
                        palette.set(i & 3, i >> 4, (i >> 2) & 3, registry.get(data.getInt()).orElse(fallback));
                    }
                }
                biomes[section] = palette;
            }
        }
        // The Canvas factory synchronously fetches terrain. Its snapshot
        // constructor can instead use detached palettes and a blank heightmap.
        var constructor = CraftChunkSnapshot.class.getDeclaredConstructor(int.class, int.class, int.class, int.class,
            int.class, String.class, net.kyori.adventure.key.Key.class, long.class, PalettedContainer[].class,
            byte[][].class, byte[][].class, boolean[].class, Heightmap.class, PalettedContainerRO[].class);
        constructor.setAccessible(true);
        return constructor.newInstance(x, z, minY, world.getMaxHeight() - 1, world.getSeaLevel(), world.getName(),
            world.getKey(), world.getFullTime(), blocks, sky, emitted, empty,
            new Heightmap(emptyColumn, Heightmap.Types.MOTION_BLOCKING), biomes);
    }

    private int tileEntityCount(boolean tickable) {
        int count = 0;
        var tickers = new HashMap<BlockState, Boolean>();
        for (var chunk : world.getLoadedChunks()) {
            var data = ownedChunkSnapshot(chunk.getX(), chunk.getZ(), false);
            if (data == null) continue;
            while (data.hasRemaining()) {
                var state = net.minecraft.world.level.block.Block.stateById(data.getInt());
                if (state.hasBlockEntity() && (!tickable || tickers.computeIfAbsent(state, this::hasBlockEntityTicker))) count++;
            }
        }
        return count;
    }

    private boolean hasBlockEntityTicker(BlockState state) {
        var level = ((org.bukkit.craftbukkit.CraftWorld) world).getHandle();
        for (BlockEntityType<?> type : BuiltInRegistries.BLOCK_ENTITY_TYPE) {
            if (type.isValid(state) && state.getTicker(level, type) != null) return true;
        }
        return false;
    }

    private List<org.bukkit.block.BlockState> tileEntities(int x, int z, Predicate<? super Block> filter, boolean detach) {
        var result = new ArrayList<org.bukkit.block.BlockState>();
        var data = ownedChunkSnapshot(x, z, false);
        if (data == null) return result;
        int minY = world.getMinHeight();
        for (int i = 0; data.hasRemaining(); i++) {
            var state = net.minecraft.world.level.block.Block.stateById(data.getInt());
            if (!state.hasBlockEntity()) continue;
            var target = block((x << 4) + (i & 15), minY + (i >> 8), (z << 4) + ((i >> 4) & 15));
            if (!filter.test(target)) continue;
            try {
                result.add(target.getState(detach));
            } catch (UnsupportedOperationException unavailable) {
                result.add(tileStates.create(target, state, detach, false, null, null, null));
            } catch (IllegalStateException retired) {
                // A predicate can retire the view before its state is collected.
            }
        }
        return result;
    }

    private org.bukkit.ChunkSnapshot chunkSnapshot(int x, int z, boolean heights, boolean biomes, boolean light) {
        requireLive();
        int minY = world.getMinHeight(), maxY = world.getMaxHeight();
        int cells = (maxY - minY) * 256;
        int biomeOffset = cells * (light ? 5 : 4);
        var data = api.chunkSnapshot(dimension, x, z, (biomes ? 1 : 0) | (light ? 2 : 0),
            biomeOffset + (biomes ? cells / 16 : 0));
        var states = new net.minecraft.world.level.block.state.BlockState[cells];
        var present = new java.util.HashSet<net.minecraft.world.level.block.state.BlockState>();
        var empty = new boolean[(maxY - minY) >> 4];
        Arrays.fill(empty, true);
        var highest = heights ? new int[256] : null;
        if (heights) Arrays.fill(highest, minY - 1);
        var opaque = net.minecraft.world.level.levelgen.Heightmap.Types.MOTION_BLOCKING.isOpaque();
        for (int i = 0; i < cells; i++) {
            var state = net.minecraft.world.level.block.Block.stateById(data.getInt());
            states[i] = state;
            present.add(state);
            if (!state.isAir()) empty[i >> 12] = false;
            if (heights && opaque.test(state)) highest[i & 255] = minY + (i >> 8);
        }
        var biomeRegistry = CraftRegistry.getMinecraftRegistry().lookupOrThrow(
            net.minecraft.core.registries.Registries.BIOME);
        var snapshotBiomes = new ArrayList<net.minecraft.core.Holder<net.minecraft.world.level.biome.Biome>>();
        var presentBiomes = new java.util.HashSet<Biome>();
        if (biomes) {
            for (int offset = biomeOffset; offset < data.capacity(); offset += 4) {
                var holder = biomeRegistry.get(data.getInt(offset)).orElseThrow();
                snapshotBiomes.add(holder);
                presentBiomes.add(CraftBiome.minecraftHolderToBukkit(holder));
            }
        }
        String name = world.getName();
        var key = world.getKey();
        int sea = world.getSeaLevel();
        long captured = world.getFullTime();
        return adapter(org.bukkit.ChunkSnapshot.class, (proxy, method, args) -> {
            switch (method.getName()) {
                case "getX": return x;
                case "getZ": return z;
                case "getWorldName": return name;
                case "getWorldKey": return key;
                case "getCaptureFullTime": return captured;
                case "isSectionEmpty": return empty[(int) args[0] - (minY >> 4)];
                case "contains":
                    if (args[0] instanceof BlockData block) return present.contains(((CraftBlockData) block).getState());
                    Preconditions.checkState(biomes, "Snapshot has no biome data");
                    return presentBiomes.contains(Objects.requireNonNull(args[0]));
                default: break;
            }
            int lx = (int) args[0], lz = (int) args[args.length - 1], y = args.length == 3 ? (int) args[1] : 0;
            Preconditions.checkArgument((lx | lz) >>> 4 == 0 && y >= minY && y < maxY, "Outside the chunk snapshot");
            int column = (lz << 4) | lx;
            int index = ((y - minY) << 8) | column;
            return switch (method.getName()) {
                case "getBlockType" -> states[index].getBukkitMaterial();
                case "getBlockData" -> states[index].asBlockData();
                case "getData" -> org.bukkit.craftbukkit.util.CraftMagicNumbers.toLegacyData(states[index]);
                case "getBlockSkyLight", "getBlockEmittedLight" -> {
                    Preconditions.checkState(light, "Snapshot has no light data");
                    int value = Byte.toUnsignedInt(data.get(4 * cells + index));
                    yield method.getName().equals("getBlockSkyLight") ? value >>> 4 : value & 15;
                }
                case "getHighestBlockYAt" -> {
                    Preconditions.checkState(heights, "Snapshot has no height map");
                    yield highest[column];
                }
                case "getBiome", "getRawBiomeTemperature" -> {
                    Preconditions.checkState(biomes, "Snapshot has no biome data");
                    int quart = (((y - minY) >> 2) << 4) | ((lz >> 2) << 2) | (lx >> 2);
                    var holder = snapshotBiomes.get(quart);
                    yield method.getName().equals("getBiome") ? CraftBiome.minecraftHolderToBukkit(holder)
                        : holder.value().getTemperature(new BlockPos((x << 4) | lx, y, (z << 4) | lz), sea);
                }
                default -> throw new UnsupportedOperationException(method.toString());
            };
        });
    }

    private Chunk chunkView(int x, int z) {
        return CraftHandles.chunk(x, z, levelHandle, (proxy, method, args) -> switch (method.getName()) {
            case "hashCode" -> (31 * world.hashCode() + x) * 31 + z;
            case "equals" -> proxy == args[0] || args[0] instanceof Chunk other
                && other.getWorld() == world && other.getX() == x && other.getZ() == z;
            case "toString" -> "CraftChunk{x=" + x + ", z=" + z + "}";
            case "getX" -> x;
            case "getZ" -> z;
            case "getChunkKey" -> Chunk.getChunkKey(x, z);
            case "getWorld", "getCraftWorld" -> world;
            case "getPersistentDataContainer" -> {
                requireLive();
                yield new LivePersistentData(api, RustApiBridge.PersistentHolder.CHUNK, dimension, x, z);
            }
            case "getChunkSnapshot" -> chunkSnapshot(x, z, args == null || (boolean) args[0],
                args != null && ((boolean) args[1] || (boolean) args[2]), args == null || args.length < 4 || (boolean) args[3]);
            case "isLoaded", "isEntitiesLoaded" -> world.isChunkLoaded(x, z);
            case "isGenerated" -> world.isChunkGenerated(x, z);
            case "isSlimeChunk" -> new Random((world.getSeed() + (long) x * x * 4987142L
                + (long) x * 5947611L + (long) z * z * 4392871L + (long) z * 389711L) ^ 987234911L)
                .nextInt(10) == 0;
            case "getInhabitedTime" -> inhabitedTimes.getOrDefault(Chunk.getChunkKey(x, z), 0L);
            case "setInhabitedTime" -> {
                long time = (long) args[0];
                Preconditions.checkArgument(time >= 0, "Inhabited time cannot be negative");
                long key = Chunk.getChunkKey(x, z);
                if (time == 0) inhabitedTimes.remove(key);
                else inhabitedTimes.put(key, time);
                yield null;
            }
            case "getLoadLevel" -> world.isChunkLoaded(x, z) ? Chunk.LoadLevel.ENTITY_TICKING : Chunk.LoadLevel.UNLOADED;
            case "getPlayersSeeingChunk" -> world.getPlayersSeeingChunk(x, z);
            case "getTileEntities" -> {
                if (args == null || args.length == 1) {
                    yield tileEntities(x, z, ignored -> true, args == null || (boolean) args[0])
                        .toArray(org.bukkit.block.BlockState[]::new);
                }
                @SuppressWarnings("unchecked")
                var filter = (Predicate<? super Block>) args[0];
                Preconditions.checkArgument(filter != null, "blockPredicate cannot be null");
                yield tileEntities(x, z, filter, (boolean) args[1]);
            }
            case "getStructures" -> args == null || args.length == 0
                ? world.getStructures(x, z) : world.getStructures(x, z, (Structure) args[0]);
            case "load" -> world.loadChunk(x, z, args == null || (boolean) args[0]);
            case "unload" -> world.unloadChunk(x, z, args == null || args.length == 0 || (boolean) args[0]);
            case "getEntities" -> {
                if (!live) throw new UnsupportedOperationException(method.toString());
                yield chunkEntities(x, z);
            }
            case "addPluginChunkTicket" -> world.addPluginChunkTicket(x, z, (Plugin) args[0]);
            case "removePluginChunkTicket" -> world.removePluginChunkTicket(x, z, (Plugin) args[0]);
            case "getPluginChunkTickets" -> world.getPluginChunkTickets(x, z);
            case "isForceLoaded" -> world.isChunkForceLoaded(x, z);
            case "setForceLoaded" -> {
                world.setChunkForceLoaded(x, z, (boolean) args[0]);
                yield null;
            }
            case "getBlock" -> {
                int lx = (int) args[0], y = (int) args[1], lz = (int) args[2];
                if ((lx | lz) >>> 4 != 0 || y < world.getMinHeight() || y >= world.getMaxHeight()) {
                    throw new IllegalArgumentException("Outside the chunk");
                }
                yield block((x << 4) + lx, y, (z << 4) + lz);
            }
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }

    private Entity[] chunkEntities(int x, int z) {
        var entities = new ArrayList<Entity>(playersById(api.playersInChunk(dimension, x, z)));
        for (var view : api.entityViewsInChunk(dimension, x, z)) {
            entities.add(entityHandle(view));
        }
        return entities.toArray(Entity[]::new);
    }

    private static org.bukkit.Location location(World world, int x, int y, int z, Object[] args) {
        if (args == null) return new org.bukkit.Location(world, x, y, z);
        var result = (org.bukkit.Location) args[0];
        if (result != null) {
            result.setWorld(world);
            result.set(x, y, z);
            result.setYaw(0);
            result.setPitch(0);
        }
        return result;
    }

    org.bukkit.block.BlockState snapshot(Block target, BlockState old) {
        return snapshot(target, old, false);
    }

    org.bukkit.block.BlockState snapshot(Block target, BlockState initial, boolean mutable) {
        return anchoredSnapshot(target, initial, mutable);
    }

    static org.bukkit.block.BlockState anchoredSnapshot(Block target, BlockState initial, boolean mutable) {
        var world = target.getWorld();
        var pos = new BlockPos(target.getX(), target.getY(), target.getZ());
        var state = new CraftBlockState(null, pos, initial) {};
        return adapter(org.bukkit.block.BlockState.class, (proxy, method, args) -> switch (method.getName()) {
            case "getX" -> pos.getX();
            case "getY" -> pos.getY();
            case "getZ" -> pos.getZ();
            case "getWorld" -> world;
            case "getLocation" -> location(world, pos.getX(), pos.getY(), pos.getZ(), args);
            case "getChunk" -> target.getChunk();
            case "getBlock" -> target;
            case "isPlaced" -> true;
            case "getType" -> state.getType();
            case "getBlockData" -> state.getBlockData();
            case "setType", "setBlockData" -> {
                if (!mutable) throw new UnsupportedOperationException(method.toString());
                if (args[0] instanceof Material type) state.setType(type);
                else state.setBlockData((BlockData) args[0]);
                yield null;
            }
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }

    private record Timers(int time, int fuel, int total, double speed) {}

    private Timers timers(Block target, BlockState initial) throws Throwable {
        try (var arena = Arena.ofConfined()) {
            var result = (MemorySegment) machine.invokeExact((SegmentAllocator) arena,
                target.getX(), target.getY(), target.getZ());
            int id = result.get(JAVA_INT, 0);
            if (id == -1) return null;
            checked(id);
            var current = net.minecraft.world.level.block.Block.stateById(id);
            if (net.minecraft.world.level.block.Block.getId(current) != id || !current.is(initial.getBlock())) {
                throw new IllegalStateException("Machine type changed");
            }
            return new Timers(result.get(JAVA_INT, 4), result.get(JAVA_INT, 8), result.get(JAVA_INT, 12),
                result.get(JAVA_DOUBLE, 16));
        }
    }

    private boolean useSnapshot(Object[] args) {
        if (args != null) return (boolean) args[0];
        int flags = RustApiBridge.configFlags(configFlags);
        if (flags < 0) throw new IllegalStateException("Unavailable live Canvas configuration");
        return (flags & RustApiBridge.TILE_ENTITY_SNAPSHOTS) != 0;
    }

    net.minecraft.nbt.CompoundTag tileFields(BlockPos pos, BlockState state) {
        int id = net.minecraft.world.level.block.Block.getId(state);
        return LivePersistentData.decode(api.tileData(dimension, pos.getX(), pos.getY(), pos.getZ(), id));
    }

    boolean writeTileSnapshot(BlockPos pos, int stateId, boolean force, boolean physics,
            net.minecraft.nbt.CompoundTag fields) {
        int mode = 4 | (force ? 1 : 0) | (physics ? 0 : 2);
        return api.writeTile(dimension, pos.getX(), pos.getY(), pos.getZ(), stateId, mode,
            LivePersistentData.encode(fields));
    }

    private org.bukkit.block.BlockState blockState(Block target, BlockState state, Object[] args) throws Throwable {
        boolean tile = state.hasBlockEntity() || state.getBlock() instanceof net.minecraft.world.level.block.BedBlock;
        boolean detached = tile && (!live || useSnapshot(args));
        var material = state.getBukkitMaterial();
        var container = live && BlockContainers.supports(material)
            ? new BlockContainers(api, dimension, target, state, detached) : null;
        var sign = live && BlockSigns.stateType(state) != null
            ? new BlockSigns(api, dimension, target, state, detached) : null;
        var pos = new BlockPos(target.getX(), target.getY(), target.getZ());
        return tileStates.create(target, state, detached, live, container, sign,
            live ? tileEventView(target, state, detached) : null,
            live && state.hasBlockEntity() && container == null && sign == null ? () -> tileFields(pos, state) : null,
            captured -> {
                if (!live) return;
                switch (captured) {
                    case org.bukkit.block.Furnace furnace -> {
                        var data = timers(target, state);
                        if (data != null) {
                            furnace.setBurnTime((short) data.fuel());
                            furnace.setCookTime((short) data.time());
                            furnace.setCookTimeTotal(data.total());
                            furnace.setCookSpeedMultiplier(data.speed());
                        }
                    }
                    case org.bukkit.block.BrewingStand stand -> {
                        var data = timers(target, state);
                        if (data != null) {
                            stand.setBrewingTime(data.time());
                            stand.setFuelLevel(data.fuel());
                            stand.setRecipeBrewTime(data.total());
                        }
                    }
                    case org.bukkit.block.Beacon beacon -> BlockTileStates.captureBeacon(captured, BeaconEvents.snapshot(target));
                    case org.bukkit.block.Campfire fire -> {
                        if (detached) BlockTileStates.captureCampfire(fire, CampfireEvents.snapshot(target));
                    }
                    default -> {}
                }
            });
    }

    private Supplier<? extends TileState> tileEventView(Block block, BlockState state, boolean detached) {
        Supplier<? extends TileState> source = switch (state.getBukkitMaterial()) {
            case CAMPFIRE, SOUL_CAMPFIRE -> () -> CampfireEvents.snapshot(block);
            case CRAFTER -> () -> CrafterEvents.snapshot(block);
            case DECORATED_POT -> () -> InteractEvents.pot(block);
            case CHISELED_BOOKSHELF -> () -> InteractEvents.shelf(block);
            case LECTERN -> () -> LecternEvents.snapshot(block);
            default -> state.getBlock() instanceof net.minecraft.world.level.block.ShelfBlock
                ? () -> InteractEvents.woodenShelf(block) : null;
        };
        if (!detached || source == null) return source;
        if (state.is(Blocks.CAMPFIRE) || state.is(Blocks.SOUL_CAMPFIRE)) return null;
        var snapshot = source.get();
        return () -> snapshot;
    }

    @SuppressWarnings("removal")
    private Block block(int x, int y, int z) {
        var pos = new BlockPos(x, y, z);
        var level = levelHandle;
        return CraftHandles.block(pos, level, (proxy, method, args) -> switch (method.getName()) {
            case "toString" -> "CraftBlock{pos=" + pos + "}";
            case "getPosition" -> pos;
            case "getLevel" -> level;
            case "getBlockState", "getNMS" -> read(x, y, z);
            case "getCraftWorld" -> world;
            case "equals" -> proxy == args[0] || args[0] instanceof Block other && world.equals(other.getWorld())
                && x == other.getX() && y == other.getY() && z == other.getZ();
            case "hashCode" -> pos.hashCode() ^ world.hashCode();
            case "getX" -> x;
            case "getY" -> y;
            case "getZ" -> z;
            case "getWorld" -> world;
            case "getLocation" -> location(world, x, y, z, args);
            case "getChunk" -> chunk(x >> 4, z >> 4);
            case "getBlockKey" -> Block.getBlockKey(x, y, z);
            case "getFace" -> blockFace(pos, (Block) args[0]);
            case "getBiome", "getComputedBiome" -> world.getBiome(x, y, z);
            case "getTemperature" -> world.getTemperature(x, y, z);
            case "getHumidity" -> world.getHumidity(x, y, z);
            case "getBlockSoundGroup" -> CraftSoundGroup.getSoundGroup(read(x, y, z).getSoundType());
            case "getSoundGroup" -> new com.destroystokyo.paper.block.CraftBlockSoundGroup(read(x, y, z).getSoundType());
            case "getCollisionShape" -> new CraftVoxelShape(read(x, y, z).getCollisionShape(blockReader, pos));
            case "getBoundingBox" -> {
                var shape = read(x, y, z).getShape(blockReader, pos);
                if (shape.isEmpty()) yield new BoundingBox();
                var bounds = shape.bounds();
                yield new BoundingBox(x + bounds.minX, y + bounds.minY, z + bounds.minZ,
                    x + bounds.maxX, y + bounds.maxY, z + bounds.maxZ);
            }
            case "getDestroySpeed" -> read(x, y, z).asBlockData()
                .getDestroySpeed((ItemStack) args[0], args.length == 2 && (boolean) args[1]);
            case "getBreakSpeed" -> breakSpeed(pos, read(x, y, z), (Player) args[0]);
            case "isPreferredTool" -> CraftBlockData.isPreferredTool(read(x, y, z), CraftItemStack.asNMSCopy((ItemStack) args[0]));
            case "isValidTool" -> !drops(pos, read(x, y, z), (ItemStack) args[0], null).isEmpty();
            case "getPistonMoveReaction" -> PistonMoveReaction.getById(read(x, y, z).getPistonPushReaction().ordinal());
            case "isEmpty" -> read(x, y, z).isAir();
            case "isBurnable" -> read(x, y, z).ignitedByLava();
            case "isBuildable" -> read(x, y, z).isSolid();
            case "isReplaceable" -> read(x, y, z).canBeReplaced();
            case "isSolid" -> read(x, y, z).is(net.minecraft.tags.BlockTags.BLOCKS_MOTION);
            case "isLiquid" -> read(x, y, z).liquid();
            case "isPassable" -> read(x, y, z).getCollisionShape(blockReader, pos).isEmpty();
            case "isCollidable" -> read(x, y, z).getBlock().hasCollision;
            case "isSuffocating" -> read(x, y, z).isSuffocating(blockReader, pos);
            case "canPlace" -> canPlace(pos, (BlockData) args[0]);
            case "getTranslationKey", "translationKey" -> read(x, y, z).getBlock().getDescriptionId();
            case "getLightLevel", "getLightFromSky", "getLightFromBlocks" -> {
                int emitted = read(x, y, z).getLightEmission();
                if (method.getName().equals("getLightFromBlocks")) yield (byte) emitted;
                int sky = skyLight(pos);
                yield (byte) (method.getName().equals("getLightFromSky") ? sky : Math.max(sky, emitted));
            }
            case "getBlockPower", "isBlockPowered", "isBlockIndirectlyPowered",
                 "isBlockFacePowered", "isBlockFaceIndirectlyPowered" -> {
                read(x, y, z);
                var face = args == null ? BlockFace.SELF : Objects.requireNonNull((BlockFace) args[0], "face");
                yield switch (method.getName()) {
                    case "isBlockPowered" -> blockReader.getDirectSignalTo(pos) > 0;
                    case "isBlockIndirectlyPowered" -> blockReader.hasNeighborSignal(pos);
                    case "isBlockFacePowered" -> blockReader.hasSignal(pos, redstoneDirection(face));
                    case "isBlockFaceIndirectlyPowered" -> isFaceIndirectlyPowered(pos, redstoneDirection(face));
                    default -> blockPower(pos, face);
                };
            }
            case "getDrops" -> drops(pos, read(x, y, z), args == null ? null : (ItemStack) args[0],
                args != null && args.length == 2 ? (Entity) args[1] : null);
            case "breakNaturally" -> breakNaturally(pos, args);
            // The Rust region loop owns scheduled ticks and growth. There is
            // no native entry point for a plugin to force an individual tick.
            case "applyBoneMeal" -> false;
            case "fluidTick", "randomTick", "tick" -> null;
            case "setBiome" -> {
                api.biome(dimension, x, y, z, biomeId((Biome) args[0]));
                yield null;
            }
            case "getType" -> read(x, y, z).getBukkitMaterial();
            case "getBlockData" -> read(x, y, z).asBlockData();
            case "getState" -> blockState((Block) proxy, read(x, y, z), args);
            case "getRelative" -> {
                if (args.length == 3) {
                    yield block(x + (int) args[0], y + (int) args[1], z + (int) args[2]);
                }
                var face = (org.bukkit.block.BlockFace) args[0];
                int distance = args.length == 2 ? (int) args[1] : 1;
                yield block(x + face.getModX() * distance, y + face.getModY() * distance,
                    z + face.getModZ() * distance);
            }
            case "setType", "setBlockData" -> {
                if (args[0] == null) {
                    throw new IllegalArgumentException("Block state cannot be null");
                }
                var state = args[0] instanceof Material material
                    ? CraftMagicNumbers.getBlock(material).defaultBlockState()
                    : ((CraftBlockData) args[0]).getState();
                boolean physics = args.length == 1 || (boolean) args[1];
                if (!live && physics) {
                    throw new UnsupportedOperationException("Physics outside fixture scope");
                }
                var previous = read(x, y, z).getBukkitMaterial();
                int id = net.minecraft.world.level.block.Block.getId(state);
                int status = live ? (int) set.invokeExact(x, y, z, id, physics ? 1 : 0)
                    : (int) set.invokeExact(x, y, z, id);
                if (live && status == -1) throw new UnsupportedOperationException("Unavailable live block write");
                checked(status);
                if (previous != state.getBukkitMaterial()) tileStates.invalidate(pos);
                yield null;
            }
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }

    private static BlockFace blockFace(BlockPos pos, Block other) {
        for (var face : BlockFace.values()) {
            if (pos.getX() + face.getModX() == other.getX() && pos.getY() + face.getModY() == other.getY()
                && pos.getZ() + face.getModZ() == other.getZ()) return face;
        }
        return null;
    }

    private float breakSpeed(BlockPos pos, BlockState state, Player player) {
        Preconditions.checkArgument(player != null, "player cannot be null");
        float hardness = state.getDestroySpeed(blockReader, pos);
        if (hardness == -1) return 0;
        var tool = player.getInventory().getItemInMainHand();
        float speed = state.asBlockData().getDestroySpeed(tool, true);
        boolean harvest = !state.requiresCorrectToolForDrops() || CraftItemStack.asNMSCopy(tool).isCorrectToolForDrops(state);
        return speed / hardness / (harvest ? 30 : 100);
    }

    private boolean canPlace(BlockPos pos, BlockData data) {
        Preconditions.checkArgument(data != null, "BlockData cannot be null");
        var level = ((org.bukkit.craftbukkit.CraftWorld) world).getHandle();
        if (!level.isInWorldBounds(pos) || rawStateIdAt(pos.getX(), pos.getY(), pos.getZ()) < 0) return false;
        try {
            return ((CraftBlockData) data).getState().canSurvive(level, pos);
        } catch (UnsupportedOperationException unavailable) {
            // Some survival predicates require dimension or block-entity data.
            return false;
        }
    }

    private int skyLight(BlockPos pos) {
        if (dimension != 0) return 0;
        if (!live) return pos.getY() >= world.getSeaLevel() ? 15 : 0;
        int surface = api.highestBlockY(dimension, pos.getX(), pos.getZ());
        if (surface == RustApiBridge.HEIGHT_WRONG_OWNER || surface == RustApiBridge.HEIGHT_UNAVAILABLE) {
            return pos.getY() >= world.getSeaLevel() ? 15 : 0;
        }
        return pos.getY() > surface ? 15 : 0;
    }

    private static Direction redstoneDirection(BlockFace face) {
        var direction = CraftBlock.blockFaceToNotch(face);
        Preconditions.checkArgument(direction != null, "Face %s has no redstone direction", face);
        return direction;
    }

    private boolean isFaceIndirectlyPowered(BlockPos pos, Direction direction) {
        return blockReader.hasSignal(pos, direction)
            || blockReader.getBlockState(pos.relative(direction))
                .getOptionalValue(net.minecraft.world.level.block.RedstoneWireBlock.POWER).orElse(0) > 0;
    }

    private int blockPower(BlockPos pos, BlockFace face) {
        boolean allFaces = face == BlockFace.SELF;
        var selected = allFaces ? null : redstoneDirection(face);
        int power = 0;
        for (var direction : SignalGetter.DIRECTIONS) {
            if (!allFaces && direction != selected) continue;
            var neighbor = pos.relative(direction);
            if (blockReader.hasSignal(neighbor, direction)) {
                power = Math.max(power, blockReader.getBlockState(neighbor)
                    .getOptionalValue(net.minecraft.world.level.block.RedstoneWireBlock.POWER).orElse(0));
            }
        }
        if (power != 0) return power;
        return (allFaces ? blockReader.hasNeighborSignal(pos) : isFaceIndirectlyPowered(pos, selected)) ? 15 : 0;
    }

    private List<ItemStack> drops(BlockPos pos, BlockState state, ItemStack tool, Entity entity) {
        var nmsTool = CraftItemStack.asNMSCopy(tool);
        if (tool != null && !CraftBlockData.isPreferredTool(state, nmsTool)) return List.of();
        return rollDrops(pos, state, nmsTool, entity);
    }

    private List<ItemStack> rollDrops(BlockPos pos, BlockState state, net.minecraft.world.item.ItemStack tool, Entity entity) {
        if (state.isAir() || !(Bukkit.getServer() instanceof org.bukkit.craftbukkit.CraftServer server)
            || server.getServer() == null || server.getServer().reloadableRegistries() == null) return List.of();
        var level = ((org.bukkit.craftbukkit.CraftWorld) world).getHandle();
        var actor = entity instanceof CraftEntity craft ? craft.getHandle() : null;
        // The mirrored level has no block entity or entity simulation. Loot
        // tables requiring more context can decline without mutating the world.
        try {
            return net.minecraft.world.level.block.Block.getDrops(state, level, pos, null, actor, tool)
                .stream().map(CraftItemStack::asBukkitCopy).toList();
        } catch (UnsupportedOperationException unavailable) {
            return List.of();
        }
    }

    private static boolean breakOption(Object[] args, int index) {
        return args != null && index < args.length && Boolean.TRUE.equals(args[index]);
    }

    private boolean breakNaturally(BlockPos pos, Object[] args) throws Throwable {
        int x = pos.getX(), y = pos.getY(), z = pos.getZ();
        if (!live || !Bukkit.isOwnedByCurrentRegion(world, x >> 4, z >> 4)) return false;
        int old = rawStateIdAt(x, y, z);
        if (old < 0) return false;
        var state = net.minecraft.world.level.block.Block.stateById(old);
        if (state.isAir()) return false;
        var tool = args != null && args[0] instanceof ItemStack item ? item : null;
        int options = args != null && args.length > 0 && args[0] instanceof Boolean ? 0 : 1;
        boolean effect = breakOption(args, options);
        boolean experience = breakOption(args, options + 1);
        boolean forceEffect = breakOption(args, options + 2);
        var nmsTool = CraftItemStack.asNMSCopy(tool);
        boolean harvest = tool == null || !state.requiresCorrectToolForDrops() || nmsTool.isCorrectToolForDrops(state);
        boolean dropItems = rules == null || Boolean.TRUE.equals(world.getGameRuleValue(org.bukkit.GameRules.BLOCK_DROPS));
        var items = new ArrayList<ItemStack>();
        if (dropItems) {
            if (harvest) items.addAll(rollDrops(pos, state, nmsTool, null));
            if (BlockContainers.supports(state.getBukkitMaterial())) {
                // The native replacement removes the backing inventory. Capture
                // it before editing so the items can be dropped with the block.
                try {
                    var container = (org.bukkit.block.Container) block(x, y, z).getState(false);
                    for (var stack : container.getInventory().getContents()) {
                        if (stack != null && !stack.isEmpty()) items.add(stack);
                    }
                } catch (IllegalStateException unavailable) {
                    return false;
                }
            }
        }
        var payloads = items.stream().map(CraftItemStack::asNMSCopy).map(PlayerInventoryView::stackPayload).toList();
        int replacement = net.minecraft.world.level.block.Block.getId(state.getFluidState().createLegacyBlock());
        int experiencePoints = harvest && dropItems && experience
            ? state.getBlock().getExpDrop(state, ((org.bukkit.craftbukkit.CraftWorld) world).getHandle(), pos, nmsTool, true)
            : 0;
        if ((int) set.invokeExact(x, y, z, replacement, 1) != 1) return false;
        tileStates.invalidate(pos);
        if (forceEffect || harvest && effect) {
            boolean fire = state.getBlock() instanceof net.minecraft.world.level.block.BaseFireBlock;
            sendLevelEffect(new Location(world, x, y, z), pos, fire
                ? net.minecraft.world.level.block.LevelEvent.SOUND_EXTINGUISH_FIRE
                : net.minecraft.world.level.block.LevelEvent.PARTICLES_DESTROY_BLOCK, fire ? 0 : old, 64);
        }
        if (experiencePoints > 0) {
            worldOperation(RustApiBridge.WorldOperation.BLOCK_EXPERIENCE, pos, experiencePoints, new byte[0]);
        }
        for (var payload : payloads) {
            api.dropItem(dimension, x + 0.5, y + 0.5, z + 0.5, true, payload);
        }
        return harvest;
    }

    int stateIdAt(int x, int y, int z) {
        return checked(rawStateIdAt(x, y, z));
    }

    private int rawStateIdAt(int x, int y, int z) {
        try {
            return (int) get.invokeExact(x, y, z);
        } catch (RuntimeException | Error ex) {
            throw ex;
        } catch (Throwable ex) {
            throw new AssertionError("Native block request failed", ex);
        }
    }

    private BlockState read(int x, int y, int z) {
        int id = stateIdAt(x, y, z);
        var state = net.minecraft.world.level.block.Block.stateById(id);
        if (net.minecraft.world.level.block.Block.getId(state) != id) {
            throw new AssertionError("Unknown block state ID " + id);
        }
        return state;
    }

    private static Path worldPath(String levelName, String worldName, int dimension) {
        Path root = PluginLibraries.serverRoot();
        Path world = root.resolve(worldName);
        if (dimension != 1 && dimension != 2) return world;

        String directory = dimension == 1 ? "DIM-1" : "DIM1";
        Path nested = world.resolve(directory);
        if (Files.isDirectory(nested)) return nested;
        if (Files.isDirectory(world.resolve("region"))) return world;
        Path shared = root.resolve(levelName).resolve(directory);
        return Files.isDirectory(shared) ? shared : nested;
    }

    private synchronized net.minecraft.server.level.ServerLevel levelHandle(org.bukkit.craftbukkit.CraftWorld craft) {
        if (levelHandle == null) {
            levelHandle = CraftHandles.level(craft, this::loadedBlockState, this::skyLight,
                () -> !live || mounted != null && mounted.level(dimension) == this, () -> border);
        }
        return levelHandle;
    }

    private BlockState loadedBlockState(net.minecraft.core.BlockPos pos) {
        int x = pos.getX(), y = pos.getY(), z = pos.getZ();
        if (!live || y < world.getMinHeight() || y >= world.getMaxHeight()
            || x < -30_000_000 || x >= 30_000_000 || z < -30_000_000 || z >= 30_000_000
            || !world.isChunkLoaded(x >> 4, z >> 4)) {
            return null;
        }
        try {
            return ((org.bukkit.craftbukkit.block.data.CraftBlockData) world.getBlockData(x, y, z)).getState();
        } catch (IllegalStateException unavailable) {
            // The FFM reader refuses off-owner access and chunks that have since retired.
            return null;
        }
    }

    private int checked(int result) {
        if (result == -2) throw new IllegalStateException("Wrong block owner");
        if (live && result == -1) throw new IllegalStateException("Unavailable live chunk");
        if (result < 0) throw new AssertionError("Native block request failed");
        return result;
    }

    // The upcall is synchronous, scoped to the initiating owner and never
    // retained by Rust. Handler exceptions must not unwind across the ABI.
    int edit(int x, int y, int z, int proposed, IntUnaryOperator dispatch) {
        if (action == null) throw new UnsupportedOperationException("Player actions come from the TCP client");
        class Decision {
            Throwable failure;

            int call(int old) {
                try {
                    return dispatch.applyAsInt(old);
                } catch (Throwable ex) {
                    failure = ex;
                    return -1;
                }
            }
        }
        int result;
        var decision = new Decision();
        try (var scope = Arena.ofConfined()) {
            var signature = FunctionDescriptor.of(JAVA_INT, JAVA_INT);
            var method = MethodHandles.lookup().findVirtual(Decision.class, "call", signature.toMethodType());
            var callback = Linker.nativeLinker().upcallStub(method.bindTo(decision), signature, scope);
            result = (int) action.invokeExact(x, y, z, proposed, callback);
        } catch (Throwable ex) {
            throw new AssertionError("Native action failed", ex);
        }
        if (decision.failure != null) throw new AssertionError("Block event dispatch failed", decision.failure);
        return checked(result);
    }

    void verifyRetired() throws Throwable {
        verifyRetired(1);
    }

    void verifyRetired(int plugins) throws Throwable {
        if (ticketCleanups.get() != plugins) throw new AssertionError("Missing world cleanup on disable");
        if ((int) chunkAt.invokeExact(0, 0) != -1 || (int) get.invokeExact(0, 64, 0) != -1
            || (live ? (int) set.invokeExact(0, 64, 0, 0, 0) : (int) set.invokeExact(0, 64, 0, 0)) != -1) {
            throw new AssertionError("Retained retired block storage");
        }
    }
}
