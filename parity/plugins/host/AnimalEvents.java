import java.nio.ByteBuffer;
import java.util.UUID;
import net.minecraft.core.registries.BuiltInRegistries;
import org.bukkit.Location;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.entity.Animals;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.EntityEnterLoveModeEvent;
import org.bukkit.event.entity.EntityUnleashEvent;
import org.bukkit.event.entity.EntityUnleashEvent.UnleashReason;

/** Read-only pre-love adult snapshot. Only the event's decision is writable. */
final class AnimalEvents {
    static final ThreadLocal<Animals> current = new ThreadLocal<>();

    static boolean validLength(int length) {
        return length == 64 || length == 80; // Optional previous breeder UUID.
    }

    private static boolean equine(EntityType type) {
        return type == EntityType.HORSE || type == EntityType.DONKEY || type == EntityType.MULE
            || type == EntityType.SKELETON_HORSE || type == EntityType.ZOMBIE_HORSE
            || type == EntityType.CAMEL || type == EntityType.CAMEL_HUSK || type == EntityType.LLAMA || type == EntityType.TRADER_LLAMA;
    }

    static String phantom(LiveHost host, Player player, byte[] data) {
        var input = ByteBuffer.wrap(data);
        var world = LiveHost.captured(host).world;
        int x = input.getInt(), y = input.getInt(), z = input.getInt();
        if (player.getWorld() != world || !host.owns(world, x >> 4, z >> 4)) return "abort";
        var event = new com.destroystokyo.paper.event.entity.PhantomPreSpawnEvent(
            new Location(world, x, y, z), player, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.NATURAL);
        host.manager.callEvent(event);
        return !event.isCancelled() ? "allow" : event.shouldAbortSpawn() ? "abort" : "cancel";
    }

