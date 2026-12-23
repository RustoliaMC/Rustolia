import com.destroystokyo.paper.event.entity.EntityAddToWorldEvent;
import com.destroystokyo.paper.event.entity.EntityRemoveFromWorldEvent;
import com.destroystokyo.paper.event.entity.EntityJumpEvent;
import com.destroystokyo.paper.event.entity.PreSpawnerSpawnEvent;
import io.netty.buffer.Unpooled;
import io.papermc.paper.event.entity.EntityDamageItemEvent;
import com.destroystokyo.paper.event.player.PlayerJumpEvent;
import io.papermc.paper.event.entity.EntityMoveEvent;
import io.papermc.paper.event.packet.ClientTickEndEvent;
import io.papermc.paper.event.player.AsyncChatDecorateEvent;
import io.papermc.paper.event.player.PlayerArmSwingEvent;
import io.papermc.paper.event.player.PlayerDeepSleepEvent;
import io.papermc.paper.event.player.PlayerOpenSignEvent;
import io.papermc.paper.event.player.PlayerTrackEntityEvent;
import io.papermc.paper.event.player.PlayerUntrackEntityEvent;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.function.IntFunction;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import net.minecraft.network.FriendlyByteBuf;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.entity.*;
import org.bukkit.event.Cancellable;
import org.bukkit.event.Event;
import org.bukkit.event.HandlerList;
import org.bukkit.event.block.*;
import org.bukkit.event.entity.*;
import org.bukkit.event.player.*;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.plugin.PluginManager;
import org.bukkit.util.Vector;

/** Dispatches player, entity and block notifications from action 257. */
@SuppressWarnings({"deprecation", "removal"})
final class PlayerEntityExtraEvents {
    static final int ACTION = 257;
    static final int HEADER = 18;
    private static final int WIDE_HEADER = 22;
    private static final BlockFace[] DIRECTIONS = {
        BlockFace.DOWN, BlockFace.UP, BlockFace.NORTH, BlockFace.SOUTH, BlockFace.WEST, BlockFace.EAST
    };

    private PlayerEntityExtraEvents() {}

    static boolean listening(int sub) {
        HandlerList handlers = switch (sub) {
            case 0 -> PlayerExpChangeEvent.getHandlerList();
            case 1 -> PlayerLevelChangeEvent.getHandlerList();
            case 2 -> PlayerItemDamageEvent.getHandlerList();
            case 3 -> PlayerItemMendEvent.getHandlerList();
            case 4 -> PlayerSwapHandItemsEvent.getHandlerList();
            case 5 -> PlayerToggleSneakEvent.getHandlerList();
            case 6 -> PlayerToggleSprintEvent.getHandlerList();
            case 7 -> PlayerToggleFlightEvent.getHandlerList();
            case 8 -> PlayerPickupArrowEvent.getHandlerList();
            case 9 -> PlayerArmorStandManipulateEvent.getHandlerList();
            case 10 -> PlayerInteractAtEntityEvent.getHandlerList();
            case 11 -> PlayerShearEntityEvent.getHandlerList();
            case 12 -> PlayerDeepSleepEvent.getHandlerList();
            case 13 -> AsyncChatDecorateEvent.getHandlerList();
            case 14 -> EntityDamageByBlockEvent.getHandlerList();
            case 15 -> EntityRegainHealthEvent.getHandlerList();
            case 16 -> EntityResurrectEvent.getHandlerList();
            case 17 -> EntityTargetLivingEntityEvent.getHandlerList();
            case 18 -> EntityChangeBlockEvent.getHandlerList();
            case 19 -> EntityTransformEvent.getHandlerList();
            case 20 -> EntityMountEvent.getHandlerList();
            case 21 -> EntityDismountEvent.getHandlerList();
            case 22 -> EntityAddToWorldEvent.getHandlerList();
            case 23 -> EntityRemoveFromWorldEvent.getHandlerList();
            case 24 -> CreatureSpawnEvent.getHandlerList();
            case 25 -> BlockPhysicsEvent.getHandlerList();
            case 26 -> BlockRedstoneEvent.getHandlerList();
            case 27 -> BlockPistonExtendEvent.getHandlerList();
            case 28 -> BlockPistonRetractEvent.getHandlerList();
            case 29 -> com.destroystokyo.paper.event.entity.EnderDragonShootFireballEvent.getHandlerList();
            default -> null;
        };
        return handlers != null && handlers.getRegisteredListeners().length != 0;
    }

