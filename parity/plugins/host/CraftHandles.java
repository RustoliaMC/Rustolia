import ca.spottedleaf.concurrentutil.executor.thread.BalancedPrioritisedThreadPool;
import ca.spottedleaf.concurrentutil.executor.thread.BalancedPrioritisedThreadPool.OrderedStreamGroup;
import ca.spottedleaf.concurrentutil.lock.ReentrantAreaLock;
import ca.spottedleaf.moonrise.patches.chunk_system.io.MoonriseRegionFileIO.RegionDataController;
import ca.spottedleaf.moonrise.patches.chunk_system.io.MoonriseRegionFileIO.RegionDataController.ReadData;
import ca.spottedleaf.moonrise.patches.chunk_system.io.MoonriseRegionFileIO.RegionDataController.ReadData.ReadResult;
import ca.spottedleaf.moonrise.patches.chunk_system.io.MoonriseRegionFileIO.RegionFileType;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.ChunkHolderManager;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.ChunkTaskScheduler;
import ca.spottedleaf.moonrise.patches.nbt_rw.FastNBTParser;
import com.mojang.authlib.GameProfile;
import io.papermc.paper.configuration.WorldConfiguration;
import java.io.ByteArrayInputStream;
import java.io.DataInputStream;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.RandomAccessFile;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.EnumMap;
import java.util.List;
import java.util.Optional;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Consumer;
import java.util.function.Function;
import net.bytebuddy.ByteBuddy;
import net.bytebuddy.dynamic.loading.ClassLoadingStrategy;
import net.bytebuddy.dynamic.scaffold.subclass.ConstructorStrategy;
import net.bytebuddy.implementation.InvocationHandlerAdapter;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.level.ChunkMap;
import net.minecraft.server.level.ServerChunkCache;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.RandomSource;
import net.minecraft.util.datafix.DataFixTypes;
import net.minecraft.util.datafix.DataFixers;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.biome.BiomeManager;
import net.minecraft.world.level.biome.Biomes;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.border.WorldBorder;
import net.minecraft.world.level.chunk.storage.RegionFileStorage;
import net.minecraft.world.level.chunk.storage.RegionFileVersion;
import net.minecraft.world.level.chunk.storage.RegionStorageInfo;
import net.minecraft.world.level.storage.LevelData;
import net.minecraft.world.level.storage.ServerLevelData;
import org.bukkit.Bukkit;
import org.bukkit.World;
import org.bukkit.craftbukkit.CraftChunk;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.objenesis.ObjenesisStd;
import org.spigotmc.SpigotWorldConfig;

import static net.bytebuddy.matcher.ElementMatchers.isVirtual;
import static org.mockito.Mockito.*;

final class CraftHandles {
    private CraftHandles() {}

    static CraftPlayer player(int id, GameProfile profile) {
        var player = mock(CraftPlayer.class, withSettings().stubOnly());
        var handle = mock(ServerPlayer.class, withSettings().stubOnly());
        when(handle.getBukkitEntity()).thenReturn(player);
        when(handle.getId()).thenReturn(id);
        when(handle.getUUID()).thenReturn(profile.id());
        when(handle.getGameProfile()).thenReturn(profile);
        when(handle.getScoreboardName()).thenReturn(profile.name());
        when(handle.level()).thenAnswer(call ->
            player.getWorld() instanceof CraftWorld world ? world.getHandle() : null);
        when(player.getHandle()).thenReturn(handle);
        when(player.getServer()).thenReturn(org.bukkit.Bukkit.getServer());
        when(player.getEntityId()).thenReturn(id);
        when(player.getName()).thenReturn(profile.name());
        when(player.getUniqueId()).thenReturn(profile.id());
        when(player.getPlayer()).thenReturn(player);
        if (Bukkit.getServer() != null && Bukkit.getPluginManager() != null) {
            bindField(org.bukkit.craftbukkit.entity.CraftHumanEntity.class, player, "perm",
                new org.bukkit.permissions.PermissibleBase(player));
        }
        return player;
    }