    static String bat(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new net.minecraft.network.FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            int awake = input.readUnsignedByte();
            var entity = MobSnapshot.animal(host, input, name -> switch (name) {
                case "isAwake" -> awake == 0;
                default -> throw new UnsupportedOperationException(name);
            });
            if (awake > 1 || !(entity instanceof org.bukkit.entity.Bat bat)
                || bat.isDead() || input.isReadable()) return "cancel";
            MobSnapshot.current.set(bat);
            var event = new org.bukkit.event.entity.BatToggleSleepEvent(bat, awake == 1);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String turtle(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var world = LiveHost.captured(host).world;
        var input = new net.minecraft.network.FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            int action = input.readUnsignedByte(), egg = input.readUnsignedByte();
            var home = new Location(world, input.readInt(), input.readInt(), input.readInt());
            var at = new Location(world, input.readInt(), input.readInt(), input.readInt());
            if (action > 5 || egg > 1 || action > 0 && (egg != 1
                || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))) return "cancel";
            var mob = MobSnapshot.animal(host, input, name -> switch (name) {
                case "isAdult" -> true;
                case "isBaby", "isGoingHome" -> false;
                case "isLayingEgg", "isDigging" -> action > 1;
                case "hasEgg" -> egg == 1;
                case "getHome" -> home.clone();
                default -> throw new UnsupportedOperationException(name);
            });
            if (!(mob instanceof org.bukkit.entity.Turtle turtle) || mob.isDead() || input.isReadable()) return "cancel";
            MobSnapshot.current.set(turtle);
            if (action >= 2) {
                var event = new com.destroystokyo.paper.event.entity.TurtleLayEggEvent(turtle, at, action - 1);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "eggs " + event.getEggCount();
            }
            if (action == 1) {
                var event = new com.destroystokyo.paper.event.entity.TurtleStartDiggingEvent(turtle, at);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            var event = new com.destroystokyo.paper.event.entity.TurtleGoHomeEvent(turtle);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String enterHive(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new net.minecraft.network.FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            int flags = input.readUnsignedByte(), x = input.readInt(), y = input.readInt(), z = input.readInt();
            var world = LiveHost.captured(host).world;
            if (flags > 3 || !host.owns(world, x >> 4, z >> 4) || y < world.getMinHeight() || y >= world.getMaxHeight())
                return "cancel";
            var block = world.getBlockAt(x, y, z);
            var mob = MobSnapshot.animal(host, input, name -> switch (name) {
                case "isAdult" -> (flags & 2) == 0;
                case "isBaby" -> (flags & 2) != 0;
                case "hasNectar" -> (flags & 1) != 0;
                default -> throw new UnsupportedOperationException(name);
            });
            if (!(mob instanceof org.bukkit.entity.Bee) || mob.isDead() || input.isReadable()
                || !(block.getBlockData() instanceof org.bukkit.block.data.type.Beehive)) return "cancel";
            MobSnapshot.current.set(mob);
            var event = new org.bukkit.event.entity.EntityEnterBlockEvent(mob, block);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String wolf(LiveHost host, Player player, byte[] data, int length) {
        if (MobSnapshot.current.get() != null || player != null && !host.ownsEntity(player)) return "cancel";
        var input = new net.minecraft.network.FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            int flags = input.readUnsignedByte(), collar = input.readUnsignedByte(), action = input.readUnsignedByte();
            var owner = (flags & 1) == 0 ? null : input.readUUID();
            boolean seated = (flags & 4) != 0;
            if (flags > 7 || collar > 15 || action > 17 || (player == null) != (action == 17)
                || input.readableBytes() != MobSnapshot.LENGTH + 4) return "cancel";
            var mob = MobSnapshot.animal(host, input, name -> switch (name) {
                case "isAdult" -> (flags & 2) == 0;
                case "isBaby" -> (flags & 2) != 0;
                case "isSitting" -> seated;
                case "isTrusting" -> false;
                case "getCollarColor" -> org.bukkit.DyeColor.getByWoolData((byte) collar);
                case "isTamed" -> owner != null;
                case "getOwnerUniqueId" -> owner;
                case "getOwner" -> {
                    if (owner == null) yield null;
                    if (player != null && owner.equals(player.getUniqueId())) yield player;
                    throw new UnsupportedOperationException("Pet owner unavailable on this region");
                }
                default -> throw new UnsupportedOperationException(name);
            });
            if (!(mob instanceof org.bukkit.entity.Wolf || mob instanceof org.bukkit.entity.Cat
                || action >= 16 && mob instanceof org.bukkit.entity.Parrot
                || action == 16 && (mob instanceof org.bukkit.entity.Ocelot
                    || mob instanceof org.bukkit.entity.AbstractNautilus)) || mob.isDead()
                || player != null && player.getWorld() != mob.getWorld()) return "cancel";
            MobSnapshot.current.set(mob);
            if (action == 17) {
                var event = new io.papermc.paper.event.entity.EntityToggleSitEvent(mob, !seated);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            if (action == 16) {
                if (owner != null) return "cancel";
                var event = new org.bukkit.event.entity.EntityTameEvent(mob, player);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            if (!player.getUniqueId().equals(owner) || action == collar) return "cancel";
            var event = new io.papermc.paper.event.entity.EntityDyeEvent(
                mob, org.bukkit.DyeColor.getByWoolData((byte) action), player);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "dye " + event.getColor().getWoolData();
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static final ThreadLocal<org.bukkit.entity.Entity> leashAnimal = new ThreadLocal<>();

    static boolean leashLength(int length) {
        int extra = length - 11 - MobSnapshot.LENGTH;
        // Optional knot (32), previous or new animal holder (84), or both during transfer.
        return extra == 0 || extra == 32 || extra == 84 || extra == 116;
    }

    static String leash(LiveHost host, Player player, byte[] data, int length) {
        if (MobSnapshot.current.get() != null || BoatEvents.current.get() != null
                || player != null && !host.ownsEntity(player)) return "cancel";
        var input = new net.minecraft.network.FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            int cause = input.readUnsignedByte(), hand = input.readUnsignedByte(), drop = input.readUnsignedByte();
            int holderId = input.readInt();
            if (cause > 4 || drop > 1 || (cause < 2) != (player != null) || player != null && hand > 1) return "cancel";
            int extra = input.readableBytes() - 4 - MobSnapshot.LENGTH;
            var knot = extra == 32 || extra == 116 ? KnotEvents.read(host, input, cause != 3) : null;
            org.bukkit.entity.Entity animal = null;
            if (extra >= 84) {
                animal = BoatEvents.leash(host, input, false, null);
                if (animal == null) animal = MobSnapshot.read(host, input.readInt(), input, 0, null, null,
                    LiveHost.captured(host).world);
            }
            boolean toKnot = knot != null && holderId == knot.getEntityId();
            boolean toAnimal = animal != null && holderId == animal.getEntityId();
            if (cause == 0 && !(toKnot || toAnimal || holderId == player.getEntityId())) return "cancel";
            org.bukkit.entity.Entity proposed = toKnot ? knot : toAnimal ? animal : player;
            org.bukkit.entity.Entity holder;
            if (cause == 0) {
                holder = knot != null && !toKnot ? knot : animal != null && !toAnimal ? animal
                    : toKnot || toAnimal ? player : null;
            } else {
                holder = knot != null ? knot : animal != null ? animal : host.onlinePlayers().stream()
                    .filter(p -> p.getEntityId() == holderId && host.ownsEntity(p)
                        && p.getWorld() == LiveHost.captured(host).world).findFirst().orElse(null);
            }
            KnotEvents.current.set(knot);
            leashAnimal.set(animal);
            org.bukkit.entity.Entity mob = BoatEvents.leash(host, input, cause != 0 || holder != null, holder);
            if (mob == null) mob = MobSnapshot.animal(host, input, name -> switch (name) {
                case "isLeashed" -> cause != 0 || holder != null;
                case "getLeashHolder" -> {
                    if (holder == null) throw new IllegalStateException("Leash holder unavailable");
                    yield holder;
                }
                default -> throw new UnsupportedOperationException(name);
            });
            if (input.isReadable() || player != null && player.getWorld() != mob.getWorld()) return "cancel";
            if (mob instanceof org.bukkit.entity.Boat boat) BoatEvents.current.set(boat);
            else MobSnapshot.current.set((org.bukkit.entity.Mob) mob);
            var slot = hand == 0 ? org.bukkit.inventory.EquipmentSlot.HAND : org.bukkit.inventory.EquipmentSlot.OFF_HAND;
            if (cause == 0) {
                var event = new org.bukkit.event.entity.PlayerLeashEntityEvent(mob, proposed, player, slot);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "drop " + (drop != 0);
            }
            EntityUnleashEvent event = cause == 1
                ? new org.bukkit.event.player.PlayerUnleashEntityEvent(mob, player, slot, drop != 0)
                : new EntityUnleashEvent(mob, switch (cause) {
                    case 2 -> UnleashReason.DISTANCE;
                    case 3 -> UnleashReason.HOLDER_GONE;
                    default -> UnleashReason.LEASHED_GONE;
                }, drop != 0);
            host.manager.callEvent(event);
            return cause <= 2 && event.isCancelled() ? "cancel" : "drop " + event.isDropLeash();
        } finally {
            leashAnimal.remove();
            BoatEvents.current.remove();
            KnotEvents.current.remove();
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String horse(LiveHost host, Player player, byte[] data, int length) {
        if (MobSnapshot.current.get() != null || player != null && !host.ownsEntity(player)) return "cancel";
        var input = new net.minecraft.network.FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            int flags = input.readUnsignedByte(), temper = input.readInt(), maxTemper = input.readInt();
            var owner = (flags & 4) == 0 ? null : input.readUUID();
            boolean jumping = (flags & 8) != 0;
            float power = jumping ? input.readFloat() : 0;
            boolean pose = (flags & 16) != 0, sitting = (flags & 32) != 0;
            if (flags > 63 || pose != (player == null) || pose && jumping || sitting && !pose
                || !Float.isFinite(power) || input.readableBytes() != 4 + MobSnapshot.LENGTH) return "cancel";
            var details = new MobSnapshot.Equine(owner, (flags & 1) != 0, temper, maxTemper);
            var ride = new MobSnapshot.Ride((flags & 2) != 0, false,
                player == null ? java.util.List.of() : java.util.List.of(player), details, pose ? !sitting : null);
            var mob = MobSnapshot.read(host, input.readInt(), input, 0, null, ride);
            if (!(mob instanceof org.bukkit.entity.AbstractHorse horse) || !equine(horse.getType())
                || mob.isDead() || player != null && mob.getWorld() != player.getWorld()) return "cancel";
            MobSnapshot.current.set(mob);
            if (pose) {
                if (!(horse instanceof org.bukkit.entity.Camel)) return "cancel";
                var toggle = new io.papermc.paper.event.entity.EntityToggleSitEvent(horse, sitting);
                host.manager.callEvent(toggle);
                return toggle.isCancelled() ? "cancel" : "allow";
            }
            org.bukkit.event.Event event = jumping ? new org.bukkit.event.entity.HorseJumpEvent(horse, power)
                : new org.bukkit.event.entity.EntityTameEvent(horse, player);
            host.manager.callEvent(event);
            // CraftEventFactory.callHorseJumpEvent only returns cancellation.
            return ((org.bukkit.event.Cancellable) event).isCancelled() ? "cancel" : "allow";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String ride(LiveHost host, Player player, byte[] data, int length) {
        if (MobSnapshot.current.get() != null || MobSnapshot.target.get() != null
            || player != null && !host.ownsEntity(player)) return "cancel";
        var input = new net.minecraft.network.FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            int action = input.readUnsignedByte(), flags = input.readUnsignedByte(), id = input.readInt();
            if (action > 3 || flags > 15 || ((flags & 8) != 0) != (player == null)) return "cancel";
            boolean cancellable = (flags & 1) != 0;
            // On exit the passenger's vehicle reference has already been cleared.
            // The vehicle still lists the departing passenger in both events.
            var body = new net.minecraft.network.FriendlyByteBuf(input.readSlice(MobSnapshot.LENGTH));
            org.bukkit.entity.LivingEntity actor = player;
            if (actor == null) {
                var rider = MobSnapshot.read(host, input.readInt(), input, 0, null);
                MobSnapshot.target.set(rider);
                actor = rider;
            }
            if (actor.getEntityId() == id) return "cancel";
            var world = actor.getWorld();
            var passengers = new java.util.ArrayList<org.bukkit.entity.LivingEntity>(2);
            while (input.isReadable()) {
                int passenger = input.readInt();
                var rider = actor.getEntityId() == passenger ? actor
                    : host.onlinePlayers().stream().filter(p -> p.getEntityId() == passenger
                        && host.ownsEntity(p) && p.getWorld() == world).findFirst().orElse(null);
                if (rider == null || passengers.contains(rider)) return "cancel";
                passengers.add(rider);
            }
            if (passengers.contains(actor) != (action >= 2)) return "cancel";
            var ride = new MobSnapshot.Ride((flags & 2) != 0, (flags & 4) != 0,
                java.util.List.copyOf(passengers), null, null);
            var animal = MobSnapshot.read(host, id, body, 0, null, ride);
            if (animal.getWorld() != world) return "cancel";
            MobSnapshot.current.set(animal);
            if (animal instanceof org.bukkit.entity.Vehicle vehicle) {
                return vehicle(host, actor, vehicle, action, cancellable);
            }
            if (action != 1 && action != 3) return "allow";
            org.bukkit.event.Event event = action == 1
                ? new org.bukkit.event.entity.EntityMountEvent(actor, animal)
                : new org.bukkit.event.entity.EntityDismountEvent(actor, animal, cancellable);
            host.manager.callEvent(event);
            return cancellable && ((org.bukkit.event.Cancellable) event).isCancelled() ? "cancel" : "allow";
        } finally {
            MobSnapshot.target.remove();
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String vehicle(LiveHost host, org.bukkit.entity.LivingEntity player, org.bukkit.entity.Vehicle vehicle, int action, boolean cancellable) {
        org.bukkit.event.Event event = switch (action) {
            case 0 -> new org.bukkit.event.vehicle.VehicleEnterEvent(vehicle, player);
            case 1 -> new org.bukkit.event.entity.EntityMountEvent(player, vehicle);
            case 2 -> new org.bukkit.event.vehicle.VehicleExitEvent(vehicle, player, cancellable);
            default -> new org.bukkit.event.entity.EntityDismountEvent(player, vehicle, cancellable);
        };
        host.manager.callEvent(event);
        return cancellable && ((org.bukkit.event.Cancellable) event).isCancelled() ? "cancel" : "allow";
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (!validLength(length) || data.length < length || current.get() != null
            || !host.ownsEntity(player) || player.getWorld() != LiveHost.captured(host).world) return "reject";
        var input = ByteBuffer.wrap(data, 0, length);
        int id = input.getInt();
        var uuid = new UUID(input.getLong(), input.getLong());
        var key = BuiltInRegistries.ENTITY_TYPE.get(input.getInt()).orElseThrow().key().identifier();
        var type = org.bukkit.Registry.ENTITY_TYPE.get(CraftNamespacedKey.fromMinecraft(key));
        if (type != EntityType.COW && type != EntityType.SHEEP
            && type != EntityType.CHICKEN && type != EntityType.PIG && type != EntityType.STRIDER
            && type != EntityType.WOLF && type != EntityType.CAT && type != EntityType.BEE
            && type != EntityType.FROG && type != EntityType.AXOLOTL && type != EntityType.TURTLE
            && type != EntityType.NAUTILUS && type != EntityType.GOAT && type != EntityType.ARMADILLO
            && type != EntityType.OCELOT && type != EntityType.RABBIT && type != EntityType.PANDA && type != EntityType.FOX
            && !equine(type)) return "reject";
        double x = input.getDouble(), y = input.getDouble(), z = input.getDouble();
        float yaw = input.getFloat(), pitch = input.getFloat(), health = input.getFloat();
        int ticks = input.getInt();
        UUID cause = input.hasRemaining() ? new UUID(input.getLong(), input.getLong()) : null;
        var world = player.getWorld();
        var location = new Location(world, x, y, z, yaw, pitch);
        location.checkFinite();
        if (id <= 0 || !Float.isFinite(health) || health <= 0 || ticks > 0
            || !host.owns(world, location.getBlockX() >> 4, location.getBlockZ() >> 4)) return "reject";

        var animal = RustWorld.adapter(type.getEntityClass().asSubclass(Animals.class),
            (proxy, method, args) -> switch (method.getName()) {
                case "getEntityId" -> id;
                case "getUniqueId" -> uuid;
                case "getPersistentDataContainer", "getPersistentDataView" ->
                    EntityAdapterDefaults.eventPersistentData(host, (Animals) proxy);
                case "getType" -> type;
                case "isValid" -> current.get() == proxy;
                case "getWorld" -> world;
                case "getX" -> x;
                case "getY" -> y;
                case "getZ" -> z;
                case "getYaw" -> yaw;
                case "getPitch" -> pitch;
                case "getLocation" -> {
                    if (args == null) yield location.clone();
                    var target = (Location) args[0];
                    if (target == null) yield null;
                    target.setWorld(world);
                    target.setYaw(yaw);
                    target.setPitch(pitch);
                    yield target.set(x, y, z);
                }
                case "getHealth" -> (double) health;
                case "getAge" -> 0;
                case "isAdult", "canBreed" -> true;
                case "isLoveMode" -> ticks > 0;
                case "getLoveModeTicks" -> ticks;
                case "getBreedCause" -> cause;
                default -> EntityAdapterDefaults.read(proxy, method, args);
            });
        var event = new EntityEnterLoveModeEvent(animal, player, 600);
        current.set(animal);
        try {
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "ticks " + event.getTicksInLove();
        } finally {
            current.remove();
        }
    }
}
