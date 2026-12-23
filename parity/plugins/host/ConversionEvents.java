import com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent;
import io.netty.buffer.Unpooled;
import java.util.List;
import java.util.logging.Level;
import net.minecraft.network.FriendlyByteBuf;
import org.bukkit.Bukkit;
import org.bukkit.World;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Mob;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason;
import org.bukkit.event.entity.EntityTransformEvent;

final class ConversionEvents {
    static final int LENGTH = 2 * (Integer.BYTES + MobSnapshot.LENGTH);
    static final ThreadLocal<Mob> candidate = new ThreadLocal<>();

    static String spell(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            var spell = switch (input.readUnsignedByte()) {
                case 1 -> org.bukkit.entity.Spellcaster.Spell.SUMMON_VEX;
                case 2 -> org.bukkit.entity.Spellcaster.Spell.FANGS;
                case 3 -> org.bukkit.entity.Spellcaster.Spell.WOLOLO;
                default -> throw new IllegalArgumentException("Unknown evoker spell");
            };
            var mob = MobSnapshot.animal(host, input, method -> switch (method) {
                case "getSpell" -> spell;
                case "getCurrentSpell" -> org.bukkit.entity.Evoker.Spell.values()[spell.ordinal()];
                default -> throw new UnsupportedOperationException(method);
            });
            if (!(mob instanceof org.bukkit.entity.Evoker caster) || input.isReadable() || mob.isDead()) return "cancel";
            MobSnapshot.current.set(caster);
            var event = new org.bukkit.event.entity.EntitySpellCastEvent(caster, spell);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String defense(LiveHost host, byte[] data, int length) {
        var world = LiveHost.captured(host).world;
        var input = java.nio.ByteBuffer.wrap(data, 0, length);
        int x = input.getInt(), y = input.getInt(), z = input.getInt();
        int warden = input.hasRemaining() ? input.get() : 0;
        if (warden < 0 || warden > 2 || !host.owns(world, x >> 4, z >> 4)) return "abort";
        // SpawnUtil passes the original search center, before mob creation.
        var event = new PreCreatureSpawnEvent(
            new org.bukkit.Location(world, x, y, z),
            warden == 2 ? EntityType.CREAKING : warden == 1 ? EntityType.WARDEN : EntityType.IRON_GOLEM,
            warden == 2 ? SpawnReason.DEFAULT : warden == 1 ? SpawnReason.NATURAL : SpawnReason.VILLAGE_DEFENSE);
        host.manager.callEvent(event);
        return !event.isCancelled() ? "allow" : event.shouldAbortSpawn() ? "abort" : "cancel";
    }

    private static boolean naturalPopulation(EntityType type) {
        return switch (type) {
            case PHANTOM, WARDEN, WANDERING_TRADER, TRADER_LLAMA -> false;
            default -> true;
        };
    }

    static String spawn(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            var reason = switch (input.readUnsignedByte()) {
                case 16 -> SpawnReason.RAID;
                case 17 -> SpawnReason.BUCKET;
                case 18 -> SpawnReason.DUPLICATION;
                case 25 -> SpawnReason.REHYDRATION;
                case 19 -> SpawnReason.EGG;
                case 20 -> SpawnReason.SPAWNER_EGG;
                case 21 -> SpawnReason.SHOULDER_ENTITY;
                case 22 -> SpawnReason.DISPENSE_EGG;
                case 23 -> SpawnReason.REINFORCEMENTS;
                case 24 -> SpawnReason.BUILD_SNOWMAN;
                case 0 -> SpawnReason.SILVERFISH_BLOCK;
                case 1 -> SpawnReason.SPAWNER;
                case 2 -> SpawnReason.NATURAL;
                case 3 -> SpawnReason.ENDER_PEARL;
                case 4 -> SpawnReason.LIGHTNING;
                case 5 -> SpawnReason.NETHER_PORTAL;
                case 6 -> SpawnReason.MOUNT;
                case 7 -> SpawnReason.BREEDING;
                case 8 -> SpawnReason.BEEHIVE;
                case 9 -> SpawnReason.DEFAULT;
                case 26 -> SpawnReason.TRAP;
                case 27 -> SpawnReason.JOCKEY;
                case 28 -> SpawnReason.BUILD_WITHER;
                case 29 -> SpawnReason.BUILD_COPPERGOLEM;
                case 30 -> SpawnReason.REANIMATE;
                case 10 -> SpawnReason.BUILD_IRONGOLEM;
                case 11 -> SpawnReason.VILLAGE_DEFENSE;
                case 12 -> SpawnReason.TRIAL_SPAWNER;
                case 13 -> SpawnReason.SPELL;
                case 14 -> SpawnReason.PATROL;
                case 15 -> SpawnReason.VILLAGE_INVASION;
                default -> throw new IllegalArgumentException("Unknown creature spawn reason");
            };
            var mob = reason == SpawnReason.BUILD_IRONGOLEM || reason == SpawnReason.VILLAGE_DEFENSE
                ? MobSnapshot.golem(host, input, reason == SpawnReason.BUILD_IRONGOLEM, true)
                : reason == SpawnReason.BUILD_SNOWMAN ? MobSnapshot.snowman(host, input)
                : reason == SpawnReason.BUILD_WITHER ? MobSnapshot.wither(host, input)
                : reason == SpawnReason.BUILD_COPPERGOLEM || reason == SpawnReason.REANIMATE
                    ? MobSnapshot.copper(host, input, reason)
                : MobSnapshot.read(host, input.readInt(), input, 0, reason, null, LiveHost.captured(host).world);
            if (input.isReadable() || mob.isDead()
                || reason == SpawnReason.DUPLICATION && mob.getType() != EntityType.ALLAY
                || reason == SpawnReason.REHYDRATION && mob.getType() != EntityType.HAPPY_GHAST
                || reason == SpawnReason.BUCKET && !(mob instanceof org.bukkit.entity.Fish)
                    && !(mob instanceof org.bukkit.entity.Axolotl)
                || reason == SpawnReason.NETHER_PORTAL && mob.getType() != EntityType.ZOMBIFIED_PIGLIN
                || reason == SpawnReason.SILVERFISH_BLOCK && mob.getType() != EntityType.SILVERFISH
                || reason == SpawnReason.ENDER_PEARL && mob.getType() != EntityType.ENDERMITE) return "cancel";
            MobSnapshot.current.set(mob);
            // The native natural-spawn callback runs before publication. Dedicated
            // phantom, shrieker and wandering trader paths share the NATURAL reason.
            if (reason == SpawnReason.NATURAL && naturalPopulation(mob.getType())
                    && PaperExtraEvents.listening(PreCreatureSpawnEvent.getHandlerList())
                    && !new PreCreatureSpawnEvent(mob.getLocation(), mob.getType(), reason).callEvent()) {
                return "cancel";
            }
            var event = new CreatureSpawnEvent(mob, reason);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } catch (RuntimeException error) {
            Bukkit.getLogger().log(Level.WARNING, "Could not dispatch creature spawn event", error);
            return "cancel";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String duplicate(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null || candidate.get() != null) return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            var parent = MobSnapshot.shulker(host, input, null);
            var child = MobSnapshot.shulker(host, input, SpawnReason.BREEDING);
            if (input.isReadable() || parent.isDead() || child.isDead()
                || parent.getEntityId() == child.getEntityId() || parent.getUniqueId().equals(child.getUniqueId()))
                return "cancel";
            MobSnapshot.current.set(parent);
            candidate.set(child);
            var duplicate = new io.papermc.paper.event.entity.ShulkerDuplicateEvent(child, parent);
            host.manager.callEvent(duplicate);
            if (duplicate.isCancelled()) return "cancel";
            var spawn = new CreatureSpawnEvent(child, SpawnReason.BREEDING);
            host.manager.callEvent(spawn);
            return spawn.isCancelled() ? "cancel" : "allow";
        } finally {
            candidate.remove();
            MobSnapshot.current.remove();
            input.release();
        }
    }