    static final Object WORLD_DEFAULT = new Object();
    private static final Method MISSING_WORLD_METHOD;
    private static final ConcurrentHashMap<Method, Method> WORLD_METHODS = new ConcurrentHashMap<>();
    private static final ConcurrentHashMap<Method, MethodHandle> WORLD_DEFAULTS = new ConcurrentHashMap<>();

    static {
        try {
            MISSING_WORLD_METHOD = Object.class.getMethod("toString");
        } catch (NoSuchMethodException error) {
            throw new ExceptionInInitializerError(error);
        }
    }

    private static Method worldMethod(Method method) {
        var resolved = WORLD_METHODS.computeIfAbsent(method, key -> {
            try {
                return World.class.getMethod(key.getName(), key.getParameterTypes());
            } catch (NoSuchMethodException unsupported) {
                return MISSING_WORLD_METHOD;
            }
        });
        if (resolved == MISSING_WORLD_METHOD) {
            throw new UnsupportedOperationException(method.toString());
        }
        return resolved;
    }

    private static MethodHandle worldDefault(Method method) {
        return WORLD_DEFAULTS.computeIfAbsent(method, key -> {
            try {
                var owner = key.getDeclaringClass();
                return MethodHandles.privateLookupIn(owner, MethodHandles.lookup())
                    .unreflectSpecial(key, owner).asFixedArity();
            } catch (ReflectiveOperationException error) {
                throw new IllegalStateException("Failed to bind default World method " + key, error);
            }
        });
    }

    static CraftWorld world(InvocationHandler dispatch) {
        return mock(CraftWorld.class, withSettings().stubOnly().defaultAnswer(call -> {
            var method = call.getMethod();
            if (method.getParameterCount() == 0
                && (method.getName().equals("toString") || method.getName().equals("getHandle"))) {
                return dispatch.invoke(call.getMock(), method, null);
            }
            // Resolve Bukkit defaults even when CraftWorld overrides them. Reject
            // Craft-only overloads before they reach the name-based dispatcher.
            method = worldMethod(method);
            var args = call.getRawArguments();
            var result = dispatch.invoke(call.getMock(), method, args.length == 0 ? null : args);
            if (result != WORLD_DEFAULT) return result;
            if (!method.isDefault()) throw new UnsupportedOperationException(method.toString());
            // Mockito must suppress interception for the immediate default call.
            // Never call a CraftWorld override, even for a Bukkit default.
            if (call.getMethod().isDefault()) return call.callRealMethod();
            return worldDefault(method).bindTo(call.getMock()).invokeWithArguments(args);
        }));
    }

