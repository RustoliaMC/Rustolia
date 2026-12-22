import java.nio.ByteBuffer;
import java.util.UUID;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.entity.item.PrimedTnt;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.entity.CraftTNTPrimed;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.entity.Projectile;
import org.bukkit.event.block.TNTPrimeEvent;
import org.bukkit.event.block.TNTPrimeEvent.PrimeCause;
import org.bukkit.event.entity.ExplosionPrimeEvent;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

/** PrimedTnt is still present during its explosion. A player damage or
 * death receipt can outlive its originating entity and region. */
final class TntEvents {
    private static final int ACTOR = 89;
    static final int BLAST_HEADER = ACTOR + 30;
    static final ThreadLocal<Entity> current = new ThreadLocal<>();
    private record Snapshot(org.bukkit.craftbukkit.entity.CraftEntity entity, CraftPlayer owner, float radius, int fuse) {}

    static Entity portal(LiveHost host, World world, ByteBuffer input) {
        return read(host, world, input, true, true, false).entity();
    }

    private static Snapshot read(LiveHost host, World world, ByteBuffer input,
                                 boolean present, boolean portal, boolean igniting) {
        int id = input.getInt();
        var uuid = new UUID(input.getLong(), input.getLong());
        var at = new Location(world, input.getDouble(), input.getDouble(), input.getDouble());
        var velocity = new Vector(input.getDouble(), input.getDouble(), input.getDouble());
        at.setYaw(input.getFloat());
        at.setPitch(input.getFloat());
        int fuse = input.getInt();
        float radius = input.getFloat();
        int owner = portal ? -1 : input.getInt();
        int kind = portal ? 0 : input.get() & 255;
        if (kind > 1 || igniting && kind != 1) throw new IllegalArgumentException("Invalid TNT kind");
        int fire = portal ? input.get() & 255 : 0;
        var source = portal && input.remaining() == 16 ? new UUID(input.getLong(), input.getLong()) : null;
        if (portal && (fire > 1 || input.hasRemaining())) throw new IllegalArgumentException("Invalid TNT source");
        at.checkFinite();
        velocity.checkFinite();
        if (id <= 0 || !Float.isFinite(radius) || radius < 0 || current.get() != null
            || present && !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            throw new IllegalArgumentException("Invalid primed TNT snapshot");
        var player = owner <= 0 && source == null ? null : host.onlinePlayers().stream()
            .filter(p -> (source == null ? p.getEntityId() == owner : source.equals(p.getUniqueId()))
                && host.ownsEntity(p) && p.getWorld() == world)
            .filter(CraftPlayer.class::isInstance).map(CraftPlayer.class::cast).findFirst().orElse(null);
        org.bukkit.craftbukkit.entity.CraftEntity actor;
        net.minecraft.world.entity.Entity handle;
        if (kind == 1) {
            var minecart = mock(net.minecraft.world.entity.vehicle.minecart.MinecartTNT.class, withSettings().stubOnly());
            var cart = mock(org.bukkit.craftbukkit.entity.CraftMinecartTNT.class, EntityAdapterDefaults.mockSettings());
            actor = cart;
            handle = minecart;
            doAnswer(call -> EntityAdapterDefaults.eventPersistentData(host, cart)).when(cart).getPersistentDataContainer();
            // The proposed fuse is committed only after EntityIgniteEvent.
            int currentFuse = igniting ? -1 : fuse;
            doReturn(minecart).when(cart).getHandle();
            doReturn(currentFuse).when(minecart).getFuse();
            doReturn(currentFuse >= 0).when(minecart).isPrimed();
            doReturn(currentFuse).when(cart).getFuseTicks();
            doReturn(currentFuse >= 0).when(cart).isIgnited();
            doReturn(EntityType.TNT_MINECART).when(cart).getType();
            doReturn(4.0F).when(cart).getYield();
            doReturn(1.0F).when(cart).getExplosionSpeedFactor();
            doReturn(java.util.List.of()).when(cart).getPassengers();
            doReturn(true).when(cart).isEmpty();
        } else {
            var primed = mock(PrimedTnt.class, withSettings().stubOnly());
            var tnt = mock(CraftTNTPrimed.class, EntityAdapterDefaults.mockSettings());
            actor = tnt;
            handle = primed;
            doReturn(primed).when(tnt).getHandle();
            doReturn(fuse).when(primed).getFuse();
            if (player != null) {
                var shooter = player.getHandle();
                doReturn(shooter).when(primed).getOwner();
            }
            doReturn(EntityType.TNT).when(tnt).getType();
            doReturn(player).when(tnt).getSource();
            doReturn(fuse).when(tnt).getFuseTicks();
            doReturn(radius).when(tnt).getYield();
            doReturn(fire == 1).when(tnt).isIncendiary();
            doAnswer(call -> Blocks.TNT.defaultBlockState().asBlockData()).when(tnt).getBlockData();
        }
        doReturn(actor).when(handle).getBukkitEntity();
        doReturn(id).when(handle).getId();
        doReturn(uuid).when(handle).getUUID();
        doReturn(new Vec3(at.getX(), at.getY(), at.getZ())).when(handle).position();
        doReturn(id).when(actor).getEntityId();
        doReturn(uuid).when(actor).getUniqueId();
        doReturn(world).when(actor).getWorld();
        doAnswer(call -> at.getChunk()).when(actor).getChunk();
        doReturn(org.bukkit.Bukkit.getServer()).when(actor).getServer();
        doReturn(1).when(actor).getTicksLived();
        doReturn(kind == 1 ? EntityType.TNT_MINECART.name() : EntityType.TNT.name()).when(actor).getName();
        doAnswer(call -> at.clone()).when(actor).getLocation();
        doAnswer(call -> velocity.clone()).when(actor).getVelocity();
        doReturn(at.getX()).when(actor).getX();
        doReturn(at.getY()).when(actor).getY();
        doReturn(at.getZ()).when(actor).getZ();
        doReturn(at.getYaw()).when(actor).getYaw();
        doReturn(at.getPitch()).when(actor).getPitch();
        doAnswer(call -> present && (current.get() == actor || PlateEvents.current.get() == actor)).when(actor).isValid();
        doAnswer(call -> present && (current.get() == actor || PlateEvents.current.get() == actor)).when(actor).isInWorld();
        doReturn(!present).when(actor).isDead();
        return new Snapshot(actor, player, radius, fuse);
    }

    static DamageSource source(LiveHost host, World world, RegistryFriendlyByteBuf input) {
        if (input.readableBytes() < ACTOR + 1 || current.get() != null) return null;
        int attributed = input.readUnsignedByte();
        if (attributed > 1) return null;
        var shot = read(host, world, input.readSlice(ACTOR).nioBuffer(), false, false, false);
        var owner = attributed == 1 && shot.owner() != null ? shot.owner().getHandle() : null;
        return new DamageSource(LifeEvents.source(attributed == 1 ? "player_explosion" : "explosion").typeHolder(),
            shot.entity().getHandle(), owner);
    }

    private static String prime(LiveHost host, Block target, PrimeCause cause, Entity actor, Block source) {
        if (target == null || target.getType() != Material.TNT) return "cancel";
        var event = new TNTPrimeEvent(target, cause, actor, source);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "allow";
    }

    static String projectile(LiveHost host, Projectile projectile, ByteBuffer input) {
        if (input.remaining() != 12 || projectile.getWorld() != LiveHost.captured(host).world) return "cancel";
        var target = ExplosionEvents.cell(host, projectile.getWorld(), input);
        return prime(host, target, PrimeCause.PROJECTILE, projectile, null);
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (length < 13 || length > BLAST_HEADER + ExplosionEvents.MAX_ENTITY_BLOCKS * 12 || current.get() != null
            || MobSnapshot.current.get() != null || CrystalEvents.current.get() != null
            || FireballEvents.current.get() != null) return "cancel";
        var level = LiveHost.captured(host);
        var world = level.world;
        var input = ByteBuffer.wrap(data, 0, length);
        int action = input.get() & 255;
        if ((action < 2) != (player != null) || player != null && player.getWorld() != world) return "cancel";
        try {
            if (action == 9) {
                if (length < BLAST_HEADER || (length - BLAST_HEADER) % 12 != 0) return "cancel";
                var actor = read(host, world, input, true, false, false).entity();
                var center = new Location(world, input.getDouble(), input.getDouble(), input.getDouble());
                center.checkFinite();
                int decay = input.get() & 255;
                float chance = input.getFloat();
                if (decay > 1 || !(chance >= 0 && chance <= 1)) return "cancel";
                current.set(actor);
                return ExplosionEvents.targets(host, level, input, decay != 0, null, null, actor, chance, center);
            }
            var target = ExplosionEvents.cell(host, world, input);
            if (target == null) return "cancel";
            if (action == 13) {
                if (input.hasRemaining()) return "cancel";
                var event = new com.destroystokyo.paper.event.block.TNTPrimeEvent(target,
                    com.destroystokyo.paper.event.block.TNTPrimeEvent.PrimeReason.FIRE, null);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            PrimeCause reason = PrimeCause.EXPLOSION;
            Entity actor = null;
            Block source = null;
            switch (action) {
                case 0, 1 -> {
                    reason = action == 0 ? PrimeCause.PLAYER : PrimeCause.BLOCK_BREAK;
                    actor = player;
                }
                case 2 -> reason = PrimeCause.REDSTONE;
                case 3, 4, 10 -> {
                    if (input.remaining() != 12) return "cancel";
                    reason = switch (action) {
                        case 3 -> PrimeCause.FIRE;
                        case 10 -> PrimeCause.DISPENSER;
                        default -> PrimeCause.EXPLOSION;
                    };
                    source = ExplosionEvents.cell(host, world, input);
                    if (source == null) return "cancel";
                }
                case 5, 8, 11 -> {
                    if (input.remaining() != ACTOR) return "cancel";
                    var sourceTnt = read(host, world, input, true, false, action == 11);
                    var tnt = sourceTnt.entity();
                    current.set(tnt);
                    if (action == 11) {
                        var event = new io.papermc.paper.event.entity.EntityIgniteEvent(tnt, sourceTnt.fuse());
                        host.manager.callEvent(event);
                        return event.isCancelled() ? "cancel" : event.getFuseTime() + " false";
                    }
                    if (action == 8) {
                        var event = new ExplosionPrimeEvent(tnt, sourceTnt.radius(), ((org.bukkit.entity.Explosive) tnt).isIncendiary());
                        host.manager.callEvent(event);
                        return event.isCancelled() ? "cancel" : event.getRadius() + " " + event.getFire();
                    }
                    actor = tnt;
                }
                case 6 -> {
                    if (input.remaining() != CreeperEvents.ACTOR) return "cancel";
                    var creeper = CreeperEvents.read(host, world, input, true);
                    MobSnapshot.current.set(creeper);
                    actor = creeper;
                }
                case 7 -> {
                    if (input.remaining() != CrystalEvents.LENGTH) return "cancel";
                    var crystal = CrystalEvents.read(host, world, input, false, true);
                    CrystalEvents.current.set(crystal);
                    actor = crystal;
                }
                case 12 -> {
                    var buffer = new RegistryFriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(input),
                        org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
                    try {
                        var cause = FireballEvents.sourceIn(host, world, buffer);
                        if (buffer.isReadable() || cause.getDirectEntity() == null) return "cancel";
                        actor = cause.getDirectEntity().getBukkitEntity();
                        if (actor instanceof org.bukkit.entity.Fireball fireball) FireballEvents.current.set(fireball);
                        else if (!(actor instanceof org.bukkit.entity.Wither)) return "cancel";
                        input.position(input.limit());
                    } finally {
                        buffer.release();
                    }
                }
                default -> { return "cancel"; }
            }
            return input.hasRemaining() ? "cancel" : prime(host, target, reason, actor, source);
        } finally {
            current.remove();
            MobSnapshot.current.remove();
            CrystalEvents.current.remove();
            FireballEvents.current.remove();
        }
    }
}
