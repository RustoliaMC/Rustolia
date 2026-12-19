import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.entity.CraftBoat;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.entity.Boat;
import org.bukkit.entity.Player;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Mob;
import org.bukkit.entity.Minecart;
import org.bukkit.entity.Vehicle;
import org.bukkit.entity.EntityType;
import org.bukkit.event.entity.EntityPlaceEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.spy;
import static org.mockito.Mockito.when;

/** Detached during placement, still carrying the departing passenger during exit. */
final class BoatEvents {
    static final ThreadLocal<Vehicle> current = new ThreadLocal<>();

    private static final ThreadLocal<Vehicle> colliding = new ThreadLocal<>();

    // Leash endpoints use the fixed-width entity snapshot. Vehicles share
    // its position and rotation fields, with zero in the unused health slot.
    static Boat leash(LiveHost host, io.netty.buffer.ByteBuf input, boolean leashed,
                      org.bukkit.entity.Entity owner) {
        int typeId = input.getInt(input.readerIndex() + 4 + 16);
        var type = BuiltInRegistries.ENTITY_TYPE.get(typeId).orElseThrow();
        var bukkit = org.bukkit.Registry.ENTITY_TYPE.get(CraftNamespacedKey.fromMinecraft(type.key().identifier()));
        if (bukkit == null || bukkit.getEntityClass() == null
                || !Boat.class.isAssignableFrom(bukkit.getEntityClass())) return null;
        var bytes = input.readSlice(4 + MobSnapshot.LENGTH).nioBuffer();
        return (Boat) read(host, LiveHost.captured(host).world, bytes, true, List.of(), 0, leashed, owner);
    }

    static boolean owns(Object entity) {
        return current.get() == entity || colliding.get() == entity || PlateEvents.current.get() == entity
            || AnimalEvents.leashAnimal.get() == entity
            || HopperEvents.owns(entity);
    }

    private static boolean passenger(Object vehicle, Object actor) {
        return vehicle instanceof Vehicle mount && mount.getPassengers().stream().anyMatch(r -> r == actor);
    }

    static boolean passenger(Object actor) {
        return passenger(current.get(), actor) || passenger(colliding.get(), actor)
            || passenger(PlateEvents.current.get(), actor);
    }

    private static Mob rider(LiveHost host, World world, io.netty.buffer.ByteBuf bytes) {
        var input = new net.minecraft.network.FriendlyByteBuf(bytes);
        return MobSnapshot.read(host, input.readInt(), input, 0, null, null, world);
    }

    static Vehicle contact(LiveHost host, io.netty.buffer.ByteBuf input) {
        return contact(host, input, 0);
    }

    static Vehicle contact(LiveHost host, io.netty.buffer.ByteBuf input, int fire) {
        var world = LiveHost.captured(host).world;
        int count = input.readUnsignedByte();
        if (count > 2 && count != 128 && count != 129) throw new IllegalArgumentException("Vehicle over capacity");
        int extra = 4 * (count & 127) + (count >= 128 ? 4 + MobSnapshot.LENGTH : 0);
        var bytes = input.readSlice(4 + MobSnapshot.LENGTH + extra).nioBuffer();
        var riders = new ArrayList<LivingEntity>(2);
        var vehicle = read(host, world, bytes, true, riders, fire);
        if (!passengers(host, world, bytes, vehicle, riders)) throw new IllegalArgumentException("Invalid riders");
        return vehicle;
    }

