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
import java.lang.invoke.VarHandle;
import java.lang.reflect.Field;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.AbstractMap;
import java.util.ArrayList;
import java.util.Collections;
import java.util.EnumMap;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Optional;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.BiFunction;
import java.util.function.BooleanSupplier;
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.function.Predicate;
import java.util.function.ToIntFunction;
import java.util.function.Supplier;
import net.bytebuddy.ByteBuddy;
import net.bytebuddy.dynamic.loading.ClassLoadingStrategy;
import net.bytebuddy.dynamic.scaffold.subclass.ConstructorStrategy;
import net.bytebuddy.implementation.InvocationHandlerAdapter;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.ServerScoreboard;
import net.minecraft.server.level.ChunkMap;
import net.minecraft.server.level.FullChunkStatus;
import net.minecraft.server.level.ParticleStatus;
import net.minecraft.server.level.ServerChunkCache;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.Mth;
import net.minecraft.util.ProblemReporter;
import net.minecraft.util.RandomSource;
import net.minecraft.util.datafix.DataFixTypes;
import net.minecraft.util.datafix.DataFixers;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.player.ChatVisiblity;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.LevelAccessor;
import net.minecraft.world.level.LightLayer;
import net.minecraft.world.level.block.EntityBlock;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.entity.BlockEntityType;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.gamerules.GameRule;
import net.minecraft.world.level.gamerules.GameRules;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.biome.BiomeManager;
import net.minecraft.world.level.biome.Biomes;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.border.WorldBorder;
import net.minecraft.world.level.chunk.storage.RegionFileStorage;
import net.minecraft.world.level.chunk.storage.RegionFileVersion;
import net.minecraft.world.level.chunk.storage.RegionStorageInfo;
import net.minecraft.world.level.saveddata.WeatherData;
import net.minecraft.world.level.storage.LevelData;
import net.minecraft.world.level.storage.ServerLevelData;
import net.minecraft.world.level.storage.TagValueInput;
import org.bukkit.Bukkit;
import org.bukkit.World;
import org.bukkit.craftbukkit.CraftChunk;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.conversations.Conversable;
import org.bukkit.conversations.Conversation;
import org.bukkit.conversations.ConversationAbandonedEvent;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.block.CraftBiome;
import org.bukkit.craftbukkit.conversations.ConversationTracker;
import org.bukkit.craftbukkit.entity.CraftEntity;
import org.bukkit.craftbukkit.entity.CraftHumanEntity;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.metadata.BlockMetadataStore;
import org.bukkit.craftbukkit.persistence.CraftPersistentDataContainer;
import org.bukkit.craftbukkit.persistence.CraftPersistentDataTypeRegistry;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.entity.EntityType;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.permissions.Permission;
import org.objenesis.ObjenesisStd;
import org.spigotmc.SpigotWorldConfig;

import static net.bytebuddy.matcher.ElementMatchers.isVirtual;
import static org.mockito.Mockito.*;

final class CraftHandles {
    private CraftHandles() {}

    private static final CraftPersistentDataTypeRegistry ENTITY_DATA_TYPES = entityDataTypes();

    private static CraftPersistentDataTypeRegistry entityDataTypes() {
        try {
            return (CraftPersistentDataTypeRegistry) field(CraftEntity.class, "DATA_TYPE_REGISTRY").get(null);
        } catch (ReflectiveOperationException error) {
            throw new ExceptionInInitializerError(error);
        }
    }

    static void bindLiving(CraftPlayer player) {
        var handle = player.getHandle();
        doAnswer(call -> (float) player.getHealth()).when(handle).getHealth();
        doAnswer(call -> (float) player.getMaxHealth()).when(handle).getMaxHealth();
        doAnswer(call -> (float) player.getAbsorptionAmount()).when(handle).getAbsorptionAmount();
        doAnswer(call -> player.isMarkedInvulnerable()).when(handle).isInvulnerable();
        doAnswer(call -> {
            player.setHealth(call.<Float>getArgument(0));
            return null;
        }).when(handle).setHealth(anyFloat());
        doAnswer(call -> {
            player.setAbsorptionAmount(call.<Float>getArgument(0));
            return null;
        }).when(handle).setAbsorptionAmount(anyFloat());
        doAnswer(call -> {
            player.setInvulnerable(call.getArgument(0));
            return null;
        }).when(handle).setPermanentlyInvulnerable(anyBoolean());
    }

    static void conversations(Conversable sender, Class<?> owner) {
        bindField(owner, sender, "conversationTracker", new ConversationTracker());
        doCallRealMethod().when(sender).beginConversation(any(Conversation.class));
        doCallRealMethod().when(sender).isConversing();
        doCallRealMethod().when(sender).acceptConversationInput(anyString());
        doCallRealMethod().when(sender).abandonConversation(any(Conversation.class));
        doCallRealMethod().when(sender).abandonConversation(any(Conversation.class), any(ConversationAbandonedEvent.class));
    }

