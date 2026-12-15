import io.netty.buffer.Unpooled;
import java.nio.ByteBuffer;
import net.minecraft.network.FriendlyByteBuf;
import org.bukkit.entity.Player;
import org.bukkit.event.block.BlockIgniteEvent;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.event.entity.EntityCombustByEntityEvent;
import org.bukkit.event.weather.LightningStrikeEvent;
import java.util.UUID;
import net.minecraft.world.entity.LightningBolt;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.craftbukkit.entity.CraftLightningStrike;
import org.bukkit.entity.EntityType;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

final class LightningEvents {
    static final int LENGTH = 76;
    static final ThreadLocal<CraftLightningStrike> current = new ThreadLocal<>();

    static boolean validLength(int action, int length) {
        if (action == 134) return length > LENGTH + 72 && length <= HopperEvents.MAX_BYTES;
        return length - LENGTH == switch (action) {
            case 124 -> 1;
            case 125 -> Integer.BYTES + MobSnapshot.LENGTH;
            case 126 -> 2 * (Integer.BYTES + MobSnapshot.LENGTH);
            case 127 -> 12;
            case 128 -> EnvironmentEvents.CHANGE_LENGTH;
            case 129 -> 0;
            default -> throw new IllegalArgumentException("Unknown lightning event");
        };
    }

