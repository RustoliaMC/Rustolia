import io.netty.buffer.Unpooled;
import java.util.UUID;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.entity.monster.Blaze;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftBlaze;
import org.bukkit.craftbukkit.entity.CraftBreeze;
import org.bukkit.craftbukkit.entity.CraftBreezeWindCharge;
import org.bukkit.craftbukkit.entity.CraftFireball;
import org.bukkit.craftbukkit.entity.CraftLivingEntity;
import org.bukkit.craftbukkit.entity.CraftGhast;
import org.bukkit.craftbukkit.entity.CraftLargeFireball;
import org.bukkit.craftbukkit.entity.CraftSizedFireball;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.entity.CraftWindCharge;
import org.bukkit.craftbukkit.entity.CraftSmallFireball;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.entity.Fireball;
import org.bukkit.event.entity.EntityCombustByEntityEvent;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

/** Blaze shots and wind charges keep the original shooter UUID. The owner entity is only
 * exposed when its live snapshot was collected by the same region. */
final class FireballEvents {
    static final ThreadLocal<Fireball> current = new ThreadLocal<>();

    private static CraftLivingEntity owner(LiveHost host, World world, RegistryFriendlyByteBuf input,
                                            int id, UUID uuid, boolean breeze, boolean large, boolean wither) {
        var mob = MobSnapshot.read(host, id, input, 0, null, null, world);
        if (mob.getType() != (wither ? EntityType.WITHER : breeze ? EntityType.BREEZE : large ? EntityType.GHAST : EntityType.BLAZE)
            || !mob.getUniqueId().equals(uuid))
            throw new IllegalArgumentException("Invalid fireball owner");
        net.minecraft.world.entity.LivingEntity handle = wither
            ? mock(net.minecraft.world.entity.boss.wither.WitherBoss.class, withSettings().stubOnly()) : breeze
            ? mock(net.minecraft.world.entity.monster.breeze.Breeze.class, withSettings().stubOnly())
            : large ? mock(net.minecraft.world.entity.monster.Ghast.class, withSettings().stubOnly())
            : mock(Blaze.class, withSettings().stubOnly());
        CraftLivingEntity actor = wither
            ? mock(org.bukkit.craftbukkit.entity.CraftWither.class, EntityAdapterDefaults.mockSettings())
            : breeze ? mock(CraftBreeze.class, EntityAdapterDefaults.mockSettings())
            : large ? mock(CraftGhast.class, EntityAdapterDefaults.mockSettings())
            : mock(CraftBlaze.class, EntityAdapterDefaults.mockSettings());
        doReturn(actor).when(handle).getBukkitEntity();
        doReturn(id).when(handle).getId();
        doReturn(uuid).when(handle).getUUID();
        doReturn(handle).when(actor).getHandle();
        doReturn(id).when(actor).getEntityId();
        doReturn(uuid).when(actor).getUniqueId();
        doAnswer(call -> mob.getPersistentDataContainer()).when(actor).getPersistentDataContainer();
        doReturn(world).when(actor).getWorld();
        doReturn(mob.getType()).when(actor).getType();
        doAnswer(call -> mob.getLocation()).when(actor).getLocation();
        doAnswer(call -> mob.getVelocity()).when(actor).getVelocity();
        doReturn(mob.getHealth()).when(actor).getHealth();
        doReturn(mob.isDead()).when(actor).isDead();
        doAnswer(call -> {
            var active = breeze ? LaunchEvents.current.get() : current.get();
            return active != null && active.getShooter() == actor || wither && MobSnapshot.current.get() == actor;
        }).when(actor).isInWorld();
        doAnswer(call -> actor.isInWorld() && !actor.isDead()).when(actor).isValid();
        doReturn(mob.getX()).when(actor).getX();
        doReturn(mob.getY()).when(actor).getY();
        doReturn(mob.getZ()).when(actor).getZ();
        doReturn(mob.getYaw()).when(actor).getYaw();
        doReturn(mob.getPitch()).when(actor).getPitch();
        return actor;
    }

