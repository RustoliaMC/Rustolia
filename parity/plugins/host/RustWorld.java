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
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import java.util.function.Supplier;
import java.util.function.IntUnaryOperator;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.Registries;
import net.minecraft.world.clock.WorldClocks;
import net.minecraft.world.level.block.AbstractCauldronBlock;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LeavesBlock;
import net.minecraft.world.level.block.SpreadingSnowyBlock;
import net.minecraft.world.level.block.state.BlockState;
import org.bukkit.Chunk;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.TileState;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.CraftBlockState;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Item;
import org.bukkit.entity.LightningStrike;
import org.bukkit.entity.Player;
import org.bukkit.event.world.ClockTimeSkipEvent;
import org.bukkit.event.world.TimeSkipEvent;
import org.bukkit.event.weather.LightningStrikeEvent;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.inventory.ItemStack;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.craftbukkit.util.CraftMagicNumbers;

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
    private volatile int ticketCleanups;
    final World world;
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

    private record PluginLightning(Location at, boolean effect) {}

    // The native event callback runs synchronously inside the spawning call.
    static LightningStrikeEvent pluginLightningEvent(LightningStrikeEvent event) {
        var pending = pluginLightning.get();
        if (pending == null || event.getCause() != LightningStrikeEvent.Cause.COMMAND
            || !pending.at().equals(event.getLightning().getLocation())) {
            return event;
        }
        pluginLightning.remove();
        var bolt = event.getLightning();
        org.mockito.Mockito.doReturn(pending.effect()).when(bolt).isEffect();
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
        world = adapter(World.class, (proxy, method, args) -> switch (method.getName()) {
            case "getName" -> dimension == 0 ? "fixture" : dimension == 1 ? "fixture_nether" : "fixture_the_end";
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
                var entity = org.bukkit.Bukkit.getEntity((java.util.UUID) args[0]);
                if (entity instanceof org.bukkit.entity.Player player)
                    yield mounted != null && mounted.contains(dimension, player) ? player : null;
                yield entity != null && entity.getWorld() == proxy ? entity : null;
            }
            case "playSound" -> {
                var origin = method.getParameterTypes()[0];
                if (!live || (origin != Location.class && origin != Entity.class)) {
                    throw new UnsupportedOperationException(method.toString());
                }
                if (method.isDefault()) yield InvocationHandler.invokeDefault(proxy, method, args);
                PlayerSounds.playWorld((World) proxy, soundWriter, args);
                yield null;
            }
            case "spawnParticle" -> {
                if (!live) throw new UnsupportedOperationException(method.toString());
                if (method.isDefault()) {
                    if (method.getParameterTypes()[1] == Location.class) {
                        Objects.requireNonNull(args[1], "location cannot be null");
                    }
                    yield InvocationHandler.invokeDefault(proxy, method, args);
                }
                ViewerEffects.spawnWorldParticle((World) proxy, viewerChanges, args);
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
                yield spawnedEntity(api, dimension, id, type, at);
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
                pluginLightning.set(new PluginLightning(at, effect));
                try {
                    id = api.strikeLightning(dimension, at.getX(), at.getY(), at.getZ(), effect);
                } finally {
                    if (outer == null) pluginLightning.remove();
                    else pluginLightning.set(outer);
                }
                if (id == -2) throw new IllegalStateException("Lightning requires the destination region owner");
                if (id <= 0) throw new UnsupportedOperationException("Lightning strike is unavailable");
                yield lightningStrike(id, at, effect);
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
                if (natural) {
                    var position = api.itemPosition(dimension, id);
                    at.set(position[0], position[1], position[2]);
                }
                yield droppedItem(id, at, CraftItemStack.asBukkitCopy(nms));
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
            case "getNearbyEntities", "getNearbyPlayers" -> {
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
            case "removePluginChunkTickets" -> {
                // The fixture has no plugin tickets. Still verify that the
                // manager asks the world to release them on disable.
                ticketCleanups++;
                yield null;
            }
            case "getRegionizer" -> {
                if (regionizer == null) throw new UnsupportedOperationException(method.toString());
                yield regionizer;
            }
            case "getChunkAt" -> {
                if (args.length == 1 && args[0] instanceof org.bukkit.Location at) {
                    yield chunk(at.getBlockX() >> 4, at.getBlockZ() >> 4);
                }
                if (args.length != 2) throw new UnsupportedOperationException(method.toString());
                yield chunk((int) args[0], (int) args[1]);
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
                    yield InvocationHandler.invokeDefault(proxy, method, args == null ? new Object[0] : args);
                throw new UnsupportedOperationException(method.toString());
            }
        });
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

    private Entity spawnedEntity(RustApiBridge api, int dimension, int id, EntityType type, Location at) {
        var removed = new java.util.concurrent.atomic.AtomicBoolean();
        return adapter(Entity.class, (proxy, method, args) -> switch (method.getName()) {
            case "remove" -> {
                if (!removed.get()) {
                    int result = api.removeEntity(dimension, id);
                    if (result == -2) throw new IllegalStateException("Entity removal requires the region owner");
                    if (result < 0) throw new UnsupportedOperationException("Entity removal is unavailable");
                    removed.set(true);
                }
                yield null;
            }
            case "isDead" -> removed.get();
            case "isValid" -> !removed.get();
            case "getEntityId" -> id;
            case "getType" -> type;
            case "getWorld" -> world;
            case "getLocation" -> entityLocation(at, args);
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }

    private LightningStrike lightningStrike(int id, Location at, boolean effect) {
        return adapter(LightningStrike.class, (proxy, method, args) -> switch (method.getName()) {
            case "getEntityId" -> id;
            case "getType" -> EntityType.LIGHTNING_BOLT;
            case "getWorld" -> world;
            case "getLocation" -> entityLocation(at, args);
            case "isEffect" -> effect;
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }

    private Item droppedItem(int id, Location at, ItemStack stack) {
        return adapter(Item.class, (proxy, method, args) -> switch (method.getName()) {
            case "getEntityId" -> id;
            case "getType" -> EntityType.ITEM;
            case "getWorld" -> world;
            case "getLocation" -> entityLocation(at, args);
            case "getItemStack" -> stack.clone();
            default -> throw new UnsupportedOperationException(method.toString());
        });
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

    private Chunk chunk(int x, int z) throws Throwable {
        checked((int) chunkAt.invokeExact(x, z));
        return adapter(Chunk.class, (proxy, method, args) -> switch (method.getName()) {
            case "getX" -> x;
            case "getZ" -> z;
            case "getWorld" -> world;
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
        var container = view == org.bukkit.block.Chest.class || view == org.bukkit.block.Barrel.class
            ? new BlockContainers(api, dimension, target, initial, detached) : null;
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
            case "update" -> {
                if (container == null) throw new UnsupportedOperationException(method.toString());
                yield container.update(args != null && (boolean) args[0]);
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
            default -> throw new UnsupportedOperationException(method.toString());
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
        return adapter(Block.class, (proxy, method, args) -> switch (method.getName()) {
            case "getX" -> x;
            case "getY" -> y;
            case "getZ" -> z;
            case "getWorld" -> world;
            case "getLocation" -> location(x, y, z, args);
            case "getChunk" -> chunk(x >> 4, z >> 4);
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
                    if (BlockContainers.supports(state.getBukkitMaterial())) {
                        yield snapshot(target, state, false, state.is(Blocks.BARREL)
                            ? org.bukkit.block.Barrel.class : org.bukkit.block.Chest.class, detach, null);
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
                        || BlockContainers.supports(read(x, y, z).getBukkitMaterial())))) {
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
        try {
            return checked((int) get.invokeExact(x, y, z));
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
        if (ticketCleanups != plugins) throw new AssertionError("Missing world cleanup on disable");
        if ((int) chunkAt.invokeExact(0, 0) != -1 || (int) get.invokeExact(0, 64, 0) != -1
            || (set != null && (int) set.invokeExact(0, 64, 0, 0) != -1)) {
            throw new AssertionError("Retained retired block storage");
        }
    }
}
