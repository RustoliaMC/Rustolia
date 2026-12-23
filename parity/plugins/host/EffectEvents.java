import io.netty.buffer.Unpooled;
import io.papermc.paper.event.entity.EntityEffectTickEvent;
import java.nio.ByteBuffer;
import java.util.UUID;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.FriendlyByteBuf;
import org.bukkit.Location;
import org.bukkit.craftbukkit.potion.CraftPotionEffectType;
import org.bukkit.entity.AreaEffectCloud;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Mob;
import org.bukkit.entity.SplashPotion;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.EntityPotionEffectEvent;
import org.bukkit.event.entity.EntityPotionEffectEvent.Action;
import org.bukkit.event.entity.EntityPotionEffectEvent.Cause;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.util.Vector;

/** One proposed change on the target player's owner, before mutation. */
final class EffectEvents {
    static final int TICK_LENGTH = Integer.BYTES + 1;
    static final ThreadLocal<LivingEntity> nonMobActor = new ThreadLocal<>();

    static String appearance(LiveHost host, Player player, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            var source = MobSnapshot.read(host, input.readInt(), input, 0, null, null, player.getWorld());
            if (!(source instanceof org.bukkit.entity.ElderGuardian elder) || source.isDead()
                || input.isReadable()) return "cancel";
            MobSnapshot.current.set(source);
            var event = new io.papermc.paper.event.entity.ElderGuardianAppearanceEvent(elder, player);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String tick(LiveHost host, Player player, byte[] data, int length) {
        if (length != TICK_LENGTH || data.length < length || !host.ownsEntity(player)) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        var holder = BuiltInRegistries.MOB_EFFECT.get(input.getInt());
        if (holder.isEmpty()) return "cancel";
        var type = CraftPotionEffectType.minecraftHolderToBukkit(holder.get());
        var event = new EntityEffectTickEvent(player, type, Byte.toUnsignedInt(input.get()));
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "allow";
    }

    static String cure(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null || nonMobActor.get() != null) return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            // A failed transform resets the timer and removes Strength with
            // the same cause after the converting flag has been cleared.
            boolean[] converting = {true};
            var actor = MobSnapshot.effectActor(host, input, name -> {
                if (name.equals("isConverting")) return converting[0];
                throw new UnsupportedOperationException(name);
            });
            var holder = BuiltInRegistries.MOB_EFFECT.get(input.readInt());
            if (holder.isEmpty() || actor.isDead()) return "cancel";
            var type = CraftPotionEffectType.minecraftHolderToBukkit(holder.get());
            int flags = input.readUnsignedByte();
            var action = switch (flags) {
                case 0 -> Action.ADDED;
                case 1, 5 -> Action.CHANGED;
                case 2 -> Action.REMOVED;
                default -> throw new IllegalArgumentException("Invalid cure effect action");
            };
            boolean remove = action == Action.REMOVED;
            boolean cookie = actor.getType() == EntityType.PARROT;
            boolean witherRose = type == PotionEffectType.WITHER;
            if (witherRose) {
                if (remove || actor.getType() == EntityType.WITHER
                    || actor.getType() == EntityType.WITHER_SKELETON) return "cancel";
            } else if (cookie) {
                if (remove || type != PotionEffectType.POISON) return "cancel";
            } else if (actor.getType() == EntityType.ZOMBIE_VILLAGER) {
                converting[0] = !(remove && type == PotionEffectType.STRENGTH);
                if (type != PotionEffectType.STRENGTH && !(remove && type == PotionEffectType.WEAKNESS)) return "cancel";
            } else if (remove || type != PotionEffectType.NAUSEA || (actor.getType() != EntityType.VILLAGER
                && actor.getType() != EntityType.ZOMBIFIED_PIGLIN && actor.getType() != EntityType.ZOGLIN)) {
                return "cancel";
            }
            var layers = input.nioBuffer();
            var proposed = remove ? null : layer(layers, type, null);
            if (!remove && (proposed == null || proposed.getDuration() <= 0)) return "cancel";
            PotionEffect old = null;
            while (layers.hasRemaining()) {
                old = layer(layers, type, old);
                if (old == null) return "cancel";
            }
            if ((action == Action.ADDED) != (old == null)) return "cancel";
            var event = new EntityPotionEffectEvent(actor, old, proposed, null,
                witherRose ? Cause.WITHER_ROSE : cookie ? Cause.FOOD : Cause.CONVERSION,
                action, remove || flags == 5);
            if (actor instanceof Mob mob) MobSnapshot.current.set(mob);
            else nonMobActor.set(actor);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "override " + event.isOverride();
        } finally {
            nonMobActor.remove();
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static boolean validLength(int length) {
        return length >= 15 && length <= 9 + 195 + 6 * 257;
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (!validLength(length) || data.length < length || !host.ownsEntity(player)) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        var holder = BuiltInRegistries.MOB_EFFECT.get(input.getInt());
        if (holder.isEmpty()) return "cancel";
        var type = CraftPotionEffectType.minecraftHolderToBukkit(holder.get());
        int sourceId = input.getInt(), flags = Byte.toUnsignedInt(input.get());
        Cause cause = switch (flags >>> 3) {
            case 0 -> Cause.COMMAND;
            case 1 -> Cause.POTION_DRINK;
            case 2 -> Cause.MILK;
            case 3 -> Cause.FOOD;
            case 4 -> Cause.UNKNOWN;
            case 5 -> Cause.POTION_SPLASH;
            case 6 -> Cause.AREA_EFFECT_CLOUD;
            case 7 -> Cause.EXPIRATION;
            case 8 -> Cause.ATTACK;
            case 9 -> Cause.ARROW;
            case 10 -> Cause.WARDEN;
            case 11 -> Cause.CONDUIT;
            case 12 -> Cause.BEACON;
            case 13 -> Cause.AXOLOTL;
            case 14 -> Cause.DOLPHIN;
            case 15 -> Cause.TOTEM;
            case 16 -> Cause.NAUTILUS;
            case 17 -> Cause.TURTLE_HELMET;
            default -> null;
        };
        flags &= 7;
        Action action = switch (flags) {
            case 0 -> Action.ADDED;
            case 1, 5 -> Action.CHANGED;
            case 2 -> Action.REMOVED;
            case 3 -> Action.CLEARED;
            default -> null;
        };
        boolean give = action == Action.ADDED || action == Action.CHANGED;
        if (cause == null || action == null || sourceId < -1 || (!give && sourceId != -1)) return "cancel";
        boolean splash = cause == Cause.POTION_SPLASH, cloud = cause == Cause.AREA_EFFECT_CLOUD;
        boolean attack = cause == Cause.ATTACK, arrow = cause == Cause.ARROW;
        boolean support = cause == Cause.DOLPHIN || cause == Cause.AXOLOTL && give;
        if (cause == Cause.AXOLOTL && !give && (action != Action.REMOVED || type != PotionEffectType.MINING_FATIGUE))
            return "cancel";
        if (sourceId >= 0 && cause != Cause.COMMAND && !splash && !cloud && !attack && !arrow && !support)
            return "cancel";
        if (cause == Cause.MILK && action != Action.CLEARED) return "cancel";
        if (cause == Cause.EXPIRATION && action != Action.REMOVED) return "cancel";
        // The command executor can be remote. Projectile and cloud owners,
        // however, are resolved locally before the dose enters the mailbox.
        Player actor = attack || support || arrow || sourceId == -1 ? null : sourceId == player.getEntityId() ? player
            : host.onlinePlayers().stream().filter(p -> p.getEntityId() == sourceId).findFirst().orElse(null);
        Entity source = actor;
        if (arrow) {
            if (!give || sourceId <= 0 || ArrowEvents.current.get() != null) return "cancel";
            source = ArrowEvents.effect(host, player, input, sourceId);
            if (source == null) return "cancel";
        } else if (attack || support) {
            if (!give || sourceId <= 0 || sourceId == player.getEntityId()
                || input.remaining() < MobSnapshot.LENGTH + 6) return "cancel";
            var mob = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, input.position(), MobSnapshot.LENGTH));
            try {
                source = MobSnapshot.read(host, sourceId, mob, 0, null, null, player.getWorld());
                boolean expected = cause == Cause.DOLPHIN ? source.getType() == EntityType.DOLPHIN
                    && type == PotionEffectType.DOLPHINS_GRACE
                    : support ? source.getType() == EntityType.AXOLOTL
                    && type == PotionEffectType.REGENERATION : switch (source.getType()) {
                    case HUSK -> type == PotionEffectType.HUNGER;
                    case BEE, CAVE_SPIDER, PUFFERFISH -> type == PotionEffectType.POISON;
                    case ELDER_GUARDIAN, GUARDIAN -> type == PotionEffectType.MINING_FATIGUE;
                    case WITHER_SKELETON -> type == PotionEffectType.WITHER;
                    case SHULKER -> type == PotionEffectType.LEVITATION;
                    default -> false;
                };
                if (!expected || source.isDead()) return "cancel";
                input.position(input.position() + MobSnapshot.LENGTH);
            } catch (IllegalArgumentException malformed) {
                return "cancel";
            } finally {
                mob.release();
            }
        } else if (splash || cloud) {
            if (!give || LaunchEvents.current.get() != null || CloudEvents.current.get() != null) return "cancel";
            if (actor != null && (!host.ownsEntity(actor) || actor.getWorld() != player.getWorld())) actor = null;
            try {
                source = splash ? splashSource(host, player.getWorld(), actor, input)
                    : CloudEvents.active(host, actor, input, player.getWorld());
            } catch (IllegalArgumentException malformed) {
                return "cancel";
            }
            if (source == null) return "cancel";
        }
        if (input.remaining() < 6 || input.remaining() % 6 != 0 || input.remaining() > 6 * 257) return "cancel";
        var proposed = give ? layer(input, type, null) : null;
        if (give && (proposed == null || (!attack && proposed.getDuration() == 0))) return "cancel";
        PotionEffect old = null;
        while (input.hasRemaining()) {
            old = layer(input, type, old);
            if (old == null) return "cancel";
        }
        // EXPIRATION sees the post-decrement duration. A veto can leave
        // this zero-duration layer visible to subsequent commands too.
        if ((action == Action.ADDED) != (old == null)) return "cancel";

