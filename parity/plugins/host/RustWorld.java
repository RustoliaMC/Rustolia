import com.google.common.base.Preconditions;
import io.papermc.paper.math.Position;
import io.papermc.paper.world.PaperWorldClock;
import io.papermc.paper.world.WorldClock;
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
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Proxy;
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
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.IntUnaryOperator;
import java.util.function.Predicate;
import java.util.function.Supplier;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.Registries;
import net.minecraft.world.level.BlockGetter;
import net.minecraft.world.level.ClipContext;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.HitResult;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.clock.WorldClocks;
import net.minecraft.world.level.block.AbstractCauldronBlock;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LeavesBlock;
import net.minecraft.world.level.block.SpreadingSnowyBlock;
import net.minecraft.world.level.block.state.BlockState;
import org.bukkit.Chunk;
import org.bukkit.FluidCollisionMode;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Biome;
import org.bukkit.block.Block;
import org.bukkit.block.data.BlockData;
import org.bukkit.block.TileState;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.CraftBiome;
import org.bukkit.craftbukkit.block.CraftBlockState;
import org.bukkit.entity.Entity;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.EntityTeleportEvent;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Item;
import org.bukkit.entity.LightningStrike;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.event.world.ClockTimeSkipEvent;
import org.bukkit.event.world.TimeSkipEvent;
import org.bukkit.event.weather.LightningStrikeEvent;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.inventory.EntityEquipment;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.craftbukkit.util.CraftMagicNumbers;
import org.bukkit.util.BoundingBox;
import org.bukkit.util.RayTraceResult;
import org.bukkit.util.Vector;
import org.bukkit.plugin.Plugin;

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
    private final MethodHandle chunkAt, get, set, action, machine, configFlags;
    private final boolean live;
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
    private net.minecraft.server.level.ServerLevel levelHandle;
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
    private final MethodHandle loadedChunks;

    RustWorld(SymbolLookup symbols, ThreadLocal<Long> clock) {
        this(symbols, clock, null, 0);
    }

    static RustWorld live(SymbolLookup symbols, RustApiBridge api, int dimension) {
        return new RustWorld(symbols, null, api, dimension);
    }

    private RustWorld(SymbolLookup symbols, ThreadLocal<Long> clock, RustApiBridge api, int dimension) {
        var linker = Linker.nativeLinker();
        this.api = api;
        this.dimension = dimension;
        live = api != null;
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
            set = MethodHandles.insertArguments(linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_block_set"),
                FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT)), 0, dimension);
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
        var hardcore = live && Boolean.parseBoolean(
            PluginProbe.serverProperties(PluginLibraries.serverRoot()).getProperty("hardcore", "false"));
        var worldName = switch (dimension) {
            case 1 -> levelName + "_nether";
            case 2 -> levelName + "_the_end";
            default -> levelName;
        };
        world = CraftHandles.world((proxy, method, args) -> switch (method.getName()) {
            case "getHandle" -> levelHandle((org.bukkit.craftbukkit.CraftWorld) proxy);
            case "isHardcore" -> hardcore;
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
                ViewerEffects.spawnWorldParticle((World) proxy, viewerChanges, method, args);
                yield null;
            }
            case "spawnEntity" -> {
                if (!live || args.length != 2) throw new UnsupportedOperationException(method.toString());
                var at = worldLocation((Location) args[0]).clone();
                var type = (EntityType) args[1];
                if (type == null) throw new IllegalArgumentException("Entity type is required");
                if (type == EntityType.UNKNOWN) throw new UnsupportedOperationException("Unknown entity type");
                int id = api.spawnEntity(dimension, type.getKey().toString(),
                    at.getX(), at.getY(), at.getZ(), at.getYaw(), at.getPitch());
                if (id == -2) throw new IllegalStateException("Entity spawn requires the destination region owner");
                if (id <= 0) throw new UnsupportedOperationException("Entity spawn is unavailable");
                yield spawnedEntity(id);
            }
            case "createExplosion" -> {
                if (!live) throw new UnsupportedOperationException(method.toString());
                var first = method.getParameterTypes()[0];
                int powerIndex = first == Location.class ? 1 : 3;
                if ((first != Location.class && first != double.class) || args.length > powerIndex + 3) {
                    throw new UnsupportedOperationException(method.toString());
                }
                double x, y, z;
                if (first == Location.class) {
                    var at = worldLocation((Location) args[0]);
                    x = at.getX();
                    y = at.getY();
                    z = at.getZ();
                } else {
                    x = (double) args[0];
                    y = (double) args[1];
                    z = (double) args[2];
                }
                float power = (float) args[powerIndex];
                if (!Double.isFinite(x) || !Double.isFinite(y) || !Double.isFinite(z)
                    || !Float.isFinite(power) || power < 0) {
                    throw new IllegalArgumentException("Explosion requires finite coordinates and finite non-negative power");
                }
                boolean fire = args.length > powerIndex + 1 && (boolean) args[powerIndex + 1];
                boolean blocks = args.length <= powerIndex + 2 || (boolean) args[powerIndex + 2];
                int result = api.createExplosion(dimension, x, y, z, power, fire, blocks);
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
                if (!live || args.length != 2) throw new UnsupportedOperationException(method.toString());
                var at = worldLocation((Location) args[0]).clone();
                var stack = (ItemStack) args[1];
                if (stack == null || stack.isEmpty() || stack.getType().isAir() || stack.getAmount() <= 0) {
                    throw new IllegalArgumentException("A non-empty item stack is required");
                }
                var nms = CraftItemStack.asNMSCopy(stack);
                boolean natural = method.getName().equals("dropItemNaturally");
                int id = api.dropItem(dimension, at.getX(), at.getY(), at.getZ(), natural,
                    PlayerInventoryView.stackPayload(nms));
                if (id == -2) throw new IllegalStateException("Item drop requires the destination region owner");
                if (id <= 0) throw new UnsupportedOperationException("Item drop is unavailable");
                yield (Item) spawnedEntity(id);
            }
            case "getHighestBlockYAt", "getHighestBlockAt" -> {
                if (!live) throw new UnsupportedOperationException(method.toString());
                int x, z;
                if (args.length == 1) {
                    var at = worldLocation((Location) args[0]);
                    x = at.getBlockX();
                    z = at.getBlockZ();
                } else if (args.length == 2 && args[0] instanceof Integer blockX) {
                    x = blockX;
                    z = (int) args[1];
                } else {
                    throw new UnsupportedOperationException(method.toString());
                }
                int y = api.highestBlockY(dimension, x, z);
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
                if (!live) throw new UnsupportedOperationException(method.toString());
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                if (args.length < 5) throw new UnsupportedOperationException(method.toString());
                var start = (Position) args[0];
                var direction = (Vector) args[1];
                double distance = (double) args[2];
                validateRay(start, direction);
                if (method.getName().equals("rayTraceEntities")) {
                    yield rayTraceEntities(start, direction, distance, (double) args[3], entityFilter(args[4]));
                }
                boolean combined = method.getName().equals("rayTrace");
                var blocks = rayTraceBlocks(start, direction, distance, (FluidCollisionMode) args[3],
                    (boolean) args[4], blockFilter(args[combined ? 7 : 5]));
                if (!combined) yield blocks;
                double limit = blocks == null ? distance : start.toVector().distance(blocks.getHitPosition());
                var entities = rayTraceEntities(start, direction, limit, (double) args[5], entityFilter(args[6]));
                yield blocks == null || entities != null
                    && start.toVector().distanceSquared(entities.getHitPosition()) < limit * limit ? entities : blocks;
            }
            case "getNearbyPlayers" -> {
                if (!live || args.length != 4 || !(args[3] instanceof Double z)) {
                    throw new UnsupportedOperationException(method.toString());
                }
                yield nearbyPlayers(worldLocation((Location) args[0]), (double) args[1], (double) args[2], z);
            }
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
                if (mounted == null) throw new UnsupportedOperationException(method.toString());
                yield mounted.metadata.weather((World) proxy, dimension, method.getName(), args);
            }
            case "getSpawnLimit", "getTicksPerSpawns", "setSpawnLimit", "setTicksPerSpawns" -> {
                if (limits == null) throw new UnsupportedOperationException(method.toString());
                yield limits.invoke(dimension, method.getName(), args);
            }
            case "getViewDistance", "getNoTickViewDistance", "getSendViewDistance",
                 "setViewDistance", "setNoTickViewDistance", "setSendViewDistance",
                 "getSimulationDistance", "setSimulationDistance" -> {
                if (distances == null) throw new UnsupportedOperationException(method.toString());
                yield distances.invoke(dimension, method.getName(), args);
            }
            case "getGameRules", "getGameRuleValue", "getGameRuleDefault", "isGameRule",
                 "setGameRule", "setGameRuleValue", "getPVP", "setPVP", "getDifficulty", "setDifficulty" -> {
                if (rules == null) throw new UnsupportedOperationException(method.toString());
                yield rules.invoke(dimension, method, args);
            }
            case "getTime", "getFullTime", "getDefaultClock", "setTime", "setFullTime", "getGameTime",
                 "isClockPaused", "setClockPaused", "getClockRate", "setClockRate",
                 "getSpawnLocation", "setSpawnLocation", "getSeed", "getUID" -> {
                if (!live && method.getName().equals("getTime")) yield clock.get();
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
                // Both generate modes return a coordinate view. Only Rust can load terrain.
                yield chunk((int) args[0], (int) args[1]);
            }
            case "getChunkAtAsync", "getChunkAtAsyncUrgently" -> {
                requireLive();
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                int x = (int) args[0];
                int z = (int) args[1];
                @SuppressWarnings("unchecked")
                var callback = (java.util.function.Consumer<? super Chunk>) args[4];
                Preconditions.checkArgument(callback != null, "callback cannot be null");
                mounted.chunkAsync(dimension, x, z, (boolean) args[2], (boolean) args[3],
                    loaded -> callback.accept(loaded ? chunkView(x, z) : null));
                yield null;
            }
            case "isChunkGenerated" -> {
                requireLive();
                yield api.worldChunkGenerated(dimension, (int) args[0], (int) args[1]);
            }
            case "getLoadedChunks" -> {
                requireLive();
                var positions = LiveHost.readWords(loadedChunks, dimension);
                var chunks = new Chunk[positions.length];
                for (int i = 0; i < positions.length; ++i) {
                    chunks[i] = chunk((int) (positions[i] >> 32), (int) positions[i]);
                }
                yield chunks;
            }
            case "isChunkLoaded" -> {
                if (!live) throw new UnsupportedOperationException(method.toString());
                if (args.length == 2) yield api.worldChunkLoaded(dimension, (int) args[0], (int) args[1]);
                var chunk = (Chunk) args[0];
                Preconditions.checkArgument(chunk != null, "null chunk");
                yield chunk.getWorld() == proxy && api.worldChunkLoaded(dimension, chunk.getX(), chunk.getZ());
            }
            case "getBiome" -> {
                if (method.isDefault()) yield CraftHandles.WORLD_DEFAULT;
                yield biome((int) args[0], (int) args[1], (int) args[2]);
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
                if (limits != null && method.isDefault() && (method.getName().endsWith("SpawnLimit")
                    || method.getName().startsWith("getTicksPer") && method.getName().endsWith("Spawns")
                    || method.getName().startsWith("setTicksPer") && method.getName().endsWith("Spawns")))
                    yield CraftHandles.WORLD_DEFAULT;
                throw new UnsupportedOperationException(method.toString());
            }
        });
    }

    private Biome biome(int x, int y, int z) {
        if (!live) throw new UnsupportedOperationException("Biomes require a live world");
        int id = api.biome(dimension, x, y, z, -1);
        var registry = CraftRegistry.getMinecraftRegistry(Registries.BIOME);
        return CraftBiome.minecraftHolderToBukkit(registry.get(id).orElseThrow());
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

    private List<Player> nearbyPlayers(Location center, double x, double y, double z) {
        if (!validRadius(x) || !validRadius(y) || !validRadius(z)) {
            throw new IllegalArgumentException("Radii must be finite and non-negative");
        }
        var nearby = new ArrayList<Player>();
        for (var player : org.bukkit.Bukkit.getOnlinePlayers()) {
            if (!player.isOnline()) continue;
            Location at;
            try {
                at = player.getLocation();
            } catch (IllegalStateException disconnected) {
                // A login can retire between the roster and position reads.
                continue;
            }
            if (at.getWorld() == world
                && Math.abs(at.getX() - center.getX()) <= x
                && Math.abs(at.getY() - center.getY()) <= y
                && Math.abs(at.getZ() - center.getZ()) <= z) {
                nearby.add(player);
            }
        }
        return nearby;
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

    private RayTraceResult rayTraceBlocks(Position start, Vector direction, double distance,
                                          FluidCollisionMode fluids, boolean ignorePassable,
                                          Predicate<? super Block> filter) {
        Preconditions.checkArgument(fluids != null, "FluidCollisionMode cannot be null");
        if (distance < 0) return null;
        var offset = direction.clone().normalize().multiply(distance);
        var from = new Vec3(start.x(), start.y(), start.z());
        var to = from.add(offset.getX(), offset.getY(), offset.getZ());
        if (!Double.isFinite(to.x) || !Double.isFinite(to.y) || !Double.isFinite(to.z)) return null;
        var context = new ClipContext(from, to, ignorePassable ? ClipContext.Block.COLLIDER : ClipContext.Block.OUTLINE,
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
        // BlockGetter uses the pinned DDA and voxel/interaction shapes. A
        // missing column ends the trace without loading or crossing to its owner.
        BlockGetter reader = new BlockGetter() {
            @Override public int getMinY() { return world.getMinHeight(); }
            @Override public int getHeight() { return world.getMaxHeight() - getMinY(); }
            @Override public net.minecraft.world.level.block.entity.BlockEntity getBlockEntity(BlockPos pos) { return null; }
            @Override public BlockState getBlockStateIfLoaded(BlockPos pos) {
                int y = pos.getY();
                if (y < getMinY() || y >= world.getMaxHeight()) return Blocks.AIR.defaultBlockState();
                int id = rawStateIdAt(pos.getX(), y, pos.getZ());
                return id < 0 ? null : net.minecraft.world.level.block.Block.stateById(id);
            }
            @Override public BlockState getBlockState(BlockPos pos) {
                return Objects.requireNonNullElse(getBlockStateIfLoaded(pos), Blocks.AIR.defaultBlockState());
            }
            @Override public net.minecraft.world.level.material.FluidState getFluidIfLoaded(BlockPos pos) {
                var state = getBlockStateIfLoaded(pos);
                return state == null ? null : state.getFluidState();
            }
            @Override public net.minecraft.world.level.material.FluidState getFluidState(BlockPos pos) {
                return getBlockState(pos).getFluidState();
            }
            @Override public BlockHitResult clip(ClipContext ray, BlockPos pos, Predicate<? super Block> canCollide) {
                if (canCollide != null) {
                    var state = getBlockStateIfLoaded(pos);
                    if (state != null && !state.isAir()
                        && !canCollide.test(block(pos.getX(), pos.getY(), pos.getZ()))) return null;
                }
                return BlockGetter.super.clip(ray, pos, null);
            }
        };
        var hit = BlockGetter.traverseBlocks(first, last, context, (ray, pos) -> reader.clip(ray, pos, filter), ray -> null);
        if (hit == null || hit.getType() == HitResult.Type.MISS) return null;
        var pos = hit.getBlockPos();
        var at = hit.getLocation();
        return new RayTraceResult(new Vector(at.x, at.y, at.z), block(pos.getX(), pos.getY(), pos.getZ()),
            org.bukkit.craftbukkit.block.CraftBlock.notchToBlockFace(hit.getDirection()));
    }

    private RayTraceResult rayTraceEntities(Position start, Vector direction, double distance,
                                            double raySize, Predicate<? super Entity> filter) {
        if (distance < 0) return null;
        var origin = start.toVector();
        var delta = direction.clone().normalize().multiply(distance);
        var search = BoundingBox.of(origin, origin).expandDirectional(delta).expand(raySize);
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
        for (var player : world.getPlayers()) {
            BoundingBox body;
            try {
                if (player.getWorld() != world) continue;
                body = player.getBoundingBox();
            } catch (IllegalStateException disconnected) {
                continue;
            }
            if (area.overlaps(body) && (filter == null || filter.test(player))) result.add(player);
        }
        for (var view : api.entityViews(dimension, 0)) {
            if (!area.overlaps(entityBounds(view))) continue;
            var entity = entityHandle(view);
            if (filter == null || filter.test(entity)) result.add(entity);
        }
        return result;
    }

    private static BoundingBox entityBounds(RustApiBridge.EntityView view) {
        return new BoundingBox(view.minX(), view.minY(), view.minZ(), view.maxX(), view.maxY(), view.maxZ());
    }

    private Location entityLocation(RustApiBridge.EntityView view) {
        return new Location(world, view.x(), view.y(), view.z(), view.yaw(), view.pitch());
    }

    Entity liveEntity(UUID uuid) {
        if (api == null) return null;
        int id = api.entityId(dimension, uuid);
        if (id <= 0) return null;
        var views = api.entityViews(dimension, id);
        return views.isEmpty() || !views.getFirst().uuid().equals(uuid) ? null : entityHandle(views.getFirst());
    }

    private record EntityBinding(RustWorld level, RustApiBridge.EntityView view) {}

    Entity liveEntity(int id) {
        if (id <= 0) return null;
        for (var player : world.getPlayers()) {
            if (player.getEntityId() == id) return player;
        }
        var views = api.entityViews(dimension, id);
        return views.isEmpty() ? null : entityHandle(views.getFirst());
    }

    private Entity spawnedEntity(int id) {
        var views = api.entityViews(dimension, id);
        if (views.isEmpty()) throw new IllegalStateException("Spawned entity is unavailable");
        return entityHandle(views.getFirst());
    }

    private static RustApiBridge.EntityView detachedLightning(int id, PluginLightning pending) {
        if (pending.uuid == null) throw new IllegalStateException("Lightning identity is unavailable");
        double x = pending.at.getX(), y = pending.at.getY(), z = pending.at.getZ();
        return new RustApiBridge.EntityView(id, pending.uuid, "minecraft:lightning_bolt", pending.effect ? 16 : 0,
            Float.NaN, Float.NaN, Double.NaN, x, y, z, 0, 0, x, y, z, x, y, z, null, new byte[0]);
    }

    private Entity entityHandle(RustApiBridge.EntityView initial) {
        synchronized (entityHandles) {
            for (EntityReference collected; (collected = (EntityReference) collectedEntities.poll()) != null;) {
                entityHandles.remove(collected.uuid, collected);
            }
            var reference = entityHandles.get(initial.uuid());
            var handle = reference == null ? null : reference.get();
            if (handle != null && handle.getEntityId() == initial.id()) return handle;
            var type = org.bukkit.Registry.ENTITY_TYPE.get(org.bukkit.NamespacedKey.fromString(initial.type()));
            if (type == null) type = EntityType.UNKNOWN;
            var entityType = type;
            Class<? extends Entity> entityClass = type.getEntityClass();
            if (entityClass == null) entityClass = Entity.class;
            var lastDamage = new java.util.concurrent.atomic.AtomicReference<EntityDamageEvent>();
            var binding = new java.util.concurrent.atomic.AtomicReference<>(new EntityBinding(this, initial));
            handle = adapter(entityClass, (proxy, method, args) -> {
                var currentBinding = binding.get();
                var level = currentBinding.level();
                var view = currentBinding.view();
                int dimension = level.dimension;
                return switch (method.getName()) {
                case "getEntityId" -> view.id();
                case "getUniqueId" -> view.uuid();
                case "getPersistentDataContainer" ->
                    new LivePersistentData(api, RustApiBridge.PersistentHolder.ENTITY, dimension, view.id(), 0);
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
                case "teleport" -> throw new UnsupportedOperationException("Use teleportAsync for region-threaded worlds");
                case "teleportAsync" -> level.teleportAsync((Entity) proxy, binding, currentBinding, (Location) args[0]);
                case "getEquipment" -> {
                    if (Float.isNaN(view.maxHealth()) && entityType != EntityType.ARMOR_STAND) {
                        throw new UnsupportedOperationException(method.toString());
                    }
                    yield level.equipment((LivingEntity) proxy);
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
                    if (Float.isNaN(current.maxHealth())) throw new UnsupportedOperationException(method.toString());
                    yield (double) current.maxHealth();
                }
                case "getAttribute" -> {
                    var attribute = (org.bukkit.attribute.Attribute) args[0];
                    Preconditions.checkArgument(attribute != null, "attribute cannot be null");
                    if (!attribute.equals(org.bukkit.attribute.Attribute.MAX_HEALTH)
                        || Float.isNaN(level.currentOrInitial(view).maxHealth())) yield null;
                    yield adapter(org.bukkit.attribute.AttributeInstance.class, (instance, access, values) ->
                        switch (access.getName()) {
                            case "getAttribute" -> attribute;
                            case "getValue" -> (double) level.currentOrInitial(view).maxHealth();
                            case "getBaseValue" -> level.currentOrInitial(view).baseHealth();
                            default -> throw new UnsupportedOperationException(access.toString());
                        });
                }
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
                    if (args.length > 1 && method.getParameterTypes()[1] != Entity.class) {
                        throw new UnsupportedOperationException(method.toString());
                    }
                    double amount = (double) args[0];
                    if (!Double.isFinite(amount)) throw new IllegalArgumentException("Damage must be finite");
                    checkEntityWrite(api.checkMobOwner(dimension, view.id()));
                    Entity source = args.length == 1 ? null : (Entity) args[1];
                    var event = CommandBridge.fireDamage(org.bukkit.Bukkit.getPluginManager(), (Entity) proxy, amount, source);
                    double damage = event.getFinalDamage();
                    if (!event.isCancelled() && Double.isFinite(damage) && damage > 0.0
                        && level.currentEntity(view) != null) {
                        var previous = lastDamage.getAndSet(event);
                        try {
                            checkEntityWrite(api.damageMob(dimension, view.id(), damage, source == null ? 0 : source.getEntityId()));
                        } catch (RuntimeException | Error error) {
                            lastDamage.compareAndSet(event, previous);
                            throw error;
                        }
                    }
                    yield null;
                }
                case "getItemStack" -> {
                    var payload = level.currentOrInitial(view).item();
                    if (payload.length == 0) throw new IllegalStateException("Live item stack is unavailable");
                    yield decodeStack(payload);
                }
                case "customName", "getCustomName", "setCustomName" -> {
                    if (args == null) {
                        var name = level.currentOrInitial(view).customName();
                        yield method.getName().equals("customName") && name != null ? Component.text(name) : name;
                    }
                    String name;
                    if (args[0] instanceof Component component) {
                        name = PlainTextComponentSerializer.plainText().serialize(component);
                    } else {
                        var legacy = (String) args[0];
                        var converted = legacy == null ? null : org.bukkit.craftbukkit.util.CraftChatMessage.fromStringOrNull(
                            legacy.substring(0, Math.min(256, legacy.length())));
                        name = converted == null ? null : converted.getString();
                    }
                    checkEntityWrite(api.editEntity(dimension, view.id(), 0, -1, name));
                    yield null;
                }
                case "isCustomNameVisible" -> level.currentOrInitial(view).flag(0);
                case "isGlowing" -> level.currentOrInitial(view).flag(1);
                case "isSilent" -> level.currentOrInitial(view).flag(2);
                case "isInvulnerable", "isMarkedInvulnerable" -> level.currentOrInitial(view).flag(3);
                case "setCustomNameVisible", "setGlowing", "setSilent", "setInvulnerable" -> {
                    int field = switch (method.getName()) {
                        case "setCustomNameVisible" -> 1;
                        case "setGlowing" -> 2;
                        case "setSilent" -> 3;
                        default -> 4;
                    };
                    checkEntityWrite(api.editEntity(dimension, view.id(), field, (boolean) args[0] ? 1 : 0, null));
                    yield null;
                }
                default -> EntityAdapterDefaults.read(proxy, method);
                };
            });
            entityHandles.put(initial.uuid(), new EntityReference(initial.uuid(), handle, collectedEntities));
            return handle;
        }
    }

    private RustApiBridge.EntityView currentEntity(RustApiBridge.EntityView initial) {
        var views = api.entityViews(dimension, initial.id());
        return !views.isEmpty() && views.getFirst().uuid().equals(initial.uuid()) ? views.getFirst() : null;
    }

    private RustApiBridge.EntityView currentOrInitial(RustApiBridge.EntityView initial) {
        return Objects.requireNonNullElse(currentEntity(initial), initial);
    }

    private static void checkEntityWrite(int status) {
        if (status == -2) throw new IllegalStateException("Not on entity owner");
        if (status < 0) throw new UnsupportedOperationException("Entity edit is unavailable");
    }

    private CompletableFuture<Boolean> teleportAsync(Entity entity,
            java.util.concurrent.atomic.AtomicReference<EntityBinding> binding, EntityBinding source, Location location) {
        Preconditions.checkArgument(location != null, "location cannot be null");
        var target = location.clone();
        Preconditions.checkArgument(target.getWorld() != null, "Target world cannot be null");
        target.checkFinite();
        var initial = source.view();
        return api.teleportEntityAsync(dimension, initial, () -> {
            var current = currentEntity(initial);
            if (current == null || binding.get() != source) return null;
            var event = new EntityTeleportEvent(entity, entityLocation(current), target);
            org.bukkit.Bukkit.getPluginManager().callEvent(event);
            var to = event.getTo();
            if (event.isCancelled() || to == null || to.getWorld() == null) return null;
            to.checkFinite();
            return new RustApiBridge.EntityDestination(mounted.index(to.getWorld()),
                to.getX(), to.getY(), to.getZ(), to.getYaw(), to.getPitch());
        }, (targetWorld, id) -> {
            var level = mounted.level(targetWorld.dimension());
            if (level == null) return;
            var views = api.entityViews(targetWorld.dimension(), id);
            if (views.isEmpty() || !views.getFirst().uuid().equals(initial.uuid())) return;
            var moved = new EntityBinding(level, views.getFirst());
            if (binding.compareAndSet(source, moved)) {
                synchronized (level.entityHandles) {
                    level.entityHandles.put(initial.uuid(), new EntityReference(initial.uuid(), entity, level.collectedEntities));
                }
            }
        });
    }

    private static ItemStack decodeStack(byte[] bytes) {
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

    private static int equipmentSlot(EquipmentSlot slot) {
        Preconditions.checkArgument(slot != null, "slot must not be null");
        return switch (slot) {
            case HAND -> 0;
            case OFF_HAND -> 1;
            case FEET -> 2;
            case LEGS -> 3;
            case CHEST -> 4;
            case HEAD -> 5;
            default -> throw new UnsupportedOperationException("Unsupported equipment slot: " + slot);
        };
    }

    private EntityEquipment equipment(LivingEntity holder) {
        int id = holder.getEntityId();
        return adapter(EntityEquipment.class, (proxy, method, args) -> switch (method.getName()) {
            case "getHolder" -> holder;
            case "getItem" -> readEquipment(id, equipmentSlot((EquipmentSlot) args[0]));
            case "setItem" -> {
                writeEquipment(id, equipmentSlot((EquipmentSlot) args[0]), (ItemStack) args[1]);
                yield null;
            }
            case "getArmorContents" -> new ItemStack[] {
                readEquipment(id, 2), readEquipment(id, 3), readEquipment(id, 4), readEquipment(id, 5)
            };
            case "setArmorContents" -> {
                var armor = (ItemStack[]) args[0];
                for (int i = 0; i < 4; i++) writeEquipment(id, i + 2, armor != null && i < armor.length ? armor[i] : null);
                yield null;
            }
            case "clear" -> {
                for (int slot = 0; slot < 6; slot++) writeEquipment(id, slot, null);
                yield null;
            }
            default -> {
                int slot = switch (method.getName()) {
                    case "getItemInHand", "setItemInHand", "getItemInMainHand", "setItemInMainHand" -> 0;
                    case "getItemInOffHand", "setItemInOffHand" -> 1;
                    case "getBoots", "setBoots" -> 2;
                    case "getLeggings", "setLeggings" -> 3;
                    case "getChestplate", "setChestplate" -> 4;
                    case "getHelmet", "setHelmet" -> 5;
                    default -> throw new UnsupportedOperationException(method.toString());
                };
                if (args == null) yield readEquipment(id, slot);
                writeEquipment(id, slot, (ItemStack) args[0]);
                yield null;
            }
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

    private Chunk chunk(int x, int z) throws Throwable {
        if (!live) checked((int) chunkAt.invokeExact(x, z));
        return chunkView(x, z);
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
        return CraftHandles.CHUNK.apply((proxy, method, args) -> switch (method.getName()) {
            case "hashCode" -> (31 * world.hashCode() + x) * 31 + z;
            case "equals" -> proxy == args[0] || args[0] instanceof Chunk other
                && other.getWorld() == world && other.getX() == x && other.getZ() == z;
            case "toString" -> "CraftChunk{x=" + x + ", z=" + z + "}";
            case "getX" -> x;
            case "getZ" -> z;
            case "getWorld", "getCraftWorld" -> world;
            case "getPersistentDataContainer" -> {
                requireLive();
                yield new LivePersistentData(api, RustApiBridge.PersistentHolder.CHUNK, dimension, x, z);
            }
            case "getChunkSnapshot" -> chunkSnapshot(x, z, args == null || (boolean) args[0],
                args != null && ((boolean) args[1] || (boolean) args[2]), args == null || args.length < 4 || (boolean) args[3]);
            case "isLoaded" -> {
                if (!live) throw new UnsupportedOperationException(method.toString());
                yield api.worldChunkLoaded(dimension, x, z);
            }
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
        var entities = new ArrayList<Entity>();
        for (var player : world.getPlayers()) {
            Location at;
            try {
                at = player.getLocation();
            } catch (IllegalStateException disconnected) {
                continue;
            }
            if (at.getWorld() == world && (at.getBlockX() >> 4) == x && (at.getBlockZ() >> 4) == z) {
                entities.add(player);
            }
        }
        for (var view : api.entityViews(dimension, 0)) {
            if (((int) Math.floor(view.x()) >> 4) == x && ((int) Math.floor(view.z()) >> 4) == z) {
                entities.add(entityHandle(view));
            }
        }
        return entities.toArray(Entity[]::new);
    }

    private org.bukkit.Location location(int x, int y, int z, Object[] args) {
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
        return snapshot(target, initial, mutable, org.bukkit.block.BlockState.class, false, null);
    }

    private record Timers(int time, int fuel, int total, double speed) {}

    private Timers timers(Block target, BlockState initial) throws Throwable {
        try (var arena = Arena.ofConfined()) {
            var result = (MemorySegment) machine.invokeExact((SegmentAllocator) arena,
                target.getX(), target.getY(), target.getZ());
            int id = checked(result.get(JAVA_INT, 0));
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

    private org.bukkit.block.BlockState snapshot(Block target, BlockState initial, boolean mutable,
            Class<? extends org.bukkit.block.BlockState> view, boolean detached, Timers captured) {
        var pos = new BlockPos(target.getX(), target.getY(), target.getZ());
        var state = new CraftBlockState(null, pos, initial) {};
        var beacon = detached && view == org.bukkit.block.Beacon.class ? BeaconEvents.snapshot(target) : null;
        var container = BlockContainers.supports(initial.getBukkitMaterial())
            ? new BlockContainers(api, dimension, target, initial, detached) : null;
        var sign = org.bukkit.block.Sign.class.isAssignableFrom(view)
            ? new BlockSigns(api, dimension, target, initial, detached) : null;
        return adapter(view, (proxy, method, args) -> switch (method.getName()) {
            case "getX" -> target.getX();
            case "getY" -> target.getY();
            case "getZ" -> target.getZ();
            case "getWorld" -> world;
            case "getLocation" -> location(target.getX(), target.getY(), target.getZ(), args);
            case "getChunk" -> target.getChunk();
            case "getBlock" -> target;
            case "isPlaced" -> true;
            case "isSnapshot" -> detached;
            case "getInventory", "getBlockInventory", "getSnapshotInventory" -> {
                if (container == null) throw new UnsupportedOperationException(method.toString());
                yield container.inventory((org.bukkit.block.Container) proxy, method.getName().equals("getSnapshotInventory"));
            }
            case "getPersistentDataContainer" -> {
                if (sign != null) yield sign.persistentData();
                if (container == null) throw new UnsupportedOperationException(method.toString());
                yield container.persistentData();
            }
            case "getSide" -> sign.side((org.bukkit.block.sign.Side) args[0]);
            case "isWaxed" -> sign.isWaxed();
            case "setWaxed" -> {
                sign.setWaxed((boolean) args[0]);
                yield null;
            }
            case "update" -> {
                boolean force = args != null && (boolean) args[0];
                if (sign != null) yield sign.update(force, args == null || args.length < 2 || (boolean) args[1]);
                if (container == null) throw new UnsupportedOperationException(method.toString());
                yield container.update(force);
            }
            case "getTier", "getPrimaryEffect", "getSecondaryEffect", "getEffectRange" -> {
                var current = detached ? beacon : BeaconEvents.snapshot(target);
                if (current == null) throw new UnsupportedOperationException(method.toString());
                yield current.property(method.getName());
            }
            case "isOminous" -> ((org.bukkit.block.data.type.TrialSpawner)
                (detached ? state.getBlockData() : target.getBlockData())).isOminous();
            case "getBrewingTime" -> (captured != null ? captured : timers(target, initial)).time();
            case "getFuelLevel" -> (captured != null ? captured : timers(target, initial)).fuel();
            case "getRecipeBrewTime", "getCookTimeTotal" -> (captured != null ? captured : timers(target, initial)).total();
            case "getCookTime" -> (short) (captured != null ? captured : timers(target, initial)).time();
            case "getBurnTime" -> (short) (captured != null ? captured : timers(target, initial)).fuel();
            case "getCookSpeedMultiplier" -> (captured != null ? captured : timers(target, initial)).speed();
            case "getType" -> state.getType();
            case "getBlockData" -> state.getBlockData();
            case "setType", "setBlockData" -> {
                if (!mutable) throw new UnsupportedOperationException(method.toString());
                if (args[0] instanceof Material type) state.setType(type);
                else state.setBlockData((org.bukkit.block.data.BlockData) args[0]);
                yield null;
            }
            default -> {
                if (sign != null && method.isDefault()) yield InvocationHandler.invokeDefault(proxy, method, args);
                throw new UnsupportedOperationException(method.toString());
            }
        });
    }

    private static <T extends TileState> T eventTile(Block block, BlockState state, Class<T> type,
            Supplier<T> source, boolean detached) {
        T initial = source.get();
        if (initial == null) return null;
        T captured = detached && initial instanceof org.bukkit.block.Campfire fire
            ? type.cast(CampfireEvents.detached(block, fire)) : initial;
        return adapter(type, (proxy, method, args) -> {
            if (method.getName().equals("isSnapshot")) return detached;
            if (detached) {
                switch (method.getName()) {
                    case "getType": return state.getBukkitMaterial();
                    case "getBlockData": return state.asBlockData();
                    case "getSlot": return InteractEvents.slot((org.bukkit.block.data.Directional) state.asBlockData(),
                        (org.bukkit.util.Vector) args[0]);
                    case "setItem", "setCookTime", "setCookTimeTotal", "stopCooking", "startCooking":
                        throw new UnsupportedOperationException(method.toString());
                    default: break;
                }
            }
            T current = detached ? captured : source.get();
            if (current == null) throw new IllegalStateException("Block entity event view is unavailable");
            try {
                return method.invoke(current, args);
            } catch (InvocationTargetException error) {
                throw error.getCause();
            }
        });
    }

    private Block block(int x, int y, int z) {
        return CraftHandles.BLOCK.apply((proxy, method, args) -> switch (method.getName()) {
            case "toString" -> "CraftBlock{pos=" + new BlockPos(x, y, z) + "}";
            case "getPosition" -> new BlockPos(x, y, z);
            case "getBlockState", "getNMS" -> read(x, y, z);
            case "getCraftWorld" -> world;
            case "equals" -> proxy == args[0] || args[0] instanceof Block other && world.equals(other.getWorld())
                && x == other.getX() && y == other.getY() && z == other.getZ();
            case "hashCode" -> new BlockPos(x, y, z).hashCode() ^ world.hashCode();
            case "getX" -> x;
            case "getY" -> y;
            case "getZ" -> z;
            case "getWorld" -> world;
            case "getLocation" -> location(x, y, z, args);
            case "getChunk" -> chunk(x >> 4, z >> 4);
            case "getBiome" -> biome(x, y, z);
            case "setBiome" -> {
                api.biome(dimension, x, y, z, biomeId((Biome) args[0]));
                yield null;
            }
            case "getType" -> read(x, y, z).getBukkitMaterial();
            case "getBlockData" -> read(x, y, z).asBlockData();
            case "getState" -> {
                var state = read(x, y, z);
                if (live) {
                    var target = (Block) proxy;
                    boolean detach = state.hasBlockEntity() && useSnapshot(args);
                    if (state.is(Blocks.CAMPFIRE) || state.is(Blocks.SOUL_CAMPFIRE)) {
                        var fire = eventTile(target, state, org.bukkit.block.Campfire.class,
                            () -> CampfireEvents.snapshot(target), detach);
                        if (fire != null) yield fire;
                    }
                    if (state.is(Blocks.CRAFTER)) {
                        var crafter = eventTile(target, state, org.bukkit.block.Crafter.class,
                            () -> CrafterEvents.snapshot(target), detach);
                        if (crafter != null) yield crafter;
                    }
                    if (state.is(Blocks.BEACON)) {
                        yield snapshot(target, state, false, org.bukkit.block.Beacon.class, detach, null);
                    }
                    if (state.is(Blocks.TRIAL_SPAWNER) || state.is(Blocks.VAULT)) {
                        yield snapshot(target, state, false, state.is(Blocks.TRIAL_SPAWNER)
                            ? org.bukkit.block.TrialSpawner.class : org.bukkit.block.Vault.class, detach, null);
                    }
                    if (state.is(Blocks.DECORATED_POT)) {
                        var pot = eventTile(target, state, org.bukkit.block.DecoratedPot.class,
                            () -> InteractEvents.pot(target), detach);
                        if (pot != null) yield pot;
                    }
                    if (state.getBlock() instanceof net.minecraft.world.level.block.ShelfBlock) {
                        var shelf = eventTile(target, state, org.bukkit.block.Shelf.class,
                            () -> InteractEvents.woodenShelf(target), detach);
                        if (shelf != null) yield shelf;
                    }
                    if (state.is(Blocks.CHISELED_BOOKSHELF)) {
                        var shelf = eventTile(target, state, org.bukkit.block.ChiseledBookshelf.class,
                            () -> InteractEvents.shelf(target), detach);
                        if (shelf != null) yield shelf;
                    }
                    if (state.is(Blocks.LECTERN)) {
                        var lectern = eventTile(target, state, org.bukkit.block.Lectern.class,
                            () -> LecternEvents.snapshot(target), detach);
                        if (lectern != null) yield lectern;
                    }
                    var sign = BlockSigns.stateType(state);
                    if (sign != null) {
                        yield snapshot(target, state, false, sign, detach, null);
                    }
                    var storage = BlockContainers.stateType(state.getBukkitMaterial());
                    if (storage != null) {
                        yield snapshot(target, state, false, storage, detach, null);
                    }
                    Class<? extends org.bukkit.block.BlockState> type = switch (state.getBukkitMaterial()) {
                        case BREWING_STAND -> org.bukkit.block.BrewingStand.class;
                        case FURNACE -> org.bukkit.block.Furnace.class;
                        case BLAST_FURNACE -> org.bukkit.block.BlastFurnace.class;
                        case SMOKER -> org.bukkit.block.Smoker.class;
                        default -> null;
                    };
                    if (type != null) {
                        var data = timers(target, state);
                        yield snapshot(target, state, false, type, detach, detach ? data : null);
                    }
                }
                if (!(state.getBlock() instanceof AbstractCauldronBlock)
                    && !(state.getBlock() instanceof LeavesBlock)
                    && !(state.getBlock() instanceof SpreadingSnowyBlock)
                    && !GrowthEvents.captures(x, y, z)
                    && !PortalCreation.captures(world, x, y, z)
                    && !FireEvents.captures(x, y, z)
                    && !InteractEvents.captures((Block) proxy)
                    && !state.isAir() && !state.is(Blocks.WATER)
                    && !state.is(Blocks.SNOW) && !state.is(Blocks.ICE)) {
                    throw new UnsupportedOperationException(method.toString());
                }
                yield snapshot((Block) proxy, state);
            }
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
                if ((args.length != 2 || (boolean) args[1])
                    && !(live && (BlockContainers.supports(state.getBukkitMaterial())
                        || BlockSigns.stateType(state) != null
                        || BlockContainers.supports(read(x, y, z).getBukkitMaterial())
                        || BlockSigns.stateType(read(x, y, z)) != null))) {
                    throw new UnsupportedOperationException(live ? "Physics outside live FFM block-write scope"
                        : "Physics outside fixture scope");
                }
                int id = net.minecraft.world.level.block.Block.getId(state);
                int status = (int) set.invokeExact(x, y, z, id);
                if (live && status == -1) throw new UnsupportedOperationException("Unavailable live block write");
                checked(status);
                yield null;
            }
            default -> throw new UnsupportedOperationException(method.toString());
        });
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
        if (levelHandle == null) levelHandle = CraftHandles.level(craft, this::loadedBlockState);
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
            || (set != null && (int) set.invokeExact(0, 64, 0, 0) != -1)) {
            throw new AssertionError("Retained retired block storage");
        }
    }
}
