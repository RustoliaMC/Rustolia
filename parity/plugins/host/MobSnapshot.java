import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.Location;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Mob;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason;
import org.bukkit.util.Vector;

/** A read-only handle to one captured mob on the event owner. */
final class MobSnapshot {
    static final int LENGTH = 80; // UUID, type, position, motion, rotation and health.
    static final ThreadLocal<Mob> current = new ThreadLocal<>();
    static final ThreadLocal<Mob> target = new ThreadLocal<>();

    private static boolean active(Object mob) {
        var projectile = LaunchEvents.current.get();
        return current.get() == mob || target.get() == mob || EffectEvents.nonMobActor.get() == mob
            || TargetEvents.previous(mob) || BreedEvents.parent(mob) || RaidEvents.owns(mob) || AnimalEvents.leashAnimal.get() == mob
            || BoatEvents.passenger(mob) || projectile != null && projectile.getShooter() == mob;
    }

    static org.bukkit.entity.IronGolem golem(LiveHost host, FriendlyByteBuf input, boolean playerCreated, boolean spawning) {
        var reason = playerCreated ? SpawnReason.BUILD_IRONGOLEM : SpawnReason.VILLAGE_DEFENSE;
        var actor = read(host, input.readInt(), input, 0, spawning ? reason : null,
            null, LiveHost.captured(host).world, null, name -> switch (name) {
                case "isPlayerCreated" -> playerCreated;
                case "getMaxHealth" -> 100.0;
                default -> throw new UnsupportedOperationException(name);
            });
        if (!(actor instanceof org.bukkit.entity.IronGolem golem) || actor.isDead())
            throw new IllegalArgumentException("Invalid iron golem");
        return golem;
    }

    static org.bukkit.entity.CopperGolem copper(LiveHost host, FriendlyByteBuf input, SpawnReason reason) {
        var mob = read(host, input.readInt(), input, 0, reason,
            null, LiveHost.captured(host).world, null, name -> switch (name) {
                case "getMaxHealth" -> 12.0;
                case "getTarget" -> null;
                case "getWeatheringState" -> io.papermc.paper.world.WeatheringCopperState.UNAFFECTED;
                case "getGolemState" -> org.bukkit.entity.CopperGolem.State.IDLE;
                case "getOxidizing" -> org.bukkit.entity.CopperGolem.Oxidizing.unset();
                default -> throw new UnsupportedOperationException(name);
            });
        if (!(mob instanceof org.bukkit.entity.CopperGolem copper) || mob.isDead())
            throw new IllegalArgumentException("Invalid copper golem");
        return copper;
    }

    static org.bukkit.entity.Wither wither(LiveHost host, FriendlyByteBuf input) {
        var mob = read(host, input.readInt(), input, 0, SpawnReason.BUILD_WITHER,
            null, LiveHost.captured(host).world, null, name -> switch (name) {
                case "getInvulnerabilityTicks", "getInvulnerableTicks" -> 220;
                case "getMaxHealth" -> 300.0;
                case "getTarget" -> null;
                case "isCharged" -> true;
                default -> throw new UnsupportedOperationException(name);
            });
        if (!(mob instanceof org.bukkit.entity.Wither wither) || mob.isDead())
            throw new IllegalArgumentException("Invalid wither");
        return wither;
    }

    static org.bukkit.entity.Snowman snowman(LiveHost host, FriendlyByteBuf input) {
        var mob = read(host, input.readInt(), input, 0, SpawnReason.BUILD_SNOWMAN,
            null, LiveHost.captured(host).world, null, name -> switch (name) {
                case "isDerp" -> false;
                case "getMaxHealth" -> 4.0;
                default -> throw new UnsupportedOperationException(name);
            });
        if (!(mob instanceof org.bukkit.entity.Snowman snowman) || mob.isDead())
            throw new IllegalArgumentException("Invalid snow golem");
        return snowman;
    }