    static boolean listening(int action, int sub) {
        HandlerList handlers = switch (action) {
            case 258 -> sub == 0 ? FoodLevelChangeEvent.getHandlerList() : null;
            case 259 -> switch (sub) {
                case 0 -> BlockFromToEvent.getHandlerList();
                case 1 -> FluidLevelChangeEvent.getHandlerList();
                case 2 -> MoistureChangeEvent.getHandlerList();
                case 3 -> SpongeAbsorbEvent.getHandlerList();
                default -> null;
            };
            case 260 -> switch (sub) {
                case 0 -> BlockDamageEvent.getHandlerList();
                case 1 -> BlockDamageAbortEvent.getHandlerList();
                default -> null;
            };
            case 261 -> switch (sub) {
                case 0 -> ItemSpawnEvent.getHandlerList();
                case 1 -> ItemDespawnEvent.getHandlerList();
                case 2 -> ItemMergeEvent.getHandlerList();
                default -> null;
            };
            case 262 -> switch (sub) {
                case 0 -> PlayerInteractEntityEvent.getHandlerList();
                case 1 -> PlayerAnimationEvent.getHandlerList();
                case 2 -> PlayerJumpEvent.getHandlerList();
                case 3 -> PlayerLocaleChangeEvent.getHandlerList();
                case 4 -> PlayerChangedMainHandEvent.getHandlerList();
                case 5 -> PlayerTrackEntityEvent.getHandlerList();
                case 6 -> PlayerUntrackEntityEvent.getHandlerList();
                case 7 -> ClientTickEndEvent.getHandlerList();
                case 8 -> PlayerStatisticIncrementEvent.getHandlerList();
                case 9 -> PlayerPortalEvent.getHandlerList();
                default -> null;
            };
            case 263 -> switch (sub) {
                case 0 -> EntityPoseChangeEvent.getHandlerList();
                case 1 -> EntityAirChangeEvent.getHandlerList();
                case 2 -> {
                    if (PaperExtraEvents.listening(EntityRemoveEvent.getHandlerList())) yield EntityRemoveEvent.getHandlerList();
                    yield EntityRemoveFromWorldEvent.getHandlerList();
                }
                case 3 -> EntityToggleSwimEvent.getHandlerList();
                case 4 -> EntityJumpEvent.getHandlerList();
                case 5 -> EntityMoveEvent.getHandlerList();
                case 6 -> SpawnerSpawnEvent.getHandlerList();
                case 7 -> org.bukkit.event.vehicle.VehicleBlockCollisionEvent.getHandlerList();
                case 8 -> PreSpawnerSpawnEvent.getHandlerList();
                case 9 -> EntityPortalEvent.getHandlerList();
                case 10 -> EntityPortalExitEvent.getHandlerList();
                case 11 -> EntityDamageItemEvent.getHandlerList();
                case 12, 13 -> EntityKnockbackEvent.getHandlerList();
                case 14, 15 -> io.papermc.paper.event.entity.EntityKnockbackEvent.getHandlerList();
                default -> null;
            };
            default -> null;
        };
        return handlers != null && PaperExtraEvents.listening(handlers);
    }

