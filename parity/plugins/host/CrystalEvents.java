import java.nio.ByteBuffer;
import java.util.UUID;
import net.minecraft.core.Direction;
import net.minecraft.world.entity.boss.enderdragon.EndCrystal;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.entity.CraftEnderCrystal;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.EntityPlaceEvent;
import org.bukkit.event.entity.ExplosionPrimeEvent;
import org.bukkit.inventory.EquipmentSlot;
import static org.mockito.Mockito.*;

/** Detached before placement, alive through priming, removed before the blast. */
final class CrystalEvents {
    static final ThreadLocal<CraftEnderCrystal> current = new ThreadLocal<>();
    static final int LENGTH = 45;

    @SuppressWarnings("removal")
    static CraftEnderCrystal read(LiveHost host, World world, ByteBuffer input, boolean alive, boolean removed) {
        int id = input.getInt();
        var uuid = new UUID(input.getLong(), input.getLong());
        var at = new Location(world, input.getDouble(), input.getDouble(), input.getDouble());
        at.checkFinite();
        int base = input.get();
        if (id <= 0 || (base & ~1) != 0 || !removed && !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            throw new IllegalArgumentException("Invalid crystal owner");
        var handle = mock(EndCrystal.class, withSettings().stubOnly());
        var actor = mock(CraftEnderCrystal.class, EntityAdapterDefaults.mockSettings());
        doReturn(actor).when(handle).getBukkitEntity();
        doReturn(id).when(handle).getId();
        doReturn(uuid).when(handle).getUUID();
        doReturn(base == 1).when(handle).showsBottom();
        doReturn(new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ())).when(handle).position();
        doReturn(handle).when(actor).getHandle();
        doReturn(id).when(actor).getEntityId();
        doReturn(uuid).when(actor).getUniqueId();
        doReturn(EntityType.END_CRYSTAL).when(actor).getType();
        doReturn(base == 1).when(actor).isShowingBottom();
        doAnswer(call -> at.clone()).when(actor).getLocation();
        doReturn(at.getX()).when(actor).getX();
        doReturn(at.getY()).when(actor).getY();
        doReturn(at.getZ()).when(actor).getZ();
        doReturn(world).when(actor).getWorld();
        doReturn(removed).when(actor).isDead();
        doAnswer(call -> alive && current.get() == actor).when(actor).isValid();
        doAnswer(call -> alive && current.get() == actor).when(actor).isInWorld();
        doCallRealMethod().when(actor).getLastDamageCause();
        doCallRealMethod().when(actor).setLastDamageCause(nullable(org.bukkit.event.entity.EntityDamageEvent.class));
        return actor;
    }

    static String dispatch(LiveHost host, Player player, int action, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var level = LiveHost.captured(host);
        if (action != 87 && action != 95 && action != 214 && (player == null || !host.ownsEntity(player) || player.getWorld() != level.world)) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        if (action == 87 && length >= LENGTH + 5 && data[LENGTH - 1] == 2)
            return ExplosionEvents.plugin(host, level, input);

        try {
            var actor = read(host, level.world, input, action == 86 || action == 95 || action == 214, action == 87);
            current.set(actor);
            if (action == 95) {
                var pos = actor.getLocation();
                var block = level.world.getBlockAt(pos.getBlockX(), pos.getBlockY(), pos.getBlockZ());
                if (level.world.getEnvironment() != World.Environment.THE_END || !block.getType().isAir()) return "cancel";
                var ignite = new org.bukkit.event.block.BlockIgniteEvent(block,
                    org.bukkit.event.block.BlockIgniteEvent.IgniteCause.ENDER_CRYSTAL, actor);
                host.manager.callEvent(ignite);
                return ignite.isCancelled() ? "cancel" : "allow";
            }
            if (action == 87) {
                int decay = input.get();
                if ((decay & ~1) != 0) return "cancel";
                float chance = input.getFloat();
                if (!(chance >= 0 && chance <= 1)) return "cancel";
                return ExplosionEvents.targets(host, level, input, decay == 1, null, null, actor, chance);
            }
            if (action == 88) {
                int hand = input.get(), face = input.get(), x = input.getInt(), y = input.getInt(), z = input.getInt();
                if ((hand & ~1) != 0 || face < 0 || face > 5 || actor.isShowingBottom()
                    || actor.getX() != x + 0.5 || actor.getY() != y + 1.0 || actor.getZ() != z + 0.5) return "cancel";
                var support = level.world.getBlockAt(x, y, z);
                if (support.getType() != Material.OBSIDIAN && support.getType() != Material.BEDROCK) return "cancel";
                var event = new EntityPlaceEvent(actor, player, support,
                    CraftBlock.notchToBlockFace(Direction.from3DDataValue(face)),
                    hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            if (action != 214) {
                float damage = input.getFloat();
                if (action != 86 || !Float.isFinite(damage) || damage < 0 || !(player instanceof CraftPlayer attacker))
                    return "cancel";
                var source = LifeEvents.source("player_attack", attacker);
                // EndCrystal.hurtServer passes cancelOnZeroDamage=false.
                if (CraftEventFactory.handleNonLivingEntityDamageEvent(actor.getHandle(), source, damage, false))
                    return "cancel";
            }
            var prime = new ExplosionPrimeEvent(actor, 6, false);
            host.manager.callEvent(prime);
            return prime.isCancelled() ? "cancel" : prime.getRadius() + " " + prime.getFire();
        } finally {
            current.remove();
        }
    }
}