    private record Conversion(EntityType target, SpawnReason spawnReason, EntityTransformEvent.TransformReason reason) {}

    static String dispatch(LiveHost host, byte[] data, int length, boolean spawn) {
        try {
            return dispatch(host, data, length, spawn, LiveHost.captured(host).world);
        } catch (RuntimeException error) {
            Bukkit.getLogger().log(Level.WARNING, "Could not dispatch entity conversion event", error);
            return "cancel";
        }
    }

    static String dispatch(LiveHost host, byte[] data, int length, boolean spawn, World world) {
        if (length != LENGTH || data.length < length || MobSnapshot.current.get() != null
            || candidate.get() != null) return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            var original = MobSnapshot.read(host, input.readInt(), input, 0, null, null, world);
            var pair = switch (original.getType()) {
                case PIGLIN, PIGLIN_BRUTE -> new Conversion(EntityType.ZOMBIFIED_PIGLIN, SpawnReason.PIGLIN_ZOMBIFIED,
                    EntityTransformEvent.TransformReason.PIGLIN_ZOMBIFIED);
                case HOGLIN -> new Conversion(EntityType.ZOGLIN, SpawnReason.PIGLIN_ZOMBIFIED,
                    EntityTransformEvent.TransformReason.PIGLIN_ZOMBIFIED);
                case TADPOLE -> new Conversion(EntityType.FROG, SpawnReason.METAMORPHOSIS,
                    EntityTransformEvent.TransformReason.METAMORPHOSIS);
                case SKELETON -> new Conversion(EntityType.STRAY, SpawnReason.FROZEN, EntityTransformEvent.TransformReason.FROZEN);
                case HUSK -> new Conversion(EntityType.ZOMBIE, SpawnReason.DROWNED, EntityTransformEvent.TransformReason.DROWNED);
                case ZOMBIE -> new Conversion(EntityType.DROWNED, SpawnReason.DROWNED, EntityTransformEvent.TransformReason.DROWNED);
                case VILLAGER -> {
                    int id = input.getInt(input.readerIndex() + Integer.BYTES + 16);
                    var type = net.minecraft.core.registries.BuiltInRegistries.ENTITY_TYPE.get(id).orElse(null);
                    if (type != null && type.value() == net.minecraft.world.entity.EntityTypes.WITCH) {
                        yield new Conversion(EntityType.WITCH, SpawnReason.LIGHTNING,
                            EntityTransformEvent.TransformReason.LIGHTNING);
                    }
                    yield new Conversion(EntityType.ZOMBIE_VILLAGER, SpawnReason.INFECTION,
                        EntityTransformEvent.TransformReason.INFECTION);
                }
                case ZOMBIE_VILLAGER -> new Conversion(EntityType.VILLAGER, SpawnReason.CURED, EntityTransformEvent.TransformReason.CURED);
                default -> null;
            };
            if (pair == null) return "cancel";
            var reason = pair.spawnReason();
            var converted = MobSnapshot.read(host, input.readInt(), input, 0, spawn ? reason : null, null, world);
            if (input.isReadable() || converted.getType() != pair.target()
                || (original.isDead() && reason != SpawnReason.INFECTION) || converted.isDead() || original.getEntityId() == converted.getEntityId()
                || original.getUniqueId().equals(converted.getUniqueId()) || !original.getLocation().equals(converted.getLocation())
                || !original.getVelocity().equals(converted.getVelocity())) return "cancel";
            if (spawn) {
                MobSnapshot.current.set(converted);
                var event = new CreatureSpawnEvent(converted, reason);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            MobSnapshot.current.set(original);
            candidate.set(converted);
            var event = new EntityTransformEvent(original, List.of(converted), pair.reason());
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } catch (IndexOutOfBoundsException | IllegalArgumentException malformed) {
            return "cancel";
        } finally {
            candidate.remove();
            MobSnapshot.current.remove();
            input.release();
        }
    }
}