    private static CraftFireball read(LiveHost host, World world, RegistryFriendlyByteBuf input,
                                      boolean placed, boolean wind) {
        return read(host, world, input, placed, wind, new LaunchEvents.Edits(new Vector()));
    }

    private static CraftFireball read(LiveHost host, World world, RegistryFriendlyByteBuf input,
                                      boolean placed, boolean wind, LaunchEvents.Edits edits) {
        int id = input.readInt();
        var uuid = input.readUUID();
        var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
        var motion = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
        at.setYaw(input.readFloat());
        at.setPitch(input.readFloat());
        at.checkFinite();
        motion.checkFinite();
        int shooterId = input.readInt();
        var shooter = input.readUUID();
        int flags = input.readUnsignedByte(), encodedTicks = input.readInt();
        int ticks = encodedTicks < 0 ? ~encodedTicks : encodedTicks;
        Float editedYield = encodedTicks < 0 ? input.readFloat() : null;
        boolean large = (flags & 8) != 0;
        boolean skull = (flags & 32) != 0;
        boolean spawn = (flags & 128) != 0;
        if (id <= 0 || (id == shooterId) != spawn || current.get() != null || ticks < 0
            || spawn && ((flags & 4) == 0 || skull || !uuid.equals(shooter))
            || (skull || spawn) && !large || !skull && (flags & 64) != 0
            || wind && large || !large && (flags & 16) != 0
            || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            throw new IllegalArgumentException("Invalid fireball");
        float power = large ? input.readByte() : 1.0F;
        edits.motion.copy(motion);
        edits.radius = editedYield == null ? power : editedYield;
        edits.incendiary = wind || (flags & 1) != 0;
        boolean breeze = wind && (flags & 1) != 0;
        if (wind && !breeze && (flags & 4) != 0) throw new IllegalArgumentException("Invalid wind shooter");
        CraftLivingEntity owner;
        if ((flags & 4) != 0) {
            owner = owner(host, world, input, shooterId, shooter, breeze, large, skull || spawn);
        } else if ((wind || large) && shooterId > 0) {
            owner = host.onlinePlayers().stream().filter(p -> p.getEntityId() == shooterId
                && p.getUniqueId().equals(shooter) && host.ownsEntity(p) && p.getWorld() == world)
                .filter(CraftPlayer.class::isInstance).map(CraftPlayer.class::cast).findFirst().orElse(null);
        } else owner = null;
        net.minecraft.world.entity.projectile.hurtingprojectile.AbstractHurtingProjectile handle;
        CraftFireball shot;
        if (breeze) {
            handle = mock(net.minecraft.world.entity.projectile.hurtingprojectile.windcharge.BreezeWindCharge.class, withSettings().stubOnly());
            shot = mock(CraftBreezeWindCharge.class, edits.settings());
        } else if (wind) {
            handle = mock(net.minecraft.world.entity.projectile.hurtingprojectile.windcharge.WindCharge.class, withSettings().stubOnly());
            shot = mock(CraftWindCharge.class, edits.settings());
        } else if (skull || spawn) {
            var skullHandle = mock(net.minecraft.world.entity.projectile.hurtingprojectile.WitherSkull.class, withSettings().stubOnly());
            var skullShot = mock(org.bukkit.craftbukkit.entity.CraftWitherSkull.class, edits.settings());
            doReturn((flags & 64) != 0).when(skullHandle).isDangerous();
            doReturn((flags & 64) != 0).when(skullShot).isCharged();
            handle = skullHandle;
            shot = skullShot;
        } else if (large) {
            handle = mock(net.minecraft.world.entity.projectile.hurtingprojectile.LargeFireball.class, withSettings().stubOnly());
            shot = mock(CraftLargeFireball.class, edits.settings());
        } else {
            handle = mock(net.minecraft.world.entity.projectile.hurtingprojectile.SmallFireball.class, withSettings().stubOnly());
            shot = mock(CraftSmallFireball.class, edits.settings());
        }
        doReturn(shot).when(handle).getBukkitEntity();
        doReturn(id).when(handle).getId();
        doReturn(uuid).when(handle).getUUID();
        doAnswer(call -> owner == null ? null : owner.getHandle()).when(handle).getOwner();
        doReturn(new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ())).when(handle).position();
        doReturn(handle).when(shot).getHandle();
        doReturn(id).when(shot).getEntityId();
        doReturn(uuid).when(shot).getUniqueId();
        doReturn(breeze ? EntityType.BREEZE_WIND_CHARGE
            : wind ? EntityType.WIND_CHARGE : skull || spawn ? EntityType.WITHER_SKULL
            : large ? EntityType.FIREBALL : EntityType.SMALL_FIREBALL).when(shot).getType();
        doReturn(world).when(shot).getWorld();
        doAnswer(call -> at.clone()).when(shot).getLocation();
        doReturn(at.getX()).when(shot).getX();
        doReturn(at.getY()).when(shot).getY();
        doReturn(at.getZ()).when(shot).getZ();
        doReturn(at.getYaw()).when(shot).getYaw();
        doReturn(at.getPitch()).when(shot).getPitch();
        doReturn(ticks).when(shot).getTicksLived();
        doReturn((flags & 2) != 0).when(shot).hasLeftShooter();
        doReturn(placed).when(shot).hasBeenShot();
        if (shot instanceof CraftSizedFireball fire) {
            doAnswer(call -> org.bukkit.inventory.ItemStack.of(Material.FIRE_CHARGE)).when(fire).getDisplayItem();
        }
        doReturn(LaunchEvents.ownerId(shooter)).when(shot).getOwnerUniqueId();
        doReturn(owner).when(shot).getShooter();
        doAnswer(call -> placed && (wind ? LaunchEvents.current.get() : current.get()) == shot).when(shot).isValid();
        doAnswer(call -> placed && (wind ? LaunchEvents.current.get() : current.get()) == shot).when(shot).isInWorld();
        return shot;
    }