    static ConversationTracker conversations(CraftPlayer player) {
        try {
            return (ConversationTracker) field(CraftPlayer.class, "conversationTracker").get(player);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException("Missing player conversation tracker", error);
        }
    }

    static CraftPlayer player(int id, GameProfile profile) {
        var player = mock(CraftPlayer.class, EntityAdapterDefaults.mockSettings());
        conversations(player, CraftPlayer.class);
        var handle = mock(ServerPlayer.class, withSettings().stubOnly());
        var server = Bukkit.getServer();
        if (server instanceof CraftServer craftServer) {
            bindField(CraftEntity.class, player, "server", craftServer);
            bindField(ServerPlayer.class, handle, "server", craftServer.getServer());
        }
        bindField(CraftEntity.class, player, "entity", handle);
        bindField(CraftEntity.class, player, "entityType", EntityType.PLAYER);
        bindField(CraftEntity.class, player, "additionalAlliedRules", new ConcurrentHashMap<>());
        var pdc = new CraftPersistentDataContainer(ENTITY_DATA_TYPES);
        bindField(CraftEntity.class, player, "persistentDataContainer", pdc);
        bindField(CraftPlayer.class, player, "activeBossBars", Collections.newSetFromMap(new ConcurrentHashMap<>()));
        bindField(CraftPlayer.class, player, "invertedVisibilityEntities", new HashMap<>());
        bindField(CraftPlayer.class, player, "unlistedEntities", new HashSet<>());
        handle.language = "en_us";
        handle.adventure$locale = Locale.US;
        handle.particleStatus = ParticleStatus.ALL;
        bindField(ServerPlayer.class, handle, "chatVisibility", ChatVisiblity.FULL);
        bindField(Entity.class, handle, "id", id);
        bindField(Entity.class, handle, "uuid", profile.id());
        bindField(Entity.class, handle, "stringUUID", profile.id().toString());
        doCallRealMethod().when(handle).getStringUUID();
        doCallRealMethod().when(handle).getChatVisibility();
        doReturn(player).when(handle).getBukkitEntity();
        doReturn(id).when(handle).getId();
        doReturn(profile.id()).when(handle).getUUID();
        handle.gameProfile = profile;
        doAnswer(call -> {
            synchronized (player) {
                return handle.gameProfile;
            }
        }).when(handle).getGameProfile();
        doCallRealMethod().when(player).getProfile();
        doAnswer(call -> handle.getGameProfile().name()).when(handle).getScoreboardName();
        doAnswer(call -> player.getWorld() instanceof CraftWorld world ? world.getHandle() : null)
            .when(handle).level();
        doReturn(handle).when(player).getHandle();
        doAnswer(call -> {
            EquipmentSlot slot = call.getArgument(0);
            if (slot == null) return ItemStack.EMPTY;
            var inventory = player.getInventory();
            if (inventory == null) return ItemStack.EMPTY;
            var item = switch (slot) {
                case MAINHAND -> inventory.getItemInMainHand();
                case OFFHAND -> inventory.getItemInOffHand();
                case HEAD -> inventory.getHelmet();
                case CHEST -> inventory.getChestplate();
                case LEGS -> inventory.getLeggings();
                case FEET -> inventory.getBoots();
                default -> null;
            };
            return item == null ? ItemStack.EMPTY : CraftItemStack.asNMSCopy(item);
        }).when(handle).getItemBySlot(nullable(EquipmentSlot.class));
        doAnswer(call -> handle.getItemBySlot(EquipmentSlot.MAINHAND)).when(handle).getMainHandItem();
        doAnswer(call -> handle.getItemBySlot(EquipmentSlot.OFFHAND)).when(handle).getOffhandItem();
        doReturn(server).when(player).getServer();
        doReturn(id).when(player).getEntityId();
        doAnswer(call -> handle.getGameProfile().name()).when(player).getName();
        doReturn(profile.id()).when(player).getUniqueId();
        doReturn(player).when(player).getPlayer();
        doReturn(EntityType.PLAYER).when(player).getType();
        doReturn(pdc).when(player).getPersistentDataContainer();
        doAnswer(c -> handle.language).when(player).getLocale();
        doAnswer(c -> handle.adventure$locale).when(player).locale();
        if (Bukkit.getServer() != null && Bukkit.getPluginManager() != null) {
            bindField(CraftHumanEntity.class, player, "perm", new PermissibleBase(player));
            doCallRealMethod().when(player).hasPermission(anyString());
            doCallRealMethod().when(player).hasPermission(any(Permission.class));
            doCallRealMethod().when(player).isPermissionSet(anyString());
            doCallRealMethod().when(player).isPermissionSet(any(Permission.class));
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
        var world = mock(CraftWorld.class, withSettings().stubOnly().defaultAnswer(call -> {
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
        if (Bukkit.getServer() instanceof CraftServer server) {
            bindField(CraftWorld.class, world, "server", server);
        }
        bindField(CraftWorld.class, world, "key", world.getKey());
        bindField(CraftWorld.class, world, "environment", world.getEnvironment());
        bindField(CraftWorld.class, world, "populators", new ArrayList<>());
        bindField(CraftWorld.class, world, "blockMetadata", new BlockMetadataStore(world));
        doCallRealMethod().when(world).getPopulators();
        doCallRealMethod().when(world).getBlockMetadata();
        return world;
    }

    static ServerLevel level(CraftWorld world, Function<BlockPos, BlockState> block, ToIntFunction<BlockPos> skyLight,
                             BooleanSupplier worldAvailable, Supplier<org.bukkit.WorldBorder> liveBorder) {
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
        RandomSource random = new net.minecraft.world.level.levelgen.ThreadSafeLegacyRandomSource(
            net.minecraft.world.level.levelgen.RandomSupport.generateUniqueSeed());
        var registries = CraftRegistry.getMinecraftRegistry();
        var dimensionType = registries == null ? null
            : registries.lookup(Registries.DIMENSION_TYPE).flatMap(registry -> registry.get(typeKey)).orElse(null);
        var craftServer = Bukkit.getServer() instanceof CraftServer craft ? craft : null;
        var server = craftServer == null ? null : craftServer.getServer();
        var gameRules = spy(new GameRules(net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS));
        doAnswer(call -> {
            GameRule<?> rule = call.getArgument(0);
            try {
                var value = world.getGameRuleValue(org.bukkit.craftbukkit.CraftGameRule.minecraftToBukkit(rule));
                return value == null ? call.callRealMethod() : value;
            } catch (UnsupportedOperationException unavailable) {
                return call.callRealMethod();
            }
        }).when(gameRules).get(any(GameRule.class));
        doAnswer(call -> {
            setGameRule(world, call.getArgument(0), call.getArgument(1));
            return null;
        }).when(gameRules).set(any(GameRule.class), any(), nullable(ServerLevel.class));
        var lootConfig = lootConfiguration(dimension);
        var regionAccess = new LevelRegionAccess(world, dimension);
        var border = worldBorder(worldAvailable.getAsBoolean() ? liveBorder.get() : null);
        var weather = mock(WeatherData.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "isRaining" -> world.hasStorm();
            case "isThundering" -> world.isThundering();
            case "getClearWeatherTime" -> world.getClearWeatherDuration();
            case "getRainTime" -> world.getWeatherDuration();
            case "getThunderTime" -> world.getThunderDuration();
            case "toString" -> "WeatherData{" + world.getKey() + "}";
            default -> throw new UnsupportedOperationException(call.getMethod().toString());
        }));
        var data = mock(io.papermc.paper.world.saveddata.PaperLevelOverrides.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "getLevelName" -> world.getName();
            case "isHardcore" -> world.isHardcore();
            case "getDifficulty" -> net.minecraft.world.Difficulty.valueOf(world.getDifficulty().name());
            case "isRaining" -> weather.isRaining();
            case "isThundering" -> weather.isThundering();
            case "getGameTime" -> world.getGameTime();
            case "getDayTime" -> world.getFullTime();
            case "getClearWeatherTime" -> weather.getClearWeatherTime();
            case "getRainTime" -> weather.getRainTime();
            case "getThunderTime" -> weather.getThunderTime();
            case "isDifficultyLocked" -> world.isHardcore();
            case "getSpawnPos" -> respawn(world, dimension).pos();
            case "getRespawnData" -> respawn(world, dimension);
            case "toString" -> "PaperLevelOverrides{" + world.getKey() + "}";
            default -> throw new UnsupportedOperationException(call.getMethod().toString());
        }));
        var chunks = mock(ServerChunkCache.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "hasChunk", "isChunkLoaded" -> world.isChunkLoaded(call.getArgument(0), call.getArgument(1));
            case "getChunk", "getChunkNow", "getChunkAtImmediately", "getChunkAtIfCachedImmediately",
                 "getChunkAtIfLoadedImmediately", "getChunkIfLoadedImmediately", "getChunkForLighting" ->
                loadedChunk((ServerLevel) ((ServerChunkCache) call.getMock()).getLevel(),
                    call.getArgument(0), call.getArgument(1));
            case "getLoadedChunksCount", "getFullChunksCount" -> world.getLoadedChunks().length;
            case "isPositionTicking" -> {
                Object position = call.getArgument(0);
                var pos = switch (position) {
                    case Long chunkKey -> ChunkPos.unpack(chunkKey);
                    case BlockPos blockPos -> ChunkPos.containing(blockPos);
                    case Entity entity -> ChunkPos.containing(entity.blockPosition());
                    default -> null;
                };
                yield pos != null && world.isChunkLoaded(pos.x(), pos.z());
            }
            case "toString" -> "ServerChunkCache{" + world.getKey() + "}";
            default -> throw new UnsupportedOperationException(call.getMethod().toString());
        }));
        // Inline interception includes final Canvas methods. Only the queries
        // below can run, and no method executes against a real NMS level.
        var attributes = net.minecraft.world.attribute.EnvironmentAttributeSystem.builder();
        if (dimensionType != null) attributes.addConstantLayer(dimensionType.value().attributes());
        var environment = attributes.build();
        var handle = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "getWorld" -> world;
            case "getCraftServer" -> craftServer;
            case "getLevel" -> call.getMock();
            case "getServer" -> server;
            case "getGameRules" -> gameRules;
            case "environmentAttributes" -> environment;
            case "getBlockFloorHeight", "getBlockCollisions", "getBlockCollisionsFromContext" -> call.callRealMethod();
            case "getScoreboard" -> {
                var manager = craftServer == null ? null : craftServer.getScoreboardManager();
                var main = manager == null ? null : manager.getMainScoreboard();
                if (main instanceof org.bukkit.craftbukkit.scoreboard.CraftScoreboard board
                        && board.getHandle() instanceof ServerScoreboard nms) yield nms;
                yield server == null ? null : server.getScoreboard();
            }
            case "recipeAccess" -> server == null ? null : server.getRecipeManager();
            case "isClientSide", "isDebug" -> false;
            case "getRandom" -> random;
            case "damageSources" -> new net.minecraft.world.damagesource.DamageSources(registries);
            case "paperConfig" -> lootConfig;
            case "enabledFeatures" -> net.minecraft.world.flag.FeatureFlags.VANILLA_SET;
            case "getDifficulty" -> net.minecraft.world.Difficulty.valueOf(world.getDifficulty().name());
            case "getSeaLevel" -> world.getSeaLevel();
            case "getLogicalHeight" -> world.getLogicalHeight();
            case "getChunk", "getChunkAt", "getChunkIfLoaded", "getChunkIfLoadedImmediately", "getChunkForCollisions" -> {
                var pos = call.getArguments().length == 1
                    ? ChunkPos.containing(call.getArgument(0, BlockPos.class))
                    : new ChunkPos(call.getArgument(0), call.getArgument(1));
                yield loadedChunk((ServerLevel) call.getMock(), pos.x(), pos.z());
            }
            case "getBlockEntity" -> {
                BlockPos pos = call.getArgument(0);
                var state = block.apply(pos);
                var tile = blockEntity((ServerLevel) call.getMock(), pos, state);
                if (call.getMethod().getReturnType() != Optional.class) yield tile;
                BlockEntityType<?> type = call.getArgument(1);
                yield tile != null && tile.getType() == type ? Optional.of(tile) : Optional.empty();
            }
            case "isLoaded", "hasChunkAt", "isLoadedAndInBounds" -> {
                BlockPos pos = call.getArgument(0);
                var level = (ServerLevel) call.getMock();
                yield (!call.getMethod().getName().equals("isLoadedAndInBounds") || level.isInWorldBounds(pos))
                    && world.isChunkLoaded(pos.getX() >> 4, pos.getZ() >> 4);
            }
            case "isPositionTickingWithEntitiesLoaded" -> chunks.isPositionTicking(call.getArgument(0, Long.class));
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
                if (call.getArguments().length == 0) yield maxY - minY + 1;
                var type = call.getArgument(0, Heightmap.Types.class);
                if (call.getArguments().length == 2) {
                    BlockPos pos = call.getArgument(1);
                    yield columnHeight(block, type, pos.getX(), pos.getZ(), minY, maxY);
                }
                yield columnHeight(block, type, call.getArgument(1), call.getArgument(2), minY, maxY);
            }
            case "getMinSectionY" -> minY >> 4;
            case "getMaxSectionY" -> maxY >> 4;
            case "getSectionsCount" -> (maxY >> 4) - (minY >> 4) + 1;
            case "getSectionIndex" -> (call.getArgument(0, Integer.class) >> 4) - (minY >> 4);
            case "getSectionIndexFromSectionY" -> call.getArgument(0, Integer.class) - (minY >> 4);
            case "getSectionYFromSectionIndex" -> call.getArgument(0, Integer.class) + (minY >> 4);
            case "getSeed" -> world.getSeed();
            case "getBiomeManager" -> regionAccess.biomeManager((ServerLevel) call.getMock(), true);
            case "getBiome" -> ((ServerLevel) call.getMock()).getBiomeManager().getBiome(call.getArgument(0));
            case "getNoiseBiome", "getUncachedNoiseBiome" ->
                noiseBiome((ServerLevel) call.getMock(), call.getArgument(0), call.getArgument(1), call.getArgument(2));
            case "getGameTime" -> world.getGameTime();
            case "getDayTime", "getDefaultClockTime" -> world.getFullTime();
            case "isRaining" -> world.hasStorm();
            case "isThundering" -> world.isThundering();
            case "isFlat" -> world.getWorldType() == org.bukkit.WorldType.FLAT;
            case "getMoonBrightness" -> moonBrightness(world.getFullTime());
            case "getSkyDarken" -> skyDarken(world);
            case "isDay" -> world.isDayTime();
            case "isNight" -> !world.isDayTime();
            case "getRainLevel" -> world.hasStorm() ? 1.0F : 0.0F;
            case "getThunderLevel" -> world.hasStorm() && world.isThundering() ? 1.0F : 0.0F;
            case "canSeeSky" -> skyLight.applyAsInt(call.getArgument(0)) == 15;
            case "getBrightness" -> {
                BlockPos pos = call.getArgument(1);
                yield call.getArgument(0) == LightLayer.SKY ? skyLight.applyAsInt(pos) : blockBrightness(block, pos);
            }
            case "getRawBrightness", "getMaxLocalRawBrightness" -> {
                BlockPos pos = call.getArgument(0);
                int darken = call.getArguments().length == 2 ? call.getArgument(1) : skyDarken(world);
                yield Math.max(skyLight.applyAsInt(pos) - darken, blockBrightness(block, pos));
            }
            case "getSharedSpawnPos" -> respawn(world, dimension).pos();
            case "getRespawnData" -> respawn(world, dimension);
            case "getWorldBorder" -> {
                var current = liveBorder.get();
                if (current == null) yield border;
                var snapshot = worldBorder(current);
                LEVEL_WORLD_BORDER.setVolatile((ServerLevel) call.getMock(), snapshot);
                yield snapshot;
            }
            case "players", "getPlayers", "getLocalPlayers" -> {
                Predicate<? super ServerPlayer> predicate = call.getArguments().length == 0 ? player -> true : call.getArgument(0);
                int limit = call.getArguments().length == 2 ? call.getArgument(1) : Integer.MAX_VALUE;
                yield world.getPlayers().stream().filter(CraftPlayer.class::isInstance).map(CraftPlayer.class::cast)
                    .map(CraftPlayer::getHandle).filter(java.util.Objects::nonNull).filter(predicate)
                    .limit(Math.max(0, limit)).toList();
            }
            case "getBlockState" -> {
                var state = block.apply(call.getArgument(0));
                yield state == null ? Blocks.VOID_AIR.defaultBlockState() : state;
            }
            case "getBlockStateIfLoaded", "getBlockStateIfLoadedAndInBounds" -> block.apply(call.getArgument(0));
            case "getFluidIfLoaded" -> {
                var state = block.apply(call.getArgument(0));
                yield state == null ? null : state.getFluidState();
            }
            case "getFluidState", "isEmptyBlock" -> {
                var state = block.apply(call.getArgument(0));
                if (state == null) state = Blocks.VOID_AIR.defaultBlockState();
                yield call.getMethod().getName().equals("getFluidState") ? state.getFluidState() : state.isAir();
            }
            case "getLevelData" -> data;
            case "getWeatherData" -> weather;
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
        bindField(ServerLevel.class, handle, "server", server);
        bindField(ServerLevel.class, handle, "chunkSource", chunks);
        bindField(ServerLevel.class, handle, "chunkTaskScheduler", regionAccess.scheduler());
        bindField(Level.class, handle, "dimension", dimension);
        bindField(Level.class, handle, "world", world);
        bindField(Level.class, handle, "isClientSide", false);
        bindField(Level.class, handle, "random", random);
        bindField(Level.class, handle, "levelData", data);
        if (registries != null) {
            bindField(Level.class, handle, "registryAccess", registries);
            if (dimensionType != null) bindField(Level.class, handle, "dimensionTypeRegistration", dimensionType);
            if (worldAvailable.getAsBoolean() && registries.lookup(Registries.BIOME).isPresent()) {
                regionAccess.biomeManager(handle, false);
            }
        }
        LEVEL_WORLD_BORDER.setVolatile(handle, border);
        bindField(ServerChunkCache.class, chunks, "chunkMap", chunkMap);
        if (craftServer != null) bindField(CraftWorld.class, world, "server", craftServer);
        bindField(CraftWorld.class, world, "world", handle);
        return handle;
    }

    private static <T> void setGameRule(CraftWorld world, GameRule<T> rule, Object value) {
        world.setGameRule(org.bukkit.craftbukkit.CraftGameRule.minecraftToBukkit(rule), rule.valueClass().cast(value));
    }

    private static float moonBrightness(long ticks) {
        return switch ((int) Math.floorMod(Math.floorDiv(ticks, 24_000L), 8L)) {
            case 0 -> 1.0F;
            case 1, 7 -> 0.75F;
            case 2, 6 -> 0.5F;
            case 3, 5 -> 0.25F;
            default -> 0.0F;
        };
    }

    private static int skyDarken(CraftWorld world) {
        if (world.getEnvironment() != World.Environment.NORMAL) return 0;
        double day = Math.floorMod(world.getTime() - 6_000, 24_000L) / 24_000.0;
        double sun = (day * 2 + 0.5 - Math.cos(day * Math.PI) / 2) / 3;
        double light = Mth.clamp(Math.cos(sun * 2 * Math.PI) * 2 + 0.2, 0, 1);
        if (world.hasStorm()) light *= 11.0 / 16;
        if (world.isThundering()) light *= 11.0 / 16;
        return (int) ((1 - light) * 11);
    }

    private static int blockBrightness(Function<BlockPos, BlockState> blocks, BlockPos pos) {
        var state = blocks.apply(pos);
        return state == null ? 0 : state.getLightEmission();
    }

    private static int columnHeight(Function<BlockPos, BlockState> blocks, Heightmap.Types type,
            int x, int z, int minY, int maxY) {
        var opaque = type.isOpaque();
        var pos = new BlockPos.MutableBlockPos();
        for (int y = maxY; y >= minY; y--) {
            var state = blocks.apply(pos.set(x, y, z));
            if (state == null) return minY;
            if (opaque.test(state)) return y + 1;
        }
        return minY;
    }

    private static LevelChunk loadedChunk(ServerLevel level, int x, int z) {
        return loadedChunk(level, x, z, biomes -> {
            var mounted = RustWorld.liveLevel(level.getWorld());
            return mounted == null ? null : mounted.ownedChunkSnapshot(x, z, biomes);
        });
    }

    private static int biomeY(ServerLevel level, int quartY) {
        return Mth.clamp(quartY, level.getMinY() >> 2, level.getMaxY() >> 2) << 2;
    }

    private static Holder<Biome> noiseBiome(ServerLevel level, int x, int y, int z) {
        var world = level.getWorld();
        var mounted = RustWorld.liveLevel(world);
        if (mounted != null && level.hasChunk(x >> 2, z >> 2)
                && Bukkit.isOwnedByCurrentRegion(world, x >> 2, z >> 2)) {
            return mounted.biomeHolder(x << 2, biomeY(level, y), z << 2);
        }
        var fallback = switch (world.getEnvironment()) {
            case NETHER -> Biomes.NETHER_WASTES;
            case THE_END -> Biomes.THE_END;
            default -> Biomes.PLAINS;
        };
        return level.registryAccess().lookupOrThrow(Registries.BIOME).getOrThrow(fallback);
    }

    private static BlockEntity blockEntity(ServerLevel level, BlockPos pos, BlockState state) {
        var mounted = RustWorld.liveLevel(level.getWorld());
        return blockEntity(level, pos, state, mounted == null ? null : mounted::tileFields);
    }

    static BlockEntity blockEntity(ServerLevel level, BlockPos pos, BlockState state,
            BiFunction<BlockPos, BlockState, CompoundTag> read) {
        if (state == null || !(state.getBlock() instanceof EntityBlock entity)) return null;
        var tile = entity.newBlockEntity(pos, state);
        if (read != null) {
            var fields = read.apply(pos, state);
            if (tile == null && !fields.isEmpty()) {
                tile = BlockEntity.loadStatic(pos, state, fields, level.registryAccess());
            } else if (tile != null) {
                tile.loadWithComponents(TagValueInput.create(ProblemReporter.DISCARDING, level.registryAccess(), fields));
            }
            if (tile != null) tile.setLevel(level);
        }
        return tile;
    }

    static LevelChunk loadedChunk(ServerLevel level, int x, int z, Function<Boolean, ByteBuffer> snapshot) {
        if (level == null || !level.hasChunk(x, z)) return null;
        var pos = new ChunkPos(x, z);
        // Views only query Rust-owned terrain. Even a required NMS lookup cannot
        // synchronously create or load a chunk on a Java plugin callback.
        var view = new AbstractMap<BlockPos, BlockEntity>() {
            @Override
            public BlockEntity get(Object key) {
                return key instanceof BlockPos at && ChunkPos.containing(at).equals(pos)
                    ? level.getBlockEntity(at) : null;
            }

            @Override
            public Set<Entry<BlockPos, BlockEntity>> entrySet() {
                var data = snapshot.apply(false);
                if (data == null) return Set.of();
                var tiles = new HashMap<BlockPos, BlockEntity>();
                for (int i = 0; data.hasRemaining(); i++) {
                    var state = Block.stateById(data.getInt());
                    if (!state.hasBlockEntity()) continue;
                    var at = new BlockPos(pos.getMinBlockX() + (i & 15), level.getMinY() + (i >> 8),
                        pos.getMinBlockZ() + ((i >> 4) & 15));
                    var tile = level.getBlockEntity(at);
                    if (tile != null) tiles.put(at, tile);
                }
                return Collections.unmodifiableMap(tiles).entrySet();
            }
        };
        var chunk = mock(LevelChunk.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "getLevel", "getHeightAccessorForGeneration" -> level;
            case "getPos" -> pos;
            case "getPersistedStatus", "getHighestGeneratedStatus" -> ChunkStatus.FULL;
            case "getFullStatus" -> level.hasChunk(x, z) ? FullChunkStatus.ENTITY_TICKING : FullChunkStatus.INACCESSIBLE;
            case "loaded", "isLoaded" -> level.hasChunk(x, z);
            case "getMinY" -> level.getMinY();
            case "getMaxY" -> level.getMaxY();
            case "getMinSectionY" -> level.getMinSectionY();
            case "getMaxSectionY" -> level.getMaxSectionY();
            case "getSectionsCount" -> level.getSectionsCount();
            case "getSectionIndex" -> (call.getArgument(0, Integer.class) >> 4) - level.getMinSectionY();
            case "getSectionIndexFromSectionY" -> call.getArgument(0, Integer.class) - level.getMinSectionY();
            case "getSectionYFromSectionIndex" -> call.getArgument(0, Integer.class) + level.getMinSectionY();
            case "isOutsideBuildHeight" -> call.getArgument(0) instanceof BlockPos at
                ? level.isOutsideBuildHeight(at) : level.isOutsideBuildHeight(call.getArgument(0, Integer.class).intValue());
            case "isInsideBuildHeight" -> call.getArgument(0) instanceof BlockPos at
                ? level.isInsideBuildHeight(at) : level.isInsideBuildHeight(call.getArgument(0, Integer.class).intValue());
            case "getSections" -> sections(level, snapshot, 0, level.getSectionsCount());
            case "getSection" -> sections(level, snapshot, call.getArgument(0), 1)[0];
            case "getHighestFilledSectionIndex", "getHighestSectionPosition", "isYSpaceEmpty" -> call.callRealMethod();
            case "isEmpty" -> ((LevelChunk) call.getMock()).getHighestFilledSectionIndex() == -1;
            case "getNoiseBiome" -> level.getNoiseBiome((x << 2) + (call.getArgument(0, Integer.class) & 3),
                biomeY(level, call.getArgument(1)) >> 2, (z << 2) + (call.getArgument(2, Integer.class) & 3));
            case "setNoiseBiome" -> {
                level.getWorld().setBiome(pos.getMinBlockX() + ((call.getArgument(0, Integer.class) & 3) << 2),
                    biomeY(level, call.getArgument(1)), pos.getMinBlockZ() + ((call.getArgument(2, Integer.class) & 3) << 2),
                    CraftBiome.minecraftHolderToBukkit(call.getArgument(3)));
                yield null;
            }
            case "getHeight" -> call.getArguments().length == 0 ? level.getHeight()
                : level.getHeight(call.getArgument(0), pos.getMinBlockX() + (call.getArgument(1, Integer.class) & 15),
                    pos.getMinBlockZ() + (call.getArgument(2, Integer.class) & 15)) - 1;
            case "getBlockState", "getBlockStateFinal", "getBlockStateIfLoaded", "moonrise$getBlock",
                 "getFluidState", "getFluidIfLoaded", "moonrise$getFluid" -> {
                var at = call.getArguments().length == 1 ? call.getArgument(0, BlockPos.class)
                    : new BlockPos(call.getArgument(0), call.getArgument(1), call.getArgument(2));
                var state = level.isOutsideBuildHeight(at) ? Blocks.AIR.defaultBlockState()
                    : level.getBlockState(new BlockPos(pos.getMinBlockX() + (at.getX() & 15), at.getY(),
                        pos.getMinBlockZ() + (at.getZ() & 15)));
                yield switch (call.getMethod().getName()) {
                    case "getFluidState", "getFluidIfLoaded", "moonrise$getFluid" -> state.getFluidState();
                    default -> state;
                };
            }
            case "getBlockEntity" -> {
                var tile = view.get(call.getArgument(0));
                if (call.getMethod().getReturnType() != Optional.class) yield tile;
                yield tile != null && tile.getType() == call.getArgument(1) ? Optional.of(tile) : Optional.empty();
            }
            case "getBlockEntities", "canvas$buildBlockEntityMap" -> view;
            case "getBlockEntitiesPos" -> Set.copyOf(view.keySet());
            case "getBlockEntityNbt" -> null;
            case "getBlockEntityNbtForSaving" -> {
                var tile = view.get(call.getArgument(0));
                if (tile == null) yield null;
                var tag = tile.saveWithFullMetadata(call.getArgument(1, HolderLookup.Provider.class));
                tag.putBoolean("keepPacked", false);
                yield tag;
            }
            case "getBlockEntitiesCount", "canvas$getBlockEntitiesCount" -> view.size();
            case "canvas$getAllBlockEntities" -> view.values().toArray(BlockEntity[]::new);
            case "canvas$iterateOverBlockEntities" -> {
                view.values().forEach(call.getArgument(0));
                yield null;
            }
            case "canvas$getFromBuckets", "canvas$containsPos" -> {
                var tile = view.get(new BlockPos(call.getArgument(0), call.getArgument(1), call.getArgument(2)));
                yield call.getMethod().getReturnType() == boolean.class ? tile != null : tile;
            }
            case "toString" -> "LevelChunk{" + level.getWorld().getKey() + " " + pos + "}";
            default -> throw new UnsupportedOperationException(call.getMethod().toString());
        }));
        bindField(net.minecraft.world.level.chunk.ChunkAccess.class, chunk, "blockEntities", view);
        return chunk;
    }

    private static LevelChunkSection[] sections(ServerLevel level, Function<Boolean, ByteBuffer> snapshot,
            int first, int count) {
        java.util.Objects.checkFromIndexSize(first, count, level.getSectionsCount());
        var data = snapshot.apply(true);
        if (data == null) throw new IllegalStateException("Chunk sections require a loaded, owned column");
        var factory = level.palettedContainerFactory();
        var biomes = level.registryAccess().lookupOrThrow(Registries.BIOME);
        int biomeBase = level.getHeight() * 256 * Integer.BYTES;
        var sections = new LevelChunkSection[count];
        for (int i = 0; i < count; i++) {
            int index = first + i;
            var section = new LevelChunkSection(factory);
            for (int cell = 0; cell < 4096; cell++) {
                var state = Block.stateById(data.getInt(((index << 12) + cell) * Integer.BYTES));
                section.setBlockState(cell & 15, cell >> 8, (cell >> 4) & 15, state, false);
            }
            for (int quart = 0; quart < 64; quart++) {
                int id = data.getInt(biomeBase + ((index << 6) + quart) * Integer.BYTES);
                section.setNoiseBiome(quart & 3, quart >> 4, (quart >> 2) & 3, biomes.get(id).orElseThrow());
            }
            sections[i] = section;
        }
        return sections;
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
            field(owner, name).set(target, value);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException("Could not bind " + owner.getSimpleName() + "." + name, error);
        }
    }

    private static Field field(Class<?> owner, String name) throws NoSuchFieldException {
        var field = owner.getDeclaredField(name);
        field.setAccessible(true);
        return field;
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

        synchronized BiomeManager biomeManager(ServerLevel level, boolean requireSeed) {
            if (biomeManager == null) {
                long seed;
                try {
                    seed = world.getSeed();
                } catch (IllegalStateException | UnsupportedOperationException unavailable) {
                    // Seed metadata may arrive after the level handle is exposed.
                    if (requireSeed) throw unavailable;
                    return null;
                }
                biomeManager = new BiomeManager(level::getNoiseBiome, BiomeManager.obfuscateSeed(seed));
                bindField(Level.class, level, "biomeManager", biomeManager);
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
    private static WorldBorder worldBorder(org.bukkit.WorldBorder live) {
        if (live == null) {
            var border = new WorldBorder();
            border.applyInitialSettings(0);
            return border;
        }
        var center = live.getCenter();
        var border = new WorldBorder(new WorldBorder.Settings(center.getX(), center.getZ(),
            live.getDamageAmount(), live.getDamageBuffer(), live.getWarningDistance(), live.getWarningTimeTicks(),
            live.getSize(), 0, 0));
        border.applyInitialSettings(0);
        return border;
    }

    // Mockito reserves equals/hashCode for identity. Generate one subclass per
    // coordinate type so value equality and all other calls reach the handler.
    private static final Function<InvocationHandler, CraftChunk> CHUNK = factory(CraftChunk.class);
    private static final Function<InvocationHandler, CraftBlock> BLOCK = factory(CraftBlock.class);
    private static final MethodHandle CHUNK_X = finalFieldSetter(CraftChunk.class, "x");
    private static final MethodHandle CHUNK_Z = finalFieldSetter(CraftChunk.class, "z");
    private static final MethodHandle CHUNK_LEVEL = finalFieldSetter(CraftChunk.class, "level");
    private static final MethodHandle BLOCK_POSITION = finalFieldSetter(CraftBlock.class, "position");
    private static final MethodHandle BLOCK_LEVEL = finalFieldSetter(CraftBlock.class, "level");
    private static final VarHandle LEVEL_WORLD_BORDER;

    static {
        try {
            LEVEL_WORLD_BORDER = MethodHandles.privateLookupIn(ServerLevel.class, MethodHandles.lookup())
                .findVarHandle(ServerLevel.class, "worldBorder", WorldBorder.class);
        } catch (ReflectiveOperationException error) {
            throw new ExceptionInInitializerError(error);
        }
    }

    // VarHandles for final fields are read-only. Cache typed setters so the
    // coordinate factories can initialize skipped fields without boxing.
    private static MethodHandle finalFieldSetter(Class<?> owner, String name) {
        try {
            return MethodHandles.lookup().unreflectSetter(field(owner, name));
        } catch (ReflectiveOperationException error) {
            throw new ExceptionInInitializerError(error);
        }
    }

    static CraftChunk chunk(int x, int z, ServerLevel level, InvocationHandler dispatch) {
        var chunk = CHUNK.apply(dispatch);
        try {
            CHUNK_X.invokeExact(chunk, x);
            CHUNK_Z.invokeExact(chunk, z);
            CHUNK_LEVEL.invokeExact(chunk, level);
        } catch (Throwable error) {
            throw new IllegalStateException("Could not initialize CraftChunk fields", error);
        }
        return chunk;
    }

    static CraftBlock block(BlockPos pos, ServerLevel level, InvocationHandler dispatch) {
        var block = BLOCK.apply(dispatch);
        try {
            BLOCK_POSITION.invokeExact(block, pos);
            BLOCK_LEVEL.invokeExact(block, (LevelAccessor) level);
        } catch (Throwable error) {
            throw new IllegalStateException("Could not initialize CraftBlock fields", error);
        }
        return block;
    }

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
