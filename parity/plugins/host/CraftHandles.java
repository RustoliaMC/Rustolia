import com.mojang.authlib.GameProfile;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Function;
import net.bytebuddy.ByteBuddy;
import net.bytebuddy.dynamic.loading.ClassLoadingStrategy;
import net.bytebuddy.dynamic.scaffold.subclass.ConstructorStrategy;
import net.bytebuddy.implementation.InvocationHandlerAdapter;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.level.ServerChunkCache;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.border.WorldBorder;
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
        when(player.getHandle()).thenReturn(handle);
        when(player.getServer()).thenReturn(org.bukkit.Bukkit.getServer());
        when(player.getEntityId()).thenReturn(id);
        when(player.getName()).thenReturn(profile.name());
        when(player.getUniqueId()).thenReturn(profile.id());
        when(player.getPlayer()).thenReturn(player);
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
            case "toString" -> "ServerChunkCache{" + world.getKey() + "}";
            default -> throw new UnsupportedOperationException(call.getMethod().toString());
        }));
        // Inline interception includes final Canvas methods. Only the queries
        // below can run, and no method executes against a real NMS level.
        var handle = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "getWorld" -> world;
            case "getServer" -> ((CraftServer) Bukkit.getServer()).getServer();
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
            case "getLevelData" -> data;
            case "hasChunk" -> world.isChunkLoaded(call.getArgument(0), call.getArgument(1));
            case "getChunkSource" -> chunks;
            case "toString" -> "ServerLevel{" + world.getKey() + "}";
            default -> throw new UnsupportedOperationException(call.getMethod().toString());
        }));
        doReturn(handle).when(chunks).getLevel();
        try {
            var levelDataField = ServerLevel.class.getDeclaredField("serverLevelData");
            levelDataField.setAccessible(true);
            levelDataField.set(handle, data);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException("Could not bind ServerLevel.serverLevelData", error);
        }
        return handle;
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