    static String deflect(LiveHost host, Player player, byte[] data, int length) {
        if (current.get() != null || LaunchEvents.current.get() != null || !(player instanceof CraftPlayer attacker)
            || !host.ownsEntity(player)) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            // Flags follow id, uuid, pose, shooter id and shooter UUID.
            boolean large = (input.getUnsignedByte(96) & 8) != 0;
            var shot = read(host, player.getWorld(), input, true, !large);
            float cooled = input.readFloat(), magic = input.readFloat();
            if (input.isReadable() || !(cooled >= 0 && cooled <= 1) || !Float.isFinite(magic)) return "cancel";
            if (large) current.set(shot);
            else LaunchEvents.current.set(shot);
            var pre = AttackEvents.attack(host, player, shot, cooled);
            if (pre.equals("cancel")) return "cancel";
            // Player.attack passes only the enchantment contribution, even when zero.
            var source = LifeEvents.source("player_attack", attacker);
            boolean veto = org.bukkit.craftbukkit.event.CraftEventFactory
                .handleNonLivingEntityDamageEvent(shot.getHandle(), source, magic, false);
            return "wind " + ((pre.equals("allow") ? 1 : 0) | (veto ? 0 : 2));
        } finally {
            LaunchEvents.current.remove();
            current.remove();
            input.release();
        }
    }

    static DamageSource wind(LiveHost host, Player victim, RegistryFriendlyByteBuf input) {
        return host.ownsEntity(victim) ? windIn(host, victim.getWorld(), input) : null;
    }

    static DamageSource windIn(LiveHost host, World world, RegistryFriendlyByteBuf input) {
        if (LaunchEvents.current.get() != null) return null;
        var shot = read(host, world, input, true, true);
        var owner = shot.getShooter() instanceof CraftLivingEntity living ? living.getHandle() : null;
        return new DamageSource(LifeEvents.source("wind_charge").typeHolder(), shot.getHandle(), owner);
    }

    static DamageSource source(LiveHost host, Player victim, RegistryFriendlyByteBuf input) {
        return host.ownsEntity(victim) ? sourceIn(host, victim.getWorld(), input) : null;
    }

    static DamageSource sourceIn(LiveHost host, World world, RegistryFriendlyByteBuf input) {
        boolean blast = (input.getUnsignedByte(input.readerIndex() + 96) & 16) != 0;
        var shot = read(host, world, input, true, false);
        if (shot.getShooter() instanceof CraftLivingEntity owner) {
            boolean spawn = shot.getEntityId() == owner.getEntityId();
            String type = blast ? "player_explosion" : shot instanceof org.bukkit.entity.WitherSkull ? "wither_skull" : "fireball";
            return new DamageSource(LifeEvents.source(type).typeHolder(),
                spawn ? owner.getHandle() : shot.getHandle(), owner.getHandle());
        }
        if (!blast && shot instanceof org.bukkit.entity.WitherSkull)
            return new DamageSource(LifeEvents.source("magic").typeHolder()).eventEntityDamager(shot.getHandle());
        if (blast) return new DamageSource(LifeEvents.source("explosion").typeHolder(), shot.getHandle(), null);
        return new DamageSource(LifeEvents.source("unattributed_fireball").typeHolder(), shot.getHandle());
    }

    static boolean matches(DamageSource source, String cause) {
        return source != null && source.typeHolder().equals(LifeEvents.source(cause).typeHolder());
    }

    static String dispatch(LiveHost host, Player player, int action, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var world = player == null ? LiveHost.captured(host).world : player.getWorld();
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            var edits = new LaunchEvents.Edits(new Vector());
            var shot = read(host, world, input, action != 112, false, edits);
            current.set(shot);
            if (action == 231) {
                if (!(shot instanceof CraftLargeFireball || shot instanceof org.bukkit.entity.WitherSkull)) return "cancel";
                org.bukkit.entity.Entity source = shot.getShooter() instanceof org.bukkit.entity.Wither boss
                    && boss.getEntityId() == shot.getEntityId() ? boss : shot;
                if (!input.isReadable()) {
                    var event = new org.bukkit.event.entity.ExplosionPrimeEvent(
                        source, shot.getYield(), shot.isIncendiary());
                    host.manager.callEvent(event);
                    return event.isCancelled() ? "cancel" : "prime " + event.getRadius() + " " + event.getFire();
                }
                int decay = input.readUnsignedByte();
                float chance = input.readFloat();
                if (decay > 1 || !(chance >= 0 && chance <= 1)) return "cancel";
                return ExplosionEvents.targets(host, LiveHost.captured(host), input.nioBuffer(),
                    decay != 0, null, null, source, chance, shot.getLocation());
            }
            if (action == 170) return EnvironmentEvents.change(host, shot, input.nioBuffer());
            if (action == 192) return PortalEvents.projectile(host, shot, input.nioBuffer());
            if (action == 199) return DecorationEvents.projectile(host, shot, input);
            if (action == 205) return TntEvents.projectile(host, shot, input.nioBuffer());
            if (action == 226) return FireEvents.projectile(host, shot, input.nioBuffer());
            if (action == 113 || action == 114)
                return SplashEvents.dispatch(host, shot, input, action == 113 ? 63 : 69, 0);
            if (action == 115) {
                int x = input.readInt(), y = input.readInt(), z = input.readInt();
                if (input.isReadable() || !shot.isIncendiary() || !host.owns(world, x >> 4, z >> 4)
                    || y < world.getMinHeight() || y >= world.getMaxHeight()) return "cancel";
                var block = world.getBlockAt(x, y, z);
                if (!block.getType().isAir()) return "cancel";
                return FireEvents.ignite(host, block, shot);
            }
            if (input.isReadable()) return "cancel";
            if (action == 116) {
                if (player == null || !host.ownsEntity(player)) return "cancel";
                var event = new EntityCombustByEntityEvent(shot, player, 5.0F);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "combust " + event.getDuration();
            }
            if (action != 112) return "cancel";
            var event = new ProjectileLaunchEvent(shot);
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            return edits.reply("allow");
        } finally {
            current.remove();
            input.release();
        }
    }
}