        var event = new EntityPotionEffectEvent(player, old, proposed, source, cause, action, !give || flags == 5);
        if (source instanceof org.bukkit.craftbukkit.entity.CraftAbstractArrow shot) ArrowEvents.current.set(shot);
        if (source instanceof Mob mob) MobSnapshot.current.set(mob);
        if (source instanceof SplashPotion shot) LaunchEvents.current.set(shot);
        if (source instanceof AreaEffectCloud area) CloudEvents.current.set(area);
        try {
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "override " + event.isOverride();
        } finally {
            if (source instanceof org.bukkit.craftbukkit.entity.CraftAbstractArrow) ArrowEvents.current.remove();
            if (source instanceof Mob) MobSnapshot.current.remove();
            if (source instanceof SplashPotion) LaunchEvents.current.remove();
            if (source instanceof AreaEffectCloud) CloudEvents.current.remove();
        }
    }

    // Projectile.getEffectSource falls back to the projectile itself when
    // its owner is absent. Only its captured identity and pose are exposed.
    private static Entity splashSource(LiveHost host, org.bukkit.World world, Player actor, ByteBuffer input) {
        if (input.remaining() < 80) return null;
        int id = input.getInt();
        var uuid = new UUID(input.getLong(), input.getLong());
        var pos = new Location(world, input.getDouble(), input.getDouble(), input.getDouble());
        var motion = new Vector(input.getDouble(), input.getDouble(), input.getDouble());
        pos.setYaw(input.getFloat());
        pos.setPitch(input.getFloat());
        int ticks = input.getInt();
        pos.checkFinite();
        motion.checkFinite();
        if (id <= 0 || ticks < 1 || !host.owns(world, pos.getBlockX() >> 4, pos.getBlockZ() >> 4)) return null;
        if (actor != null) return actor;
        return RustWorld.adapter(SplashPotion.class, (proxy, method, args) -> switch (method.getName()) {
            case "getEntityId" -> id;
            case "getType" -> EntityType.SPLASH_POTION;
            case "getUniqueId" -> uuid;
            case "getShooter" -> null;
            case "getTicksLived" -> ticks;
            case "isValid", "isInWorld" -> LaunchEvents.current.get() == proxy;
            case "getWorld" -> pos.getWorld();
            case "getX" -> pos.getX();
            case "getY" -> pos.getY();
            case "getZ" -> pos.getZ();
            case "getYaw" -> pos.getYaw();
            case "getPitch" -> pos.getPitch();
            case "getVelocity" -> motion.clone();
            case "getLocation" -> {
                if (args == null) yield pos.clone();
                var target = (Location) args[0];
                if (target == null) yield null;
                target.setWorld(pos.getWorld());
                target.setYaw(pos.getYaw());
                target.setPitch(pos.getPitch());
                yield target.set(pos.getX(), pos.getY(), pos.getZ());
            }
            default -> EntityAdapterDefaults.read(proxy, method, args);
        });
    }

    private static PotionEffect layer(ByteBuffer input, PotionEffectType type, PotionEffect hidden) {
        int duration = input.getInt(), amplifier = Byte.toUnsignedInt(input.get()), flags = input.get();
        if (duration < -1 || (flags & ~7) != 0 || (hidden != null && hidden.getAmplifier() >= amplifier)) return null;
        return new PotionEffect(type, duration, amplifier, (flags & 1) != 0, (flags & 2) != 0, (flags & 4) != 0, hidden);
    }
}