    static String dispatchSupplemental(LiveHost host, RustWorld level, int id, int action, int sub, ByteBuffer data) {
        if (action == 259) return blockChange(host, level, sub, data);
        if (action == 263) {
            if (sub == 8) return preSpawner(host, level, data);
            if (sub == 6) return spawnerSpawn(host, level, data);
        }
        var actor = level.liveEntity(id);
        if (actor == null) return null;
        if (!host.ownsEntity(actor)) {
            // RustWorld.liveEntity resolves a world-backed handle, distinct from
            // the legacy thread-local drop, vehicle and mob event adapters.
            if (actor instanceof Player
                    || !(action == 261 || action == 263 && (sub == 2 || sub == 4 || sub == 5 || sub == 7 || sub == 11))) return null;
            var at = actor.getLocation();
            if (!host.owns(level.world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) return null;
        }
        if (action == 261) {
            return actor instanceof Item item ? itemLifecycle(host.manager, level, item, sub, data) : null;
        }
        if (action == 263) return entityChange(host, level, actor, sub, data);
        if (!(actor instanceof Player player)) return null;
        return switch (action) {
            case 258 -> {
                var event = fire(host.manager, new FoodLevelChangeEvent(player, data.getInt()));
                yield event.isCancelled() ? "cancel" : "food " + event.getFoodLevel();
            }
            case 260 -> blockDamage(host, level, player, sub, data);
            case 262 -> playerChange(host, level, player, sub, data);
            default -> null;
        };
    }

    static void addedToWorld(PluginManager manager, Entity entity, World world) {
        if (PaperExtraEvents.listening(EntityAddToWorldEvent.getHandlerList())) {
            manager.callEvent(new EntityAddToWorldEvent(entity, world));
        }
    }

    static void removedFromWorld(PluginManager manager, Entity entity, World world) {
        if (PaperExtraEvents.listening(EntityRemoveFromWorldEvent.getHandlerList())) {
            manager.callEvent(new EntityRemoveFromWorldEvent(entity, world));
        }
    }

    static void bindSignOpen(PluginManager manager, Player player) {
        org.mockito.Mockito.doAnswer(call -> {
            org.bukkit.block.Sign sign = java.util.Objects.requireNonNull(call.getArgument(0), "sign");
            if (sign.getWorld() != player.getWorld()) throw new IllegalArgumentException("Sign must be in the player's world");
            org.bukkit.block.sign.Side side = java.util.Objects.requireNonNull(call.getArgument(1), "side");
            if (!player.isOnline()) return null;
            if (PaperExtraEvents.listening(PlayerSignOpenEvent.getHandlerList())
                    && fire(manager, new PlayerSignOpenEvent(player, sign, side, PlayerSignOpenEvent.Cause.PLUGIN)).isCancelled()) {
                return null;
            }
            if (PaperExtraEvents.listening(PlayerOpenSignEvent.getHandlerList())
                    && fire(manager, new PlayerOpenSignEvent(player, sign, side, PlayerOpenSignEvent.Cause.PLUGIN)).isCancelled()) {
                return null;
            }
            player.openVirtualSign(io.papermc.paper.math.Position.block(sign.getX(), sign.getY(), sign.getZ()), side);
            return null;
        }).when(player).openSign(org.mockito.ArgumentMatchers.nullable(org.bukkit.block.Sign.class),
            org.mockito.ArgumentMatchers.nullable(org.bukkit.block.sign.Side.class));
    }

    private static String blockChange(LiveHost host, RustWorld level, int sub, ByteBuffer data) {
        var origin = readBlock(host, level, data);
        if (origin == null) return null;
        switch (sub) {
            case 0:
                var destination = readBlock(host, level, data);
                return destination == null ? null : PaperExtraEvents.decision(
                    fire(host.manager, new BlockFromToEvent(origin, destination)));
            case 1:
                var fluid = fire(host.manager, new FluidLevelChangeEvent(origin, blockData(data.getInt())));
                return fluid.isCancelled() ? "cancel" : "state " + stateId(fluid.getNewData());
            case 2:
                var snapshot = origin.getState();
                snapshot.setBlockData(blockData(data.getInt()));
                var moisture = fire(host.manager, new MoistureChangeEvent(origin, snapshot));
                return moisture.isCancelled() ? "cancel" : "state " + stateId(moisture.getNewState().getBlockData());
            case 3:
                if (data.remaining() % (4 * Integer.BYTES) != 0) return null;
                var absorbed = new ArrayList<org.bukkit.block.BlockState>();
                while (data.hasRemaining()) {
                    var block = readBlock(host, level, data);
                    if (block == null) return null;
                    var next = block.getState();
                    next.setBlockData(blockData(data.getInt()));
                    absorbed.add(next);
                }
                var sponge = fire(host.manager, new SpongeAbsorbEvent(origin, absorbed));
                if (sponge.isCancelled()) return "cancel";
                var reply = new StringBuilder("blocks");
                for (var block : sponge.getBlocks()) {
                    if (block.getWorld() != level.world
                            || !host.owns(level.world, block.getX() >> 4, block.getZ() >> 4)) return "cancel";
                    reply.append(' ').append(block.getX()).append(' ').append(block.getY()).append(' ')
                        .append(block.getZ()).append(' ').append(stateId(block.getBlockData()));
                }
                return reply.toString();
            default:
                return null;
        }
    }

    private static int stateId(org.bukkit.block.data.BlockData data) {
        return net.minecraft.world.level.block.Block.getId(((CraftBlockData) data).getState());
    }

    private static Block readBlock(LiveHost host, RustWorld level, ByteBuffer data) {
        int x = data.getInt(), y = data.getInt(), z = data.getInt();
        return host.owns(level.world, x >> 4, z >> 4) ? level.world.getBlockAt(x, y, z) : null;
    }

    private static String blockDamage(LiveHost host, RustWorld level, Player player, int sub, ByteBuffer data) {
        var block = readBlock(host, level, data);
        if (block == null) return null;
        var held = item(player, EquipmentSlot.HAND);
        if (sub == 1) return PaperExtraEvents.decision(fire(host.manager, new BlockDamageAbortEvent(player, block, held)));
        int direction = Byte.toUnsignedInt(data.get());
        if (direction >= DIRECTIONS.length) return null;
        var damage = fire(host.manager, new BlockDamageEvent(player, block, DIRECTIONS[direction], held, data.get() != 0));
        return damage.isCancelled() ? "cancel" : "instant " + damage.getInstaBreak();
    }

    private static String itemLifecycle(PluginManager manager, RustWorld level, Item item, int sub, ByteBuffer data) {
        Event event = switch (sub) {
            case 0 -> new ItemSpawnEvent(item);
            case 1 -> new ItemDespawnEvent(item, item.getLocation());
            case 2 -> level.liveEntity(data.getInt()) instanceof Item target ? new ItemMergeEvent(item, target) : null;
            default -> null;
        };
        return event == null ? null : PaperExtraEvents.decision(fire(manager, event));
    }

    private static String playerChange(LiveHost host, RustWorld level, Player player, int sub, ByteBuffer data) {
        Event event = switch (sub) {
            case 0 -> {
                var target = level.liveEntity(data.getInt());
                yield target == null ? null : new PlayerInteractEntityEvent(player, target, hand(data.get()));
            }
            // Paper fires the subtype on the shared PlayerAnimationEvent HandlerList.
            case 1 -> new PlayerArmSwingEvent(player, hand(data.get()));
            case 2 -> new PlayerJumpEvent(player, PlayerLocations.location(data, level.world),
                PlayerLocations.location(data, level.world));
            case 3 -> new PlayerLocaleChangeEvent(player, StandardCharsets.UTF_8.decode(data).toString());
            case 4 -> new PlayerChangedMainHandEvent(player,
                value(org.bukkit.inventory.MainHand.values(), data.get(), player.getMainHand()));
            case 5, 6 -> {
                var target = level.liveEntity(data.getInt());
                yield target == null ? null : sub == 5
                    ? new PlayerTrackEntityEvent(player, target) : new PlayerUntrackEntityEvent(player, target);
            }
            case 7 -> new ClientTickEndEvent(player);
            case 8 -> statistic(player, data);
            case 9 -> playerPortal(host, level, player, data);
            default -> null;
        };
        if (event == null) return null;
        fire(host.manager, event);
        if (event instanceof PlayerPortalEvent portal) {
            return portal.isCancelled() ? "cancel" : portalReply(host, portal.getTo(), portal.getSearchRadius(),
                portal.getCanCreatePortal(), portal.getCreationRadius());
        }
        return PaperExtraEvents.decision(event);
    }

    private static Event statistic(Player player, ByteBuffer data) {
        var statistic = value(org.bukkit.Statistic.values(), data.getInt(), null);
        if (statistic == null) return null;
        int old = data.getInt(), updated = data.getInt();
        if (statistic.getType() == org.bukkit.Statistic.Type.UNTYPED) {
            return new PlayerStatisticIncrementEvent(player, statistic, old, updated);
        }
        var key = org.bukkit.NamespacedKey.fromString(StandardCharsets.UTF_8.decode(data).toString());
        if (key == null) return null;
        if (statistic.getType() == org.bukkit.Statistic.Type.ENTITY) {
            var entity = org.bukkit.Registry.ENTITY_TYPE.get(key);
            return entity == null ? null : new PlayerStatisticIncrementEvent(player, statistic, old, updated, entity);
        }
        var material = org.bukkit.Material.matchMaterial(key.toString());
        return material == null ? null : new PlayerStatisticIncrementEvent(player, statistic, old, updated, material);
    }

    private static Event playerPortal(LiveHost host, RustWorld level, Player player, ByteBuffer data) {
        var destination = host.worlds.level(Byte.toUnsignedInt(data.get()));
        if (destination == null) return null;
        var cause = value(PlayerTeleportEvent.TeleportCause.values(), Byte.toUnsignedInt(data.get()), null);
        if (cause == null) return null;
        return new PlayerPortalEvent(player, PlayerLocations.location(data, level.world),
            PlayerLocations.location(data, destination.world), cause, data.getInt(), data.get() != 0, data.getInt());
    }

    private static String preSpawner(LiveHost host, RustWorld level, ByteBuffer data) {
        var spawner = readBlock(host, level, data);
        if (spawner == null) return null;
        var spawn = PlayerLocations.location(data, level.world);
        var key = org.bukkit.NamespacedKey.fromString(StandardCharsets.UTF_8.decode(data).toString());
        var type = key == null ? null : org.bukkit.Registry.ENTITY_TYPE.get(key);
        if (type == null) return null;
        var event = fire(host.manager, new PreSpawnerSpawnEvent(spawn, type, spawner.getLocation()));
        if (!event.isCancelled()) return "allow";
        return event.shouldAbortSpawn() ? "abort" : "cancel";
    }

    private static String spawnerSpawn(LiveHost host, RustWorld level, ByteBuffer data) {
        if (data.remaining() != 4 * Integer.BYTES + 1 + MobSnapshot.LENGTH
                || MobSnapshot.current.get() != null) return null;
        var block = readBlock(host, level, data);
        if (block == null || !(block.getState() instanceof org.bukkit.block.CreatureSpawner spawner)) return null;
        int id = data.getInt();
        int slimeSize = Byte.toUnsignedInt(data.get());
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data.slice()));
        try {
            var entity = MobSnapshot.readSpawner(host, id, input, slimeSize, level.world);
            if (entity instanceof Mob mob) MobSnapshot.current.set(mob);
            return PaperExtraEvents.decision(fire(host.manager, new SpawnerSpawnEvent(entity, spawner)));
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    private static String entityChange(LiveHost host, RustWorld level, Entity actor, int sub, ByteBuffer data) {
        Event event = switch (sub) {
            case 0 -> new EntityPoseChangeEvent(actor, value(Pose.values(), data.get(), actor.getPose()));
            case 1 -> new EntityAirChangeEvent(actor, data.getInt());
            case 2 -> new EntityRemoveEvent(actor, value(EntityRemoveEvent.Cause.values(), data.get(), EntityRemoveEvent.Cause.DISCARD));
            case 3 -> actor instanceof LivingEntity living ? new EntityToggleSwimEvent(living, data.get() != 0) : null;
            case 4 -> actor instanceof LivingEntity living ? new EntityJumpEvent(living) : null;
            case 5 -> actor instanceof LivingEntity living && !(living instanceof Player) ? new EntityMoveEvent(living,
                PlayerLocations.location(data, level.world), PlayerLocations.location(data, level.world)) : null;
            case 7 -> {
                var block = readBlock(host, level, data);
                yield block != null && actor instanceof Vehicle vehicle
                    ? new org.bukkit.event.vehicle.VehicleBlockCollisionEvent(vehicle, block, hitPosition(data)) : null;
            }
            case 9, 10 -> entityPortal(host, level, actor, sub, data);
            case 11 -> {
                if (!(actor instanceof LivingEntity) || actor instanceof Player) yield null;
                int damage = data.getInt();
                yield new EntityDamageItemEvent(actor, InventoryExtraEvents.suppliedStack(data), damage);
            }
            case 12, 13, 14, 15 -> knockback(level, actor, sub, data);
            default -> null;
        };
        if (event == null) return null;
        fire(host.manager, event);
        if (sub == 2) removedFromWorld(host.manager, actor, level.world);
        if (event instanceof EntityKnockbackEvent knockback) {
            var reply = vectorReply(knockback.getFinalKnockback());
            return knockback.isCancelled() && !reply.equals("cancel") ? "cancelled-" + reply : reply;
        }
        if ("cancel".equals(PaperExtraEvents.decision(event))) return "cancel";
        return switch (event) {
            case EntityAirChangeEvent air -> "amount " + air.getAmount();
            case EntityMoveEvent move -> moveDestination(level, move.getTo());
            case EntityPortalEvent portal -> portalReply(host, portal.getTo(), portal.getSearchRadius(),
                portal.getCanCreatePortal(), portal.getCreationRadius());
            case EntityPortalExitEvent exit -> vectorReply(exit.getAfter());
            case EntityDamageItemEvent damage -> "damage " + damage.getDamage();
            case io.papermc.paper.event.entity.EntityKnockbackEvent knockback -> vectorReply(knockback.getKnockback());
            default -> "allow";
        };
    }

    private static String moveDestination(RustWorld level, Location destination) {
        try {
            if (destination.getWorld() != level.world) return "cancel";
            destination.checkFinite();
            return PlayerLocations.destination(destination);
        } catch (IllegalArgumentException invalid) {
            return "cancel";
        }
    }

    private static Event entityPortal(LiveHost host, RustWorld level, Entity actor, int sub, ByteBuffer data) {
        var destination = host.worlds.level(Byte.toUnsignedInt(data.get()));
        if (destination == null) return null;
        var from = PlayerLocations.location(data, level.world);
        var to = PlayerLocations.location(data, destination.world);
        if (sub == 10) return new EntityPortalExitEvent(actor, from, to, vector(data), vector(data));
        var type = value(org.bukkit.PortalType.values(), Byte.toUnsignedInt(data.get()), null);
        return type == null ? null : new EntityPortalEvent(actor, from, to, data.getInt(), data.get() != 0, data.getInt(), type);
    }

    private static String portalReply(LiveHost host, org.bukkit.Location to, int search, boolean create, int radius) {
        if (to == null || to.getWorld() == null) return "cancel";
        try {
            to.checkFinite();
            return "world " + host.worlds.index(to.getWorld()) + " " + PlayerLocations.destination(to)
                + " " + search + " " + create + " " + radius;
        } catch (IllegalArgumentException invalid) {
            return "cancel";
        }
    }

    private static Event knockback(RustWorld level, Entity actor, int sub, ByteBuffer data) {
        if (!(actor instanceof LivingEntity living)) return null;
        int cause = Byte.toUnsignedInt(data.get());
        if (sub == 12 || sub == 13) {
            var kind = value(EntityKnockbackEvent.KnockbackCause.values(), cause, null);
            if (kind == null) return null;
            double force = data.getDouble();
            var raw = vector(data);
            var result = vector(data);
            var attacker = sub == 13 ? level.liveEntity(data.getInt()) : null;
            return attacker == null ? new EntityKnockbackEvent(living, kind, force, raw, result)
                : new EntityKnockbackByEntityEvent(living, attacker, kind, force, raw, result);
        }
        var kind = value(io.papermc.paper.event.entity.EntityKnockbackEvent.Cause.values(), cause, null);
        if (kind == null) return null;
        boolean cancelled = data.get() != 0;
        var result = vector(data);
        var attacker = sub == 15 ? level.liveEntity(data.getInt()) : null;
        var event = attacker == null
            ? new io.papermc.paper.event.entity.EntityKnockbackEvent(living, kind, result)
            : new com.destroystokyo.paper.event.entity.EntityKnockbackByEntityEvent(
                living, attacker, kind, data.getFloat(), result);
        event.setCancelled(cancelled);
        return event;
    }

    private static Vector vector(ByteBuffer data) {
        return new Vector(data.getDouble(), data.getDouble(), data.getDouble());
    }

    private static String vectorReply(Vector vector) {
        if (!Double.isFinite(vector.getX()) || !Double.isFinite(vector.getY()) || !Double.isFinite(vector.getZ())) {
            return "cancel";
        }
        return "vector " + vector.getX() + " " + vector.getY() + " " + vector.getZ();
    }

    static <T extends Event> T fire(PluginManager manager, T event) {
        manager.callEvent(event);
        return event;
    }

    static Component decorate(PluginManager manager, Player player, Component text) {
        if (!listening(13)) return text;
        var event = fire(manager, new AsyncChatDecorateEvent(player, text));
        return event.isCancelled() ? text : event.result();
    }

    static boolean deepSleep(PluginManager manager, Player player) {
        return !listening(12) || !fire(manager, new PlayerDeepSleepEvent(player)).isCancelled();
    }

    /**
     * Big-endian subtype and dimension bytes, then three coordinate ints and
     * two signed shorts (18 bytes) or two ints (22 bytes). The callback ID is
     * the player or subject entity. Aux fields supply numbers, state IDs,
     * related entity IDs or enum ordinals. Damage and healing use float bits
     * in the wide form. Only the wide form can carry trailing event data.
     */
    static String dispatch(PluginManager manager, World world, IntFunction<Entity> entities,
            int id, byte[] data, int length) {
        if (length > data.length || length != HEADER && length < WIDE_HEADER) return "allow";
        var input = ByteBuffer.wrap(data, 0, length);
        int sub = Byte.toUnsignedInt(input.get());
        if (!listening(sub)) return "allow";
        input.get();
        int x = input.getInt(), y = input.getInt(), z = input.getInt();
        boolean wide = length >= WIDE_HEADER;
        int a = wide ? input.getInt() : input.getShort();
        int b = wide ? input.getInt() : input.getShort();
        if (sub == 29) {
            return wide ? PaperExtraEvents.dragonFireballLaunch(manager, world, a, b, input) : "allow";
        }
        var actor = sub < 25 && id >= 0 ? entities.apply(id) : null;
        var player = actor instanceof Player peer ? peer : null;
        var living = actor instanceof LivingEntity entity ? entity : null;
        if (sub < 13 && player == null || sub >= 14 && sub < 25 && actor == null) return "allow";
        Block block = switch (sub) {
            case 14, 18, 25, 26, 27, 28 -> world.getBlockAt(x, y, z);
            default -> null;
        };
        var event = switch (sub) {
            case 0 -> new PlayerExpChangeEvent(player, b > 0 ? entities.apply(b) : null, a);
            case 1 -> new PlayerLevelChangeEvent(player, a, b);
            case 2 -> new PlayerItemDamageEvent(player, item(player, hand(b)), a);
            case 3 -> entities.apply(b) instanceof ExperienceOrb orb
                ? new PlayerItemMendEvent(player, item(player, EquipmentSlot.HAND), EquipmentSlot.HAND, orb, a) : null;
            case 4 -> new PlayerSwapHandItemsEvent(player, item(player, EquipmentSlot.OFF_HAND), item(player, EquipmentSlot.HAND));
            case 5 -> new PlayerToggleSneakEvent(player, a != 0);
            case 6 -> new PlayerToggleSprintEvent(player, a != 0);
            case 7 -> new PlayerToggleFlightEvent(player, a != 0);
            case 8 -> entities.apply(a) instanceof Item pickup && entities.apply(b) instanceof AbstractArrow arrow
                ? new PlayerPickupArrowEvent(player, pickup, arrow) : null;
            case 9 -> entities.apply(a) instanceof ArmorStand stand ? manipulate(player, stand, b) : null;
            case 10 -> wide && input.remaining() == 3 * Double.BYTES && (b == 0 || b == 1)
                && entities.apply(a) instanceof Entity target
                ? new PlayerInteractAtEntityEvent(player, target, vector(input), hand(b)) : null;
            case 11 -> entities.apply(a) instanceof Entity target
                ? new PlayerShearEntityEvent(player, target, item(player, hand(b)), hand(b), new ArrayList<>()) : null;
            case 12 -> new PlayerDeepSleepEvent(player);
            case 13 -> new AsyncChatDecorateEvent(player, Component.text(StandardCharsets.UTF_8.decode(input).toString()));
            case 14 -> new EntityDamageByBlockEvent(block, actor, value(EntityDamageEvent.DamageCause.values(),
                b, EntityDamageEvent.DamageCause.CONTACT), wide ? Float.intBitsToFloat(a) : a);
            case 15 -> new EntityRegainHealthEvent(actor, wide ? Float.intBitsToFloat(a) : a,
                value(EntityRegainHealthEvent.RegainReason.values(), b, EntityRegainHealthEvent.RegainReason.CUSTOM));
            case 16 -> living == null ? null : resurrect(living, a);
            case 17 -> targetEvent(actor, a > 0 ? entities.apply(a) : null, b);
            case 18 -> new EntityChangeBlockEvent(actor, block, blockData(a));
            case 19 -> entities.apply(a) instanceof Entity transformed ? new EntityTransformEvent(actor,
                List.of(transformed), value(EntityTransformEvent.TransformReason.values(), b,
                    EntityTransformEvent.TransformReason.UNKNOWN)) : null;
            case 20 -> entities.apply(a) instanceof Entity mount ? new EntityMountEvent(actor, mount) : null;
            case 21 -> entities.apply(a) instanceof Entity mount ? new EntityDismountEvent(actor, mount, b == 0) : null;
            case 22 -> new EntityAddToWorldEvent(actor, world);
            case 23 -> new EntityRemoveFromWorldEvent(actor, world);
            case 24 -> living == null ? null : new CreatureSpawnEvent(living,
                value(CreatureSpawnEvent.SpawnReason.values(), a, CreatureSpawnEvent.SpawnReason.DEFAULT));
            case 25 -> new BlockPhysicsEvent(block, blockData(a),
                input.remaining() == 3 * Integer.BYTES
                    ? world.getBlockAt(input.getInt(), input.getInt(), input.getInt())
                    : b >= 0 && b < DIRECTIONS.length ? block.getRelative(DIRECTIONS[b]) : block);
            case 26 -> new BlockRedstoneEvent(block, a, b);
            case 27, 28 -> piston(sub, world, block, a, b, input);
            default -> null;
        };
        if (event == null) return "allow";
        fire(manager, event);
        return response(event);
    }

    private static String response(Event event) {
        if (event instanceof Cancellable cancellable && cancellable.isCancelled()) return "cancel";
        return switch (event) {
            case PlayerExpChangeEvent exp -> "amount " + exp.getAmount();
            case PlayerItemDamageEvent damage -> "damage " + damage.getDamage();
            case PlayerItemMendEvent mend -> "repair " + mend.getRepairAmount();
            case EntityDamageByBlockEvent damage -> "damage " + damage.getDamage();
            case EntityRegainHealthEvent health -> "amount " + health.getAmount();
            case BlockRedstoneEvent redstone -> "current " + redstone.getNewCurrent();
            case AsyncChatDecorateEvent chat -> "message " + PlainTextComponentSerializer.plainText().serialize(chat.result());
            default -> "allow";
        };
    }

    private static EntityResurrectEvent resurrect(LivingEntity entity, int slot) {
        var hand = slot < 0 ? null : hand(slot);
        var event = new EntityResurrectEvent(entity, hand);
        event.setCancelled(hand == null);
        return event;
    }

    private static EntityTargetLivingEntityEvent targetEvent(Entity actor, Entity target, int reason) {
        if (target != null && !(target instanceof LivingEntity)) return null;
        return new EntityTargetLivingEntityEvent(actor, (LivingEntity) target,
            value(EntityTargetEvent.TargetReason.values(), reason, EntityTargetEvent.TargetReason.UNKNOWN));
    }

    private static PlayerArmorStandManipulateEvent manipulate(Player player, ArmorStand stand, int value) {
        var slot = value(EquipmentSlot.values(), value & 255, EquipmentSlot.HAND);
        var hand = hand(value >>> 8);
        var equipment = stand.getEquipment();
        var held = equipment == null ? null : equipment.getItem(slot);
        return new PlayerArmorStandManipulateEvent(player, stand, item(player, hand),
            held == null ? ItemStack.empty() : held.clone(), slot, hand);
    }

    private static EquipmentSlot hand(int value) {
        return value == 1 ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND;
    }

    private static ItemStack item(Player player, EquipmentSlot slot) {
        var stack = player.getInventory().getItem(slot);
        return stack == null ? ItemStack.empty() : stack.clone();
    }

    private static Vector hitPosition(ByteBuffer input) {
        return input.remaining() == 3 * Double.BYTES
            ? new Vector(input.getDouble(), input.getDouble(), input.getDouble()) : new Vector();
    }

    private static CraftBlockData blockData(int id) {
        return net.minecraft.world.level.block.Block.stateById(id).asBlockData();
    }

    private static Event piston(int sub, World world, Block block, int direction, int count, ByteBuffer input) {
        if (direction < 0 || direction >= DIRECTIONS.length || count < 0 || count > 12
                || input.remaining() % 12 != 0 || input.hasRemaining() && input.remaining() / 12 != count) return null;
        var face = DIRECTIONS[direction];
        var moved = new ArrayList<Block>(count);
        for (int i = 0; i < count; i++) {
            moved.add(input.hasRemaining() ? world.getBlockAt(input.getInt(), input.getInt(), input.getInt())
                : block.getRelative(face, i + (sub == 27 ? 1 : 2)));
        }
        return sub == 27 ? new BlockPistonExtendEvent(block, moved, face) : new BlockPistonRetractEvent(block, moved, face);
    }

    private static <T> T value(T[] values, int index, T fallback) {
        return index >= 0 && index < values.length ? values[index] : fallback;
    }
}