    static ServerLevel level(CraftWorld world, Function<BlockPos, BlockState> block) {
        ResourceKey<Level> dimension = switch (world.getEnvironment()) {
            case NORMAL -> Level.OVERWORLD;
            case NETHER -> Level.NETHER;
            case THE_END -> Level.END;
            default -> ResourceKey.create(Registries.DIMENSION, CraftNamespacedKey.toMinecraft(world.getKey()));
        };
        var typeKey = ResourceKey.create(Registries.DIMENSION_TYPE, dimension.identifier());
        var minY = world.getMinHeight();
        // Canvas 26.3 uses an inclusive maximum, Bukkit uses an exclusive maximum.
        var maxY = world.getMaxHeight() - 1;
        var random = RandomSource.createThreadSafe();
        var lootConfig = lootConfiguration(dimension);
        var regionAccess = new LevelRegionAccess(world, dimension);
        var data = mock(io.papermc.paper.world.saveddata.PaperLevelOverrides.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "getLevelName" -> world.getName();
            case "isHardcore" -> world.isHardcore();
            case "getDifficulty" -> net.minecraft.world.Difficulty.valueOf(world.getDifficulty().name());
            case "isRaining" -> world.hasStorm();
            case "isThundering" -> world.isThundering();
            case "getGameTime" -> world.getGameTime();
            case "getRespawnData" -> respawn(world, dimension);
            case "toString" -> "PaperLevelOverrides{" + world.getKey() + "}";
            default -> throw new UnsupportedOperationException(call.getMethod().toString());
        }));
        var chunks = mock(ServerChunkCache.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "hasChunk", "isChunkLoaded" -> world.isChunkLoaded(call.getArgument(0), call.getArgument(1));
            case "getChunkIfLoadedImmediately" -> null;
            case "toString" -> "ServerChunkCache{" + world.getKey() + "}";
            default -> throw new UnsupportedOperationException(call.getMethod().toString());
        }));
        // Inline interception includes final Canvas methods. Only the queries
        // below can run, and no method executes against a real NMS level.
        var handle = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "getWorld" -> world;
            case "getServer" -> ((CraftServer) Bukkit.getServer()).getServer();
            case "isClientSide", "isDebug" -> false;
            case "getRandom" -> random;
            case "paperConfig" -> lootConfig;
            case "enabledFeatures" -> net.minecraft.world.flag.FeatureFlags.VANILLA_SET;
            case "getDifficulty" -> net.minecraft.world.Difficulty.valueOf(world.getDifficulty().name());
            case "getSeaLevel" -> world.getSeaLevel();
            case "getLogicalHeight" -> world.getLogicalHeight();
            case "getChunkIfLoadedImmediately" -> null;
            case "getBlockEntity" -> call.getMethod().getReturnType() == Optional.class ? Optional.empty() : null;
            case "isOutsideBuildHeight", "isInsideBuildHeight" -> {
                Object position = call.getArgument(0);
                int y = position instanceof BlockPos pos ? pos.getY() : (int) position;
                boolean outside = y < minY || y > maxY;
                yield call.getMethod().getName().equals("isOutsideBuildHeight") == outside;
            }
            case "isInWorldBounds" ->
                ((BlockPos) call.getArgument(0)).isInsideBuildHeightAndWorldBoundsHorizontal((ServerLevel) call.getMock());
            case "dimension" -> dimension;
            case "dimensionType" -> CraftRegistry.getMinecraftRegistry(Registries.DIMENSION_TYPE).getOrThrow(typeKey).value();
            case "dimensionTypeRegistration" -> CraftRegistry.getMinecraftRegistry(Registries.DIMENSION_TYPE).getOrThrow(typeKey);
            case "registryAccess" -> CraftRegistry.getMinecraftRegistry();
            case "palettedContainerFactory" -> net.minecraft.world.level.chunk.PalettedContainerFactory.create(CraftRegistry.getMinecraftRegistry());
            case "getMinY" -> minY;
            case "getMaxY" -> maxY;
            case "getHeight" -> {
                if (call.getMethod().getParameterCount() != 0) throw new UnsupportedOperationException(call.getMethod().toString());
                yield maxY - minY + 1;
            }
            case "getMinSectionY" -> minY >> 4;
            case "getMaxSectionY" -> maxY >> 4;
            case "getSectionsCount" -> (maxY >> 4) - (minY >> 4) + 1;
            case "getSeed" -> world.getSeed();
            case "getBiomeManager" -> regionAccess.biomeManager();
            case "getGameTime" -> world.getGameTime();
            case "getDayTime", "getDefaultClockTime" -> world.getFullTime();
            case "isRaining" -> world.hasStorm();
            case "isThundering" -> world.isThundering();
            case "getSharedSpawnPos" -> respawn(world, dimension).pos();
            case "getRespawnData" -> respawn(world, dimension);
            case "getWorldBorder" -> worldBorder(world);
            case "players" -> world.getPlayers().stream().map(player -> ((CraftPlayer) player).getHandle()).toList();
            case "getBlockState" -> {
                var state = block.apply(call.getArgument(0));
                yield state == null ? Blocks.VOID_AIR.defaultBlockState() : state;
            }
            case "getBlockStateIfLoaded", "getBlockStateIfLoadedAndInBounds" -> block.apply(call.getArgument(0));
            case "getFluidState", "isEmptyBlock" -> {
                var state = block.apply(call.getArgument(0));
                if (state == null) state = Blocks.VOID_AIR.defaultBlockState();
                yield call.getMethod().getName().equals("getFluidState") ? state.getFluidState() : state.isAir();
            }
            case "getLevelData" -> data;
            case "hasChunk" -> world.isChunkLoaded(call.getArgument(0), call.getArgument(1));
            case "getChunkSource" -> chunks;
            case "moonrise$getChunkTaskScheduler" -> regionAccess.scheduler();
            case "moonrise$getChunkDataController" -> regionAccess.controller(RegionFileType.CHUNK_DATA);
            case "moonrise$getPoiChunkDataController" -> regionAccess.controller(RegionFileType.POI_DATA);
            case "moonrise$getEntityChunkDataController" -> regionAccess.controller(RegionFileType.ENTITY_DATA);
            case "toString" -> "ServerLevel{" + world.getKey() + "}";
            default -> throw new UnsupportedOperationException(call.getMethod().toString());
        }));
        doReturn(handle).when(chunks).getLevel();
        var chunkMap = mock(ChunkMap.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "upgradeChunkTag" -> {
                if (call.getMethod().getParameterCount() != 1 || !(call.getArgument(0) instanceof CompoundTag tag)) {
                    throw new UnsupportedOperationException(call.getMethod().toString());
                }
                int version = tag.getIntOr("DataVersion", -1);
                if (version > 0 && version < SharedConstants.getCurrentVersion().dataVersion().version()) {
                    yield DataFixTypes.CHUNK.updateToCurrentVersion(DataFixers.getDataFixer(), tag, version);
                }
                yield tag;
            }
            case "moonrise$getRegionStorage" -> regionAccess.controller(RegionFileType.CHUNK_DATA).getCache();
            case "toString" -> "ChunkMap{" + world.getKey() + "}";
            default -> throw new UnsupportedOperationException(call.getMethod().toString());
        }));
        bindField(ServerLevel.class, handle, "serverLevelData", data);
        bindField(ServerChunkCache.class, chunks, "chunkMap", chunkMap);
        return handle;
    }

    private static WorldConfiguration lootConfiguration(ResourceKey<Level> dimension) {
        try {
            var constructor = WorldConfiguration.class.getDeclaredConstructor(SpigotWorldConfig.class,
                net.minecraft.resources.Identifier.class);
            constructor.setAccessible(true);
            var config = constructor.newInstance(null, dimension.identifier());
            config.fixes = config.new Fixes();
            return config;
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException("Could not initialize Paper loot settings", error);
        }
    }

    private static void bindField(Class<?> owner, Object target, String name, Object value) {
        try {
            var field = owner.getDeclaredField(name);
            field.setAccessible(true);
            field.set(target, value);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException("Could not bind " + owner.getSimpleName() + "." + name, error);
        }
    }

    private static final class RegionExecutors {
        static final OrderedStreamGroup GROUP = createGroup();

        private static OrderedStreamGroup createGroup() {
            var sequence = new AtomicInteger();
            var pool = new BalancedPrioritisedThreadPool(BalancedPrioritisedThreadPool.DEFAULT_GROUP_TIME_SLICE, task -> {
                var thread = new Thread(task, "rustolia-plugin-region-io-" + sequence.incrementAndGet());
                thread.setDaemon(true);
                return thread;
            });
            pool.adjustThreadCount(2);
            return pool.createOrderedStreamGroup();
        }
    }

    private static final class LevelRegionAccess {
        private final CraftWorld world;
        private final ResourceKey<Level> dimension;
        private final EnumMap<RegionFileType, RegionDataController> controllers = new EnumMap<>(RegionFileType.class);
        private BiomeManager biomeManager;
        private ChunkTaskScheduler scheduler;

        LevelRegionAccess(CraftWorld world, ResourceKey<Level> dimension) {
            this.world = world;
            this.dimension = dimension;
        }

        synchronized BiomeManager biomeManager() {
            if (biomeManager == null) {
                var plains = CraftRegistry.getMinecraftRegistry(Registries.BIOME).getOrThrow(Biomes.PLAINS);
                biomeManager = new BiomeManager((x, y, z) -> plains, BiomeManager.obfuscateSeed(world.getSeed()));
            }
            return biomeManager;
        }

        synchronized ChunkTaskScheduler scheduler() {
            if (scheduler != null) return scheduler;

            var chunks = mock(ChunkTaskScheduler.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
                case "scheduleChunkLoad" -> {
                    for (Object arg : call.getRawArguments()) {
                        if (arg instanceof Consumer<?> consumer) {
                            consumer.accept(null);
                            break;
                        }
                    }
                    yield null;
                }
                case "toString" -> "ChunkTaskScheduler{" + world.getKey() + "}";
                default -> throw new UnsupportedOperationException(call.getMethod().toString());
            }));
            var holders = mock(ChunkHolderManager.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
                case "getChunkHolder" -> null;
                case "getChunkHolders" -> List.of();
                case "toString" -> "ChunkHolderManager{" + world.getKey() + "}";
                default -> throw new UnsupportedOperationException(call.getMethod().toString());
            }));
            bindField(ChunkTaskScheduler.class, chunks, "schedulingLockArea", new ReentrantAreaLock(1));
            bindField(ChunkTaskScheduler.class, chunks, "chunkHolderManager", holders);
            bindField(ChunkTaskScheduler.class, chunks, "loadExecutor", RegionExecutors.GROUP.createExecutor());
            bindField(ChunkTaskScheduler.class, chunks, "ioExecutor", RegionExecutors.GROUP.createExecutor());
            bindField(ChunkTaskScheduler.class, chunks, "compressionExecutor", RegionExecutors.GROUP.createExecutor());
            scheduler = chunks;
            return scheduler;
        }

        synchronized RegionDataController controller(RegionFileType type) {
            return controllers.computeIfAbsent(type, key -> {
                var directory = switch (key) {
                    case CHUNK_DATA -> "region";
                    case POI_DATA -> "poi";
                    case ENTITY_DATA -> "entities";
                };
                var path = world.getWorldPath().resolve(directory);
                var info = new RegionStorageInfo(world.getName(), dimension, directory);
                return new PluginRegionController(key, scheduler(), path, info);
            });
        }
    }

    private static UnsupportedOperationException readOnlyRegionStorage() {
        return new UnsupportedOperationException("Read-only plugin region storage");
    }

    private static final class PluginRegionController extends RegionDataController {
        private static final int SECTOR_BYTES = 4096;
        private final RegionFileStorage storage;

        PluginRegionController(RegionFileType type, ChunkTaskScheduler scheduler, Path directory, RegionStorageInfo info) {
            super(type, scheduler.ioExecutor, scheduler.compressionExecutor);
            // Canvas opens RegionFile with write access and can repair headers during reads.
            // Keep its storage API, but open Rustolia's region files in read-only mode.
            storage = mock(RegionFileStorage.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
                case "moonrise$readData" -> readChunk(directory, new ChunkPos(call.getArgument(0), call.getArgument(1)));
                case "moonrise$finishRead" -> finishChunkRead(call.getArgument(2));
                case "read" -> finishChunkRead(readChunk(directory, call.getArgument(0)));
                case "info" -> info;
                case "moonrise$getRegionFileIfLoaded" -> null;
                case "moonrise$doesRegionFileNotExistNoIO" -> false;
                case "close", "flush" -> null;
                case "write", "moonrise$startWrite", "moonrise$finishWrite" -> throw readOnlyRegionStorage();
                case "toString" -> "RegionFileStorage{" + directory + "}";
                default -> throw new UnsupportedOperationException(call.getMethod().toString());
            }));
        }

        @Override
        public RegionFileStorage getCache() {
            return storage;
        }

        @Override
        public WriteData startWrite(int x, int z, CompoundTag tag) {
            throw readOnlyRegionStorage();
        }

        @Override
        public void finishWrite(int x, int z, WriteData data) {
            throw readOnlyRegionStorage();
        }

        @Override
        public ReadData readData(int x, int z) throws IOException {
            return storage.moonrise$readData(x, z);
        }

        @Override
        public CompoundTag finishRead(int x, int z, ReadData data) throws IOException {
            return storage.moonrise$finishRead(x, z, data);
        }

        private static ReadData readChunk(Path directory, ChunkPos pos) throws IOException {
            Path path = directory.resolve("r." + pos.getRegionX() + "." + pos.getRegionZ() + ".mca");
            try (var file = new RandomAccessFile(path.toFile(), "r")) {
                int index = pos.getRegionLocalX() + pos.getRegionLocalZ() * ChunkPos.REGION_SIZE;
                file.seek((long) index * Integer.BYTES);
                int location = file.readInt();
                if (location == 0) return new ReadData(ReadResult.NO_DATA, null, null, 0);

                int sector = location >>> 8;
                int sectors = location & 0xff;
                file.seek((long) sector * SECTOR_BYTES);
                int length = file.readInt();
                if (sector < 2 || length < 1 || length > sectors * SECTOR_BYTES - Integer.BYTES) {
                    throw new IOException("Invalid chunk " + pos + " in " + path);
                }
                int compression = file.readUnsignedByte();
                var version = RegionFileVersion.fromId(compression & 0x7f);
                if (version == null) throw new IOException("Unknown region compression in " + path);

                if ((compression & 0x80) != 0) {
                    if (length != 1) throw new IOException("Invalid external chunk " + pos + " in " + path);
                    var external = directory.resolve("c." + pos.x() + "." + pos.z() + ".mcc");
                    try (var raw = Files.newInputStream(external); var input = version.wrap(raw)) {
                        var tag = FastNBTParser.nbtIoReadStream(input, net.minecraft.nbt.NbtAccounter.unlimitedHeap());
                        return new ReadData(ReadResult.SYNC_READ, null, tag, 0);
                    }
                }
                var payload = new byte[length - 1];
                file.readFully(payload);
                var input = new DataInputStream(version.wrap(new ByteArrayInputStream(payload)));
                return new ReadData(ReadResult.HAS_DATA, input, null, 0);
            } catch (FileNotFoundException missing) {
                if (!Files.notExists(path)) throw missing;
                return new ReadData(ReadResult.NO_DATA, null, null, 0);
            }
        }

        private static CompoundTag finishChunkRead(ReadData data) throws IOException {
            if (data.result() != ReadResult.HAS_DATA) return data.syncRead();
            try (var input = data.input()) {
                return FastNBTParser.nbtIoRead(input);
            }
        }
    }

    private static LevelData.RespawnData respawn(CraftWorld world, ResourceKey<Level> dimension) {
        var spawn = world.getSpawnLocation();
        return LevelData.RespawnData.of(dimension, new BlockPos(spawn.getBlockX(), spawn.getBlockY(), spawn.getBlockZ()),
            spawn.getYaw(), spawn.getPitch());
    }

    // A detached snapshot has no listeners, level, or native write path.
    private static WorldBorder worldBorder(CraftWorld world) {
        var live = world.getWorldBorder();
        var center = live.getCenter();
        var border = new WorldBorder(new WorldBorder.Settings(center.getX(), center.getZ(),
            live.getDamageAmount(), live.getDamageBuffer(), live.getWarningDistance(), live.getWarningTimeTicks(),
            live.getSize(), 0, 0));
        border.applyInitialSettings(0);
        return border;
    }

    // Mockito reserves equals/hashCode for identity. Generate one subclass per
    // coordinate type so value equality and all other calls reach the handler.
    static final Function<InvocationHandler, CraftChunk> CHUNK = factory(CraftChunk.class);
    static final Function<InvocationHandler, CraftBlock> BLOCK = factory(CraftBlock.class);

    private static <T> Function<InvocationHandler, T> factory(Class<T> type) {
        try {
            var lookup = MethodHandles.privateLookupIn(type, MethodHandles.lookup());
            var view = new ByteBuddy().subclass(type, ConstructorStrategy.Default.NO_CONSTRUCTORS)
                .defineField("dispatch", InvocationHandler.class, java.lang.reflect.Modifier.PRIVATE)
                .method(isVirtual()).intercept(InvocationHandlerAdapter.toField("dispatch"))
                .make().load(type.getClassLoader(), ClassLoadingStrategy.UsingLookup.of(lookup)).getLoaded();
            var field = MethodHandles.privateLookupIn(view, lookup).findVarHandle(view, "dispatch", InvocationHandler.class);
            var allocator = new ObjenesisStd().getInstantiatorOf(view);
            return handler -> {
                var instance = allocator.newInstance();
                field.set(instance, handler);
                return instance;
            };
        } catch (ReflectiveOperationException error) {
            throw new ExceptionInInitializerError(error);
        }
    }
}
