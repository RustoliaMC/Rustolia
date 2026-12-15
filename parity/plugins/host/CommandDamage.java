import java.nio.charset.StandardCharsets;
import java.util.UUID;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.item.PrimedTnt;
import net.minecraft.world.entity.projectile.Projectile;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.craftbukkit.entity.CraftEntity;
import org.bukkit.craftbukkit.entity.CraftEntityType;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import static org.mockito.Mockito.*;

/** A command can choose any damage type independently of the selected
 * actors. Keep explicit positions separate from the causing entity so
 * CraftDamageSource can expose the two location methods correctly. */
final class CommandDamage {
    private static Vec3 point(RegistryFriendlyByteBuf input) {
        double x = input.readDouble(), y = input.readDouble(), z = input.readDouble();
        if (!(Double.isFinite(x) && Double.isFinite(y) && Double.isFinite(z)))
            throw new IllegalArgumentException("Non-finite damage position");
        return new Vec3(x, y, z);
    }

    private static Entity actor(LiveHost host, World world, RegistryFriendlyByteBuf input, Entity previous) {
        int id = input.readInt();
        UUID uuid = input.readUUID();
        var entry = BuiltInRegistries.ENTITY_TYPE.get(input.readInt()).orElseThrow().value();
        var type = CraftEntityType.minecraftToBukkit(entry);
        var at = point(input);
        var contract = type.getEntityClass();
        if (id <= 0 || contract == null) throw new IllegalArgumentException("Unknown damage actor");
        if (previous != null && previous.getId() == id) {
            if (!uuid.equals(previous.getUUID()) || previous.getBukkitEntity().getType() != type)
                throw new IllegalArgumentException("Mismatched damage actors");
            return previous;
        }
        if (type == EntityType.PLAYER) {
            for (var candidate : host.onlinePlayers()) {
                if (candidate.getEntityId() == id && candidate.getUniqueId().equals(uuid)
                    && host.ownsEntity(candidate) && candidate.getWorld() == world
                    && candidate instanceof CraftPlayer player) return player.getHandle();
            }
        }
        // Preserve the selector identity after its source has moved or
        // retired. This snapshot grants no permission to query that owner.
        var snapshot = mock(CraftEntity.class, withSettings().stubOnly().extraInterfaces(contract));
        Entity entity;
        if (type == EntityType.TNT) entity = mock(PrimedTnt.class, withSettings().stubOnly());
        else if (org.bukkit.entity.Projectile.class.isAssignableFrom(contract))
            entity = mock(Projectile.class, withSettings().stubOnly());
        else if (org.bukkit.entity.LivingEntity.class.isAssignableFrom(contract))
            entity = mock(net.minecraft.world.entity.LivingEntity.class, withSettings().stubOnly());
        else entity = mock(Entity.class, withSettings().stubOnly());
        when(entity.getId()).thenReturn(id);
        when(entity.getUUID()).thenReturn(uuid);
        when(entity.getBukkitEntity()).thenReturn(snapshot);
        when(entity.getBukkitEntityRaw()).thenReturn(snapshot);
        when(entity.position()).thenReturn(at);
        doReturn(entry).when(entity).getType();
        when(snapshot.getHandle()).thenReturn(entity);
        when(snapshot.getHandleRaw()).thenReturn(entity);
        when(snapshot.getType()).thenReturn(type);
        when(snapshot.getEntityId()).thenReturn(id);
        when(snapshot.getUniqueId()).thenReturn(uuid);
        when(snapshot.getWorld()).thenReturn(world);
        when(snapshot.getX()).thenReturn(at.x);
        when(snapshot.getY()).thenReturn(at.y);
        when(snapshot.getZ()).thenReturn(at.z);
        when(snapshot.getLocation()).thenAnswer(c -> new Location(world, at.x, at.y, at.z));
        when(snapshot.getLocation(nullable(Location.class))).thenAnswer(c -> {
            Location target = c.getArgument(0);
            if (target == null) return null;
            target.setWorld(world);
            target.setYaw(0);
            target.setPitch(0);
            return target.set(at.x, at.y, at.z);
        });
        return entity;
    }

    static DamageSource read(LiveHost host, Player victim, RegistryFriendlyByteBuf input, String cause) {
        if (!host.ownsEntity(victim)) return null;
        int mode = input.readUnsignedByte();
        if (mode > 3) return null;
        var world = victim.getWorld();
        var position = mode == 1 ? point(input) : null;
        var direct = mode >= 2 ? actor(host, world, input, null) : null;
        var causing = mode == 3 ? actor(host, world, input, direct) : direct;
        if (cause == null) cause = input.readCharSequence(input.readableBytes(), StandardCharsets.US_ASCII).toString();
        var type = LifeEvents.source(cause).typeHolder();
        if (position != null) return new DamageSource(type, position);
        if (mode == 0) return new DamageSource(type);
        if (mode == 2) return new DamageSource(type, direct);
        return new DamageSource(type, direct, causing);
    }
}