    static String movement(LiveHost host, Player player, byte[] data, int length) {
        if (current.get() != null || colliding.get() != null || player != null && !host.ownsEntity(player)) return "cancel";
        var bytes = io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length);
        try {
            var actor = contact(host, bytes);
            current.set(actor);
            int action = bytes.readUnsignedByte();
            if (action == 0 && player == null) {
                var from = new Location(actor.getWorld(), bytes.readDouble(), bytes.readDouble(), bytes.readDouble(),
                    bytes.readFloat(), bytes.readFloat());
                from.checkFinite();
                if (bytes.isReadable()) return "cancel";
                var to = actor.getLocation();
                host.manager.callEvent(new org.bukkit.event.vehicle.VehicleUpdateEvent(actor));
                if (!from.equals(to)) host.manager.callEvent(new org.bukkit.event.vehicle.VehicleMoveEvent(actor, from, to));
                return "allow";
            }
            if (player == null && (action == 5 || action == 4 && actor instanceof Boat)) {
                int x = bytes.readInt(), y = bytes.readInt(), z = bytes.readInt();
                if (bytes.isReadable() || !host.owns(actor.getWorld(), x >> 4, z >> 4)) return "cancel";
                var block = actor.getWorld().getBlockAt(x, y, z);
                var expected = action == 4 ? org.bukkit.Material.LILY_PAD : org.bukkit.Material.BUBBLE_COLUMN;
                if (block.getType() != expected) return "cancel";
                var inside = new io.papermc.paper.event.entity.EntityInsideBlockEvent(actor, block);
                host.manager.callEvent(inside);
                if (inside.isCancelled()) return "cancel";
                if (action == 5) return "allow";
                var change = new org.bukkit.event.entity.EntityChangeBlockEvent(
                    actor, block, net.minecraft.world.level.block.Blocks.AIR.defaultBlockState().asBlockData());
                host.manager.callEvent(change);
                return change.isCancelled() ? "cancel" : "allow";
            }
            org.bukkit.entity.Entity target;
            if (action == 1 && player == null) {
                var other = contact(host, bytes);
                if (other.getEntityId() == actor.getEntityId()) return "cancel";
                colliding.set(other);
                target = other;
            } else if (action == 2 && player != null && player.getWorld() == actor.getWorld()) {
                target = player;
            } else if (action == 3 && player == null && MobSnapshot.current.get() == null) {
                int step = bytes.readUnsignedByte(), forced = bytes.readUnsignedByte();
                var mob = rider(host, actor.getWorld(), bytes);
                if (step > 4 || forced > 1 || bytes.isReadable()) return "cancel";
                if (step >= 3) {
                    if (actor.getPassengers().isEmpty() || !(actor.getPassengers().getLast() instanceof Mob passenger)
                        || passenger.getEntityId() != mob.getEntityId()
                        || !passenger.getUniqueId().equals(mob.getUniqueId())) return "cancel";
                    mob = passenger;
                }
                MobSnapshot.current.set(mob);
                try {
                    if (step != 0) return AnimalEvents.vehicle(host, mob, actor, step - 1, forced == 0);
                    return collide(host, actor, mob);
                } finally {
                    MobSnapshot.current.remove();
                }
            } else return "cancel";
            if (bytes.isReadable()) return "cancel";
            return collide(host, actor, target);
        } finally {
            current.remove();
            colliding.remove();
            bytes.release();
        }
    }

    private static String collide(LiveHost host, Vehicle actor, org.bukkit.entity.Entity target) {
        var event = new org.bukkit.event.vehicle.VehicleEntityCollisionEvent(actor, target);
        host.manager.callEvent(event);
        if (event.isCancelled()) return "cancel";
        if (actor instanceof Boat) {
            var push = new io.papermc.paper.event.entity.EntityCollideWithEntityEvent(actor, target);
            host.manager.callEvent(push);
            if (push.isCancelled()) return "cancel";
        }
        return "allow";
    }

    static String blast(LiveHost host, byte[] data, int length) {
        if (current.get() != null || colliding.get() != null || FireballEvents.current.get() != null) return "cancel";
        var input = new net.minecraft.network.RegistryFriendlyByteBuf(
            io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            int destroy = input.readUnsignedByte();
            float amount = input.readFloat();
            boolean contact = (destroy & 0x80) != 0;
            destroy &= 0x7f;
            if (destroy > 1 || !Float.isFinite(amount)) return "cancel";
            var vehicle = contact(host, input, contact ? input.readShort() : 0);
            current.set(vehicle);
            int id = input.readInt();
            if (id != -20 && id < -11 || id == 0 || contact != (id <= -6 && id != -20)) return "cancel";
            org.bukkit.block.Block block = null;
            if (id < -6 && id != -20) {
                int x = input.readInt(), y = input.readInt(), z = input.readInt();
                var world = vehicle.getWorld();
                if (input.isReadable() || y < world.getMinHeight() || y >= world.getMaxHeight()
                    || !host.owns(world, x >> 4, z >> 4)) return "cancel";
                block = world.getBlockAt(x, y, z);
                if (id == -10) {
                    var event = new io.papermc.paper.event.entity.EntityInsideBlockEvent(vehicle, block);
                    host.manager.callEvent(event);
                    return event.isCancelled() ? "cancel" : "allow";
                }
                if (id == -11) {
                    var event = new org.bukkit.event.entity.EntityCombustByBlockEvent(block, vehicle, amount);
                    host.manager.callEvent(event);
                    float seconds = event.getDuration();
                    return event.isCancelled() || !Float.isFinite(seconds) ? "cancel" : "ignite " + seconds;
                }
            }
            var cause = switch (id) {
                case -9 -> LifeEvents.source("cactus");
                case -8 -> LifeEvents.source("lava");
                case -7 -> LifeEvents.source("in_fire");
                case -6 -> LifeEvents.source("on_fire");
                case -4 -> LifeEvents.anchor(input);
                case -3 -> LifeEvents.source("explosion");
                default -> LifeEvents.explosionIn(host, vehicle.getWorld(), id, input);
            };
            if (cause == null || input.isReadable()) return "cancel";
            if (block != null) {
                cause = spy(cause);
                when(cause.eventBlockDamager()).thenReturn(block);
            }
            var direct = cause.getDirectEntity();
            var attacker = direct == null ? null : direct.getBukkitEntity();
            if (attacker instanceof org.bukkit.entity.Fireball shot) FireballEvents.current.set(shot);
            var source = new org.bukkit.craftbukkit.damage.CraftDamageSource(cause);
            if (destroy == 1) {
                var event = new org.bukkit.event.vehicle.VehicleDestroyEvent(vehicle, source, attacker);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            var event = new org.bukkit.event.vehicle.VehicleDamageEvent(vehicle, source, attacker, amount);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "damage " + (float) event.getDamage();
        } finally {
            FireballEvents.current.remove();
            current.remove();
            input.release();
        }
    }

    static boolean validLength(int action, int length) {
        int extra = length - (6 + MobSnapshot.LENGTH);
        if (action == 97) return extra == 12;
        if (action == 98) extra -= Float.BYTES;
        return extra == 0 || extra == 4 || extra == 8
            || extra == 4 + MobSnapshot.LENGTH || extra == 8 + MobSnapshot.LENGTH;
    }

    static String dispatch(LiveHost host, Player player, int action, byte[] data, int length) {
        var world = LiveHost.captured(host).world;
        if (!validLength(action, length) || data.length < length || current.get() != null
            || !host.ownsEntity(player) || player.getWorld() != world) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        int kind = input.get(), flags = input.get();
        var passengers = new ArrayList<LivingEntity>(2);
        boolean restoring = action == 91 && kind == 4;
        boolean placed = action != 97 && !restoring;
        var boat = read(host, world, input, placed, passengers);
        try {
            current.set(boat);
            if (restoring && (flags != 1 || input.hasRemaining()
                && (input.remaining() != 4 + MobSnapshot.LENGTH || !passengers(host, world, input, boat, passengers)))) return "cancel";
            if (action == 97) {
                int x = input.getInt(), y = input.getInt(), z = input.getInt();
                if ((kind & ~1) != 0 || flags < 0 || flags > 5 || flags < 2 && !(boat instanceof Minecart) || y < world.getMinHeight()
                    || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4)) return "cancel";
                var block = world.getBlockAt(x, y, z);
                if (boat instanceof Minecart && !(block.getBlockData() instanceof org.bukkit.block.data.Rail)) return "cancel";
                var event = new EntityPlaceEvent(boat, player, block,
                    CraftBlock.notchToBlockFace(Direction.from3DDataValue(flags)),
                    kind == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND);
                host.manager.callEvent(event);
                if (event.isCancelled()) return "cancel";
            }
            if (!placed) {
                // Level.addFreshEntity reaches CraftEventFactory.doEntityAddEventCalling.
                var create = new org.bukkit.event.vehicle.VehicleCreateEvent(boat);
                host.manager.callEvent(create);
                return create.isCancelled() ? "cancel" : "allow";
            }
            float amount = action == 98 ? input.getFloat() : 0;
            if (!passengers(host, world, input, boat, passengers)) return "cancel";
            if (action == 98) {
                if ((kind & ~1) != 0 || (flags & ~1) != 0 || !Float.isFinite(amount)
                    || !(player instanceof org.bukkit.craftbukkit.entity.CraftPlayer attacker)) return "cancel";
                if (kind == 1) {
                    if (flags != 0 || amount < 0 || amount > 1) return "cancel";
                    return AttackEvents.attack(host, player, boat, amount);
                }
                var source = new org.bukkit.craftbukkit.damage.CraftDamageSource(LifeEvents.source("player_attack", attacker));
                if (flags == 1) {
                    var event = new org.bukkit.event.vehicle.VehicleDestroyEvent(boat, source, player);
                    host.manager.callEvent(event);
                    return event.isCancelled() ? "cancel" : "allow";
                }
                var event = new org.bukkit.event.vehicle.VehicleDamageEvent(boat, source, player, amount);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "damage " + (float) event.getDamage();
            }
            if (kind < 0 || kind > 3 || (flags & ~1) != 0) return "cancel";
            return AnimalEvents.vehicle(host, player, boat, kind, flags == 1);
        } finally {
            current.remove();
        }
    }

    private static boolean passengers(LiveHost host, World world, ByteBuffer input, Vehicle boat, List<LivingEntity> passengers) {
        boolean mob = input.remaining() == 4 + MobSnapshot.LENGTH || input.remaining() == 8 + MobSnapshot.LENGTH;
        int extra = mob ? 4 + MobSnapshot.LENGTH : 0;
        while (input.remaining() > extra) {
            int id = input.getInt();
            var rider = host.onlinePlayers().stream().filter(p -> p.getEntityId() == id).findFirst().orElse(null);
            if (rider == null || !host.ownsEntity(rider) || rider.getWorld() != world
                || passengers.contains(rider)) return false;
            passengers.add(rider);
        }
        if (mob) {
            if (boat instanceof Minecart && boat.getType() != EntityType.MINECART) return false;
            var bytes = io.netty.buffer.Unpooled.wrappedBuffer(input);
            try {
                var passenger = rider(host, world, bytes);
                if (bytes.isReadable() || passengers.stream().anyMatch(p -> p.getEntityId() == passenger.getEntityId())) return false;
                passengers.add(passenger);
            } finally {
                bytes.release();
            }
        }
        if ((boat instanceof org.bukkit.entity.ChestBoat || boat instanceof Minecart) && passengers.size() > 1) return false;
        return true;
    }

    static Vehicle storage(LiveHost host, ByteBuffer input) {
        var world = LiveHost.captured(host).world;
        var passengers = new ArrayList<LivingEntity>(1);
        var boat = read(host, world, input, true, passengers);
        if (!(boat instanceof org.bukkit.inventory.InventoryHolder)
            || !passengers(host, world, input, boat, passengers)) return null;
        return boat;
    }

    private static Vehicle read(LiveHost host, World world, ByteBuffer input, boolean placed, List<LivingEntity> passengers) {
        return read(host, world, input, placed, passengers, 0);
    }

    private static Vehicle read(LiveHost host, World world, ByteBuffer input, boolean placed, List<LivingEntity> passengers, int fire) {
        return read(host, world, input, placed, passengers, fire, false, null);
    }

    private static Vehicle read(LiveHost host, World world, ByteBuffer input, boolean placed, List<LivingEntity> passengers,
                                int fire, boolean leashed, org.bukkit.entity.Entity leashHolder) {
        int id = input.getInt();
        var uuid = new UUID(input.getLong(), input.getLong());
        var holder = BuiltInRegistries.ENTITY_TYPE.get(input.getInt()).orElseThrow();
        var key = CraftNamespacedKey.fromMinecraft(holder.key().identifier());
        var type = org.bukkit.Registry.ENTITY_TYPE.get(key);
        var at = new Location(world, input.getDouble(), input.getDouble(), input.getDouble());
        var motion = new Vector(input.getDouble(), input.getDouble(), input.getDouble());
        at.setYaw(input.getFloat());
        at.setPitch(input.getFloat());
        at.checkFinite();
        motion.checkFinite();
        if (id <= 0 || input.getFloat() != 0 || type == null || type.getEntityClass() == null
            || !(Boat.class.isAssignableFrom(type.getEntityClass()) || type == EntityType.MINECART
                || type == EntityType.CHEST_MINECART || type == EntityType.HOPPER_MINECART
                || type == EntityType.FURNACE_MINECART || type == EntityType.TNT_MINECART)
            || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            throw new IllegalArgumentException("Invalid boat snapshot");
        return RustWorld.adapter(type.getEntityClass().asSubclass(Vehicle.class), (proxy, method, args) -> switch (method.getName()) {
            case "getEntityId" -> id;
            case "getUniqueId" -> uuid;
            case "getType" -> type;
            case "getWorld" -> world;
            case "getInventory" -> HopperEvents.inventory(proxy);
            case "getExplosionSpeedFactor" -> 1.0F;
            case "getYield" -> 4.0F;
            case "isIncendiary" -> false;
            case "getBoatMaterial" -> org.bukkit.Material.matchMaterial(key.toString());
            case "getBoatType" -> CraftBoat.boatTypeFromNms(holder.value());
            case "getWoodType" -> CraftBoat.getTreeSpecies(holder.value());
            case "isValid", "isInWorld" -> placed && owns(proxy);
            case "isDead" -> false;
            case "getTicksLived" -> 1;
            case "getFireTicks" -> fire;
            case "getMaxFireTicks" -> 20;
            case "isVisualFire" -> false;
            case "getFreezeTicks" -> 0;
            case "getMaxFreezeTicks" -> 140;
            case "isFrozen" -> false;
            case "getFallDistance" -> 0.0F;
            case "isOnGround" -> false;
            case "isSilent" -> false;
            case "hasGravity" -> true;
            case "isInvulnerable" -> false;
            case "isGlowing" -> false;
            case "isCustomNameVisible" -> false;
            case "getCustomName", "customName" -> null;
            case "getName" -> type.name();
            case "getScoreboardTags" -> java.util.Set.of();
            case "getChunk" -> at.getChunk();
            case "getServer" -> org.bukkit.Bukkit.getServer();
            case "getFacing" -> CraftBlock.notchToBlockFace(Direction.fromYRot(at.getYaw()));
            case "getPose" -> org.bukkit.entity.Pose.STANDING;
            case "getVehicle" -> null;
            case "isInsideVehicle" -> false;
            case "isPersistent" -> true;
            case "fromMobSpawner" -> false;
            case "getOrigin" -> null;
            case "getMetadata" -> List.of();
            case "hasMetadata" -> false;
            case "getPortalCooldown" -> 0;
            case "isSneaking", "isSprinting", "isSwimming", "isInWater", "isUnderWater",
                "isInLava", "isInRain", "isInBubbleColumn" -> false;
            case "getLastDamageCause" -> null;
            case "getFuseTicks" -> -1;
            case "isIgnited" -> false;
            case "isLeashed" -> leashed;
            case "getLeashHolder" -> {
                if (leashHolder == null) throw new IllegalStateException("Leash holder unavailable");
                yield leashHolder;
            }
            case "isEmpty" -> passengers.isEmpty();
            case "getPassengers" -> List.copyOf(passengers);
            case "getPassenger" -> passengers.isEmpty() ? null : passengers.getFirst();
            case "getVelocity" -> motion.clone();
            case "getX" -> at.getX();
            case "getY" -> at.getY();
            case "getZ" -> at.getZ();
            case "getYaw" -> at.getYaw();
            case "getPitch" -> at.getPitch();
            case "getLocation" -> {
                if (args == null) yield at.clone();
                var target = (Location) args[0];
                if (target == null) yield null;
                target.setWorld(world);
                target.setYaw(at.getYaw());
                target.setPitch(at.getPitch());
                yield target.set(at.getX(), at.getY(), at.getZ());
            }
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }
}