    static String shear(LiveHost host, org.bukkit.entity.Player player, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            int hand = input.readUnsignedByte(), color = input.readUnsignedByte();
            if (hand > 1 || color > 15 || player.getWorld() != LiveHost.captured(host).world) return "cancel";
            var actor = animal(host, input, name -> switch (name) {
                case "isDerp", "isSheared", "isBaby" -> false;
                case "readyToBeSheared", "isAdult" -> true;
                case "getColor" -> org.bukkit.DyeColor.values()[color];
                default -> throw new UnsupportedOperationException(name);
            });
            var tool = ItemStack.STREAM_CODEC.decode(input);
            int count = input.readUnsignedByte();
            var original = new java.util.ArrayList<ItemStack>(count);
            var drops = new java.util.ArrayList<org.bukkit.inventory.ItemStack>(count);
            for (int i = 0; i < count; i++) {
                var item = ItemStack.STREAM_CODEC.decode(input);
                original.add(item);
                drops.add(CraftItemStack.asBukkitCopy(item));
            }
            if (input.isReadable() || actor.isDead()) return "cancel";
            current.set(actor);
            var event = new org.bukkit.event.player.PlayerShearEntityEvent(player, actor,
                CraftItemStack.asBukkitCopy(tool), hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND, drops);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : TrialEvents.edits(original, event.getDrops());
        } finally {
            current.remove();
            input.release();
        }
    }

    static String construct(LiveHost host, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            int count = length == 28 + LENGTH ? 2 : length == 40 + LENGTH ? 3 : 9;
            // The network type follows the id and UUID in the common actor snapshot.
            boolean wither = input.getInt(20) == BuiltInRegistries.ENTITY_TYPE.getId(net.minecraft.world.entity.EntityTypes.WITHER);
            Mob golem = count == 2 ? copper(host, input, SpawnReason.BUILD_COPPERGOLEM) : count == 3 ? snowman(host, input) : wither ? wither(host, input) : golem(host, input, true, true);
            var world = golem.getWorld();
            var blocks = new java.util.ArrayList<org.bukkit.block.Block>(count);
            for (int i = 0; i < count; i++) {
                int x = input.readInt(), y = input.readInt(), z = input.readInt();
                if (!host.owns(world, x >> 4, z >> 4)) return "cancel";
                blocks.add(world.getBlockAt(x, y, z));
            }
            if (input.isReadable()) return "cancel";
            current.set(golem);
            var event = new io.papermc.paper.event.entity.EntityConstructEvent(golem, blocks);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } finally {
            current.remove();
            input.release();
        }
    }

    static String resurrect(LiveHost host, org.bukkit.entity.LivingEntity actor, int hand) {
        var event = new org.bukkit.event.entity.EntityResurrectEvent(actor,
            hand == 2 ? null : hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND);
        event.setCancelled(hand == 2);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "allow";
    }

    static String resurrect(LiveHost host, byte[] data, int length) {
        if (current.get() != null) return "unavailable";
        var input = new RegistryFriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            int hand = input.readUnsignedByte();
            var item = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            if (hand > 2 || item.isEmpty() != (hand == 2)) return "unavailable";
            var equipment = new java.util.concurrent.atomic.AtomicReference<org.bukkit.inventory.EntityEquipment>();
            var actor = animal(host, input, name -> {
                if (!name.equals("getEquipment")) throw new UnsupportedOperationException(name);
                return equipment.get();
            });
            equipment.set(equipment(actor, hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND, item));
            if (input.isReadable()) return "unavailable";
            current.set(actor);
            return resurrect(host, actor, hand);
        } finally {
            current.remove();
            input.release();
        }
    }

    static org.bukkit.inventory.EntityEquipment equipment(Mob holder, EquipmentSlot hand, ItemStack sample) {
        var chances = new EntityAdapterDefaults.DropChances();
        return RustWorld.adapter(org.bukkit.inventory.EntityEquipment.class, (proxy, method, args) ->
            switch (method.getName()) {
                case "getHolder" -> holder;
                case "getItemInHand", "getItemInMainHand" -> CraftItemStack.asBukkitCopy(
                    hand == EquipmentSlot.HAND ? sample : ItemStack.EMPTY);
                case "getItemInOffHand" -> CraftItemStack.asBukkitCopy(
                    hand == EquipmentSlot.OFF_HAND ? sample : ItemStack.EMPTY);
                case "getItem" -> CraftItemStack.asBukkitCopy(args[0] == hand ? sample : ItemStack.EMPTY);
                default -> {
                    if (method.getName().endsWith("DropChance")) yield chances.invoke(method.getName(), args);
                    throw new UnsupportedOperationException(method.toString());
                }
            });
    }

    static String regain(LiveHost host, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            int reason = input.readUnsignedByte();
            double amount = input.readDouble();
            if (reason > 6 || !Double.isFinite(amount)) return "cancel";
            var mob = reason == 2 || reason == 3 ? golem(host, input, reason == 3, false)
                : read(host, input.readInt(), input, 0, null, null, LiveHost.captured(host).world);
            if (mob.isDead() || input.isReadable()) return "cancel";
            var event = new org.bukkit.event.entity.EntityRegainHealthEvent(mob, amount,
                reason == 0 ? org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason.EATING
                    : reason == 1 ? org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason.REGEN
                    : reason == 5 ? org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason.WITHER_SPAWN
                    : reason == 6 ? org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason.WITHER
                    : org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason.CUSTOM);
            current.set(mob);
            host.manager.callEvent(event);
            return event.isCancelled() || !Double.isFinite(event.getAmount()) ? "cancel" : "heal " + event.getAmount();
        } finally {
            current.remove();
            input.release();
        }
    }

    static String anger(LiveHost host, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var world = LiveHost.captured(host).world;
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            int target = input.readInt(), anger = input.readInt();
            var actor = read(host, input.readInt(), input, 0, null, null, world);
            if (!(actor instanceof org.bukkit.entity.PigZombie pig) || input.isReadable()) return "cancel";
            var player = target <= 0 ? null : host.onlinePlayers().stream()
                .filter(p -> p.getEntityId() == target && host.ownsEntity(p) && p.getWorld() == world)
                .findFirst().orElse(null);
            current.set(actor);
            var event = new org.bukkit.event.entity.PigZombieAngerEvent(pig, player, anger);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "anger " + event.getNewAnger();
        } finally {
            current.remove();
            input.release();
        }
    }

    static String enderman(LiveHost host, org.bukkit.entity.Player player, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var world = LiveHost.captured(host).world;
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            int flag = input.readUnsignedByte();
            var actor = read(host, input.readInt(), input, 0, null, null, world);
            if (!(actor instanceof org.bukkit.entity.Enderman enderman) || input.isReadable()) return "cancel";
            current.set(actor);
            if (player != null) {
                if (flag > 1 || player.getWorld() != world || !host.ownsEntity(player)) return "cancel";
                var attack = new com.destroystokyo.paper.event.entity.EndermanAttackPlayerEvent(enderman, player);
                attack.setCancelled(flag != 0);
                host.manager.callEvent(attack);
                return attack.isCancelled() ? "cancel" : "allow";
            }
            var reasons = com.destroystokyo.paper.event.entity.EndermanEscapeEvent.Reason.values();
            if (flag >= reasons.length) return "cancel";
            var escape = new com.destroystokyo.paper.event.entity.EndermanEscapeEvent(enderman, reasons[flag]);
            host.manager.callEvent(escape);
            return escape.isCancelled() ? "cancel" : "allow";
        } finally {
            current.remove();
            input.release();
        }
    }

    static String teleport(LiveHost host, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var world = LiveHost.captured(host).world;
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            var entity = read(host, input.readInt(), input, 0, null, null, world);
            if (!(entity instanceof org.bukkit.entity.Shulker || entity instanceof org.bukkit.entity.Wolf
                || entity instanceof org.bukkit.entity.Cat)) return "cancel";
            var from = entity.getLocation();
            var target = new Location(world, input.readDouble(), input.readDouble(), input.readDouble(),
                from.getYaw(), from.getPitch());
            target.checkFinite();
            if (input.isReadable() || !host.owns(world, target.getBlockX() >> 4, target.getBlockZ() >> 4))
                return "cancel";
            current.set(entity);
            var event = new org.bukkit.event.entity.EntityTeleportEvent(entity, from, target);
            host.manager.callEvent(event);
            var to = event.getTo();
            if (event.isCancelled() || to == null || to.getWorld() != world) return "cancel";
            to.checkFinite();
            if (!host.owns(world, to.getBlockX() >> 4, to.getBlockZ() >> 4)) return "cancel";
            return "to " + to.getX() + " " + to.getY() + " " + to.getZ();
        } finally {
            current.remove();
            input.release();
        }
    }

    static Mob read(LiveHost host, int id, FriendlyByteBuf input) {
        return read(host, id, input, 0, null);
    }

    static Mob read(LiveHost host, int id, FriendlyByteBuf input, int slimeSize, SpawnReason spawning) {
        return read(host, id, input, slimeSize, spawning, null);
    }

    record Equine(java.util.UUID owner, boolean tamed, int temper, int maxTemper) {}

    record Ride(boolean saddled, boolean baby, java.util.List<? extends org.bukkit.entity.LivingEntity> passengers,
                Equine horse, Boolean sitting) {
        org.bukkit.entity.LivingEntity passenger() {
            return passengers.isEmpty() ? null : passengers.getFirst();
        }
    }

    static Mob read(LiveHost host, int id, FriendlyByteBuf input, int slimeSize, SpawnReason spawning, Ride ride) {
        var world = ride == null ? host.blocks.world : LiveHost.captured(host).world;
        return read(host, id, input, slimeSize, spawning, ride, world);
    }

    static Mob read(LiveHost host, int id, FriendlyByteBuf input, int slimeSize, SpawnReason spawning,
                    Ride ride, org.bukkit.World world) {
        return read(host, id, input, slimeSize, spawning, ride, world, null, null);
    }

    static Mob animal(LiveHost host, FriendlyByteBuf input, java.util.function.Function<String, Object> details) {
        return read(host, input.readInt(), input, 0, null, null, LiveHost.captured(host).world, null, details);
    }

    static LivingEntity effectActor(LiveHost host, FriendlyByteBuf input,
                                    java.util.function.Function<String, Object> details) {
        return read(host, input.readInt(), input, 0, null, null, LiveHost.captured(host).world,
            null, details, null, LivingEntity.class);
    }

    static Mob raider(LiveHost host, FriendlyByteBuf input, org.bukkit.World world, java.util.function.Function<String, Object> details) {
        return read(host, input.readInt(), input, 0, null, null, world, null, details);
    }

    private record Shell(org.bukkit.block.BlockFace face, float peek) {}

    static org.bukkit.entity.Shulker shulker(LiveHost host, FriendlyByteBuf input, SpawnReason spawning) {
        int face = input.readUnsignedByte(), peek = input.readUnsignedByte();
        if (face > 5 || peek > 100) throw new IllegalArgumentException("Invalid shulker state");
        var shell = new Shell(org.bukkit.craftbukkit.block.CraftBlock.notchToBlockFace(
            net.minecraft.core.Direction.from3DDataValue(face)), peek / 100.0F);
        return (org.bukkit.entity.Shulker) read(host, input.readInt(), input, 0, spawning,
            null, LiveHost.captured(host).world, shell, null);
    }

    static org.bukkit.entity.EnderDragon dragonLaunch(LiveHost host, int id, FriendlyByteBuf input, Location launch) {
        return dragonSnapshot(host, id, input, launch, org.bukkit.entity.EnderDragon.Phase.STRAFING);
    }

    static org.bukkit.entity.EnderDragon dragonSnapshot(LiveHost host, int id, FriendlyByteBuf input,
            Location owned, org.bukkit.entity.EnderDragon.Phase phase) {
        var mob = read(host, id, input, 0, null, null, owned.getWorld(), null, name -> switch (name) {
            case "getPhase" -> phase;
            default -> throw new UnsupportedOperationException(name);
        }, owned);
        return mob instanceof org.bukkit.entity.EnderDragon dragon ? dragon : null;
    }

    private static Mob read(LiveHost host, int id, FriendlyByteBuf input, int slimeSize, SpawnReason spawning,
                            Ride ride, org.bukkit.World world, Shell shell,
                            java.util.function.Function<String, Object> details) {
        return read(host, id, input, slimeSize, spawning, ride, world, shell, details, null);
    }

    private static Mob read(LiveHost host, int id, FriendlyByteBuf input, int slimeSize, SpawnReason spawning,
                            Ride ride, org.bukkit.World world, Shell shell,
                            java.util.function.Function<String, Object> details, Location launch) {
        return read(host, id, input, slimeSize, spawning, ride, world, shell, details, launch, Mob.class);
    }

    static LivingEntity readSpawner(LiveHost host, int id, FriendlyByteBuf input,
                                    int slimeSize, org.bukkit.World world) {
        return read(host, id, input, slimeSize, SpawnReason.SPAWNER, null, world, null, null, null,
            LivingEntity.class);
    }

    private static <T extends LivingEntity> T read(
            LiveHost host, int id, FriendlyByteBuf input, int slimeSize, SpawnReason spawning,
            Ride ride, org.bukkit.World world, Shell shell,
            java.util.function.Function<String, Object> details, Location launch, Class<T> entityClass) {
        var uuid = input.readUUID();
        var key = BuiltInRegistries.ENTITY_TYPE.get(input.readInt())
            .orElseThrow(() -> new IllegalArgumentException("Unknown mob")).key().identifier();
        var type = org.bukkit.Registry.ENTITY_TYPE.get(CraftNamespacedKey.fromMinecraft(key));
        if (id <= 0 || type == null || type.getEntityClass() == null || !entityClass.isAssignableFrom(type.getEntityClass())
            || current.get() != null) throw new IllegalArgumentException("Invalid mob snapshot");
        double x = input.readDouble(), y = input.readDouble(), z = input.readDouble();
        var velocity = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
        float yaw = input.readFloat(), pitch = input.readFloat(), health = input.readFloat();
        var location = new Location(world, x, y, z, yaw, pitch);
        velocity.checkFinite();
        location.checkFinite();
        var owner = launch == null ? location : launch;
        if (!Float.isFinite(health) || health < 0 || !host.owns(world, owner.getBlockX() >> 4, owner.getBlockZ() >> 4)) {
            throw new IllegalArgumentException("Invalid or unowned mob");
        }
        return RustWorld.adapter(type.getEntityClass().asSubclass(entityClass),
            (proxy, method, args) -> switch (method.getName()) {
                case "getEntityId" -> id;
                case "getUniqueId" -> uuid;
                case "getPersistentDataContainer", "getPersistentDataView" ->
                    EntityAdapterDefaults.eventPersistentData(host, (Entity) proxy);
                case "getType" -> type;
                case "getRecipe", "getRecipes", "getRecipeCount", "setRecipe", "setRecipes" ->
                    TradeSelection.recipe(proxy, method.getName(), args);
                case "getWorld" -> world;
                case "isTamed", "getDomestication", "getMaxDomestication", "getOwnerUniqueId", "getOwner" -> {
                    if (details != null || ride == null || ride.horse() == null)
                        yield readDetail(proxy, method, details, args);
                    var horse = ride.horse();
                    yield switch (method.getName()) {
                        case "isTamed" -> horse.tamed();
                        case "getDomestication" -> horse.temper();
                        case "getMaxDomestication" -> horse.maxTemper();
                        case "getOwnerUniqueId" -> horse.owner();
                        default -> {
                            if (horse.owner() == null) yield null;
                            for (var rider : ride.passengers())
                                if (horse.owner().equals(rider.getUniqueId())) yield rider;
                            throw new UnsupportedOperationException("Horse owner unavailable on this region");
                        }
                    };
                }
                case "isSitting" -> {
                    if (details != null || ride == null || ride.sitting() == null)
                        yield readDetail(proxy, method, details, args);
                    yield ride.sitting();
                }
                case "hasSaddle", "getAge", "isAdult", "isBaby", "getPassengers", "getPassenger", "isEmpty" -> {
                    if (spawning == SpawnReason.EGG && type == org.bukkit.entity.EntityType.TURTLE
                        || spawning == SpawnReason.REHYDRATION && type == org.bukkit.entity.EntityType.HAPPY_GHAST) {
                        if (method.getName().equals("isAdult")) yield false;
                        if (method.getName().equals("isBaby")) yield true;
                        if (method.getName().equals("getAge")) yield EntityAdapterDefaults.BABY_AGE;
                    }
                    if (details != null || ride == null) yield readDetail(proxy, method, details, args);
                    yield switch (method.getName()) {
                        case "hasSaddle" -> ride.saddled();
                        case "getAge" -> ride.baby() ? EntityAdapterDefaults.BABY_AGE : 0;
                        case "isAdult" -> !ride.baby();
                        case "isBaby" -> ride.baby();
                        case "getPassenger" -> ride.passenger();
                        case "getPassengers" -> ride.passengers();
                        default -> ride.passenger() == null;
                    };
                }
                // CreatureSpawnEvent is fired before insertion in the entity lookup.
                case "isValid" -> spawning == null && active(proxy) && health > 0;
                case "isInWorld" -> spawning == null && active(proxy);
                case "getEntitySpawnReason" -> spawning;
                case "getTrackedBy", "getTrackedPlayers" -> {
                    boolean immutable = method.getName().equals("getTrackedBy");
                    if (host instanceof PluginLauncher launcher) yield launcher.visibility.trackedBy(id, uuid, immutable);
                    yield immutable ? java.util.Set.of() : new java.util.HashSet<Player>();
                }
                case "isTrackedBy" -> {
                    if (args[0] == null) throw new IllegalArgumentException("Player cannot be null");
                    yield host instanceof PluginLauncher launcher && launcher.visibility.tracks((Player) args[0], id, uuid);
                }
                case "isVisibleByDefault" -> !(host instanceof PluginLauncher launcher) || launcher.visibility.mobDefault(uuid);
                case "setVisibleByDefault" -> {
                    if (host instanceof PluginLauncher launcher && proxy instanceof Mob mob)
                        launcher.visibility.setMobDefault(mob, (boolean) args[0]);
                    yield null;
                }
                case "getHome", "isActive" -> {
                    if (type == org.bukkit.entity.EntityType.CREAKING && spawning != null) {
                        // SpawnUtil publishes the creature before the heart binds its home.
                        yield method.getName().equals("getHome") ? null : Boolean.FALSE;
                    }
                    if (details != null) yield details.apply(method.getName());
                    throw new UnsupportedOperationException(method.toString());
                }
                case "fromMobSpawner" -> spawning == SpawnReason.SPAWNER;
                case "isDead" -> health <= 0;
                case "getHealth" -> (double) health;
                case "getPeek", "getAttachedFace" -> {
                    if (shell == null) throw new UnsupportedOperationException(method.toString());
                    yield method.getName().equals("getPeek") ? shell.peek() : shell.face();
                }
                case "getSize" -> {
                    yield slimeSize == 0 ? readDetail(proxy, method, details, args) : slimeSize;
                }
                case "getVelocity" -> velocity.clone();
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
                default -> readDetail(proxy, method, details, args);
            });
    }

    private static Object readDetail(Object proxy, java.lang.reflect.Method method,
                                     java.util.function.Function<String, Object> details, Object[] args) {
        if (details != null) {
            try {
                return details.apply(method.getName());
            } catch (UnsupportedOperationException missingDetail) {
                // The type-specific snapshot does not supply this field.
            }
        }
        return EntityAdapterDefaults.read(proxy, method, args);
    }
}