    static String trap(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            int ticks = input.readInt();
            var actor = MobSnapshot.animal(host, input, name -> switch (name) {
                case "isTrapped", "isTrap", "isAdult" -> true;
                case "getTrapTime" -> ticks;
                case "isBaby", "isTamed" -> false;
                case "getOwner", "getOwnerUniqueId" -> null;
                default -> throw new UnsupportedOperationException(name);
            });
            if (!(actor instanceof org.bukkit.entity.SkeletonHorse horse) || horse.isDead()) return "cancel";
            var players = new java.util.ArrayList<org.bukkit.entity.HumanEntity>();
            while (input.isReadable()) {
                int id = input.readInt();
                var player = host.onlinePlayers().stream().filter(p -> p.getEntityId() == id
                    && p.getWorld() == horse.getWorld() && host.ownsEntity(p)).findFirst().orElse(null);
                if (player == null) return "cancel";
                players.add(player);
            }
            MobSnapshot.current.set(horse);
            var event = new com.destroystokyo.paper.event.entity.SkeletonHorseTrapEvent(horse, players);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    private static String combust(LiveHost host, CraftLightningStrike bolt, org.bukkit.entity.Entity victim) {
        var event = new EntityCombustByEntityEvent(bolt, victim, 8.0F);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "combust " + event.getDuration();
    }

    @SuppressWarnings("deprecation")
    static String dispatch(LiveHost host, Player player, int action, byte[] data, int length) {
        if (current.get() != null || MobSnapshot.current.get() != null || ConversionEvents.candidate.get() != null
            || !validLength(action, length) || length > data.length) return "cancel";
        var world = player == null ? LiveHost.captured(host).world : player.getWorld();
        var input = ByteBuffer.wrap(data, 0, length);
        var bolt = read(host, world, input, action != 124);
        current.set(bolt);
        try {
            if (action == 124) {
                int flag = input.get();
                if (flag < 0 || flag > 3) return "cancel";
                when(bolt.isEffect()).thenReturn(flag >= 2);
                var event = new LightningStrikeEvent(world, bolt,
                    flag == 0 ? LightningStrikeEvent.Cause.COMMAND
                        : flag == 2 ? LightningStrikeEvent.Cause.TRAP : LightningStrikeEvent.Cause.WEATHER);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            if (action == 134) return item(host, bolt, input);
            if (action == 129) return player == null || !host.ownsEntity(player) ? "cancel" : combust(host, bolt, player);
            if (action == 128) return EnvironmentEvents.change(host, bolt, input);
            if (action == 127) {
                int x = input.getInt(), y = input.getInt(), z = input.getInt();
                if (!host.owns(world, x >> 4, z >> 4) || y < world.getMinHeight() || y >= world.getMaxHeight())
                    return "cancel";
                var block = world.getBlockAt(x, y, z);
                if (!block.getType().isAir()) return "cancel";
                var ignite = new BlockIgniteEvent(block, BlockIgniteEvent.IgniteCause.LIGHTNING, bolt);
                host.manager.callEvent(ignite);
                return ignite.isCancelled() ? "cancel" : "allow";
            }
            var bytes = new FriendlyByteBuf(Unpooled.wrappedBuffer(input));
            try {
                var victim = MobSnapshot.read(host, bytes.readInt(), bytes, 0, null, null, world);
                if (action == 125) {
                    MobSnapshot.current.set(victim);
                    return combust(host, bolt, victim);
                }
                var next = MobSnapshot.read(host, bytes.readInt(), bytes, 0,
                    CreatureSpawnEvent.SpawnReason.LIGHTNING, null, world);
                if (!(victim instanceof org.bukkit.entity.Pig pig)
                    || !(next instanceof org.bukkit.entity.PigZombie piglin)) return "cancel";
                MobSnapshot.current.set(victim);
                ConversionEvents.candidate.set(next);
                var event = new org.bukkit.event.entity.PigZapEvent(pig, bolt, piglin);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            } finally {
                ConversionEvents.candidate.remove();
                MobSnapshot.current.remove();
                bytes.release();
            }
        } finally {
            current.remove();
        }
    }

    private static String item(LiveHost host, CraftLightningStrike bolt, ByteBuffer input) {
        if (HopperEvents.current.get() != null) return "cancel";
        var bytes = new net.minecraft.network.RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(input),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            var world = bolt.getWorld();
            var item = new GroundItemView(bytes, world, true);
            var at = item.view.getLocation();
            at.checkFinite();
            if (bytes.isReadable() || item.view.getEntityId() == bolt.getEntityId()
                || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) return "cancel";
            var handle = item.damageHandle();
            HopperEvents.current.set(item.view);
            var source = LifeEvents.source("lightning_bolt").eventEntityDamager(bolt.getHandle());
            // ItemEntity checks only cancellation or zero damage, then subtracts the original amount.
            boolean veto = org.bukkit.craftbukkit.event.CraftEventFactory.handleNonLivingEntityDamageEvent(handle, source, 5.0);
            return veto || item.change() != 0 ? "cancel" : "allow";
        } finally {
            HopperEvents.current.remove();
            bytes.release();
        }
    }

    static CraftLightningStrike read(LiveHost host, World world, ByteBuffer input, boolean placed) {
        int id = input.getInt();
        var uuid = new UUID(input.getLong(), input.getLong());
        var at = new Location(world, input.getDouble(), input.getDouble(), input.getDouble());
        var velocity = new Vector(input.getDouble(), input.getDouble(), input.getDouble());
        at.setYaw(input.getFloat());
        at.setPitch(input.getFloat());
        at.checkFinite();
        velocity.checkFinite();
        if (id <= 0 || current.get() != null || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            throw new IllegalArgumentException("Invalid lightning strike");
        var handle = mock(LightningBolt.class, withSettings().stubOnly());
        var bolt = mock(CraftLightningStrike.class, withSettings().stubOnly());
        when(handle.getBukkitEntity()).thenReturn(bolt);
        when(handle.getId()).thenReturn(id);
        when(handle.getUUID()).thenReturn(uuid);
        when(handle.position()).thenReturn(new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ()));
        when(bolt.getHandle()).thenReturn(handle);
        when(bolt.getEntityId()).thenReturn(id);
        when(bolt.getUniqueId()).thenReturn(uuid);
        when(bolt.getWorld()).thenReturn(world);
        when(bolt.getType()).thenReturn(EntityType.LIGHTNING_BOLT);
        when(bolt.getLocation()).thenAnswer(call -> at.clone());
        when(bolt.getVelocity()).thenAnswer(call -> velocity.clone());
        when(bolt.getX()).thenReturn(at.getX());
        when(bolt.getY()).thenReturn(at.getY());
        when(bolt.getZ()).thenReturn(at.getZ());
        when(bolt.getYaw()).thenReturn(at.getYaw());
        when(bolt.getPitch()).thenReturn(at.getPitch());
        when(bolt.isValid()).thenAnswer(call -> placed && current.get() == bolt);
        when(bolt.isInWorld()).thenAnswer(call -> placed && current.get() == bolt);
        return bolt;
    }
}
