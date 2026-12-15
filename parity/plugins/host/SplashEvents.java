import com.destroystokyo.paper.event.entity.ProjectileCollideEvent;
import io.papermc.paper.event.entity.WaterBottleSplashEvent;
import io.papermc.paper.event.block.TargetHitEvent;
import java.lang.ref.WeakReference;
import java.util.HashMap;
import java.util.HashSet;
import java.util.UUID;
import java.util.WeakHashMap;
import net.minecraft.core.Direction;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.entity.LingeringPotion;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.entity.ThrowableProjectile;
import org.bukkit.entity.ThrownExpBottle;
import org.bukkit.entity.ThrownPotion;
import org.bukkit.event.entity.ExpBottleEvent;
import org.bukkit.event.entity.PotionSplashEvent;
import org.bukkit.event.entity.ProjectileHitEvent;

/** Both events run even with empty effect lists. Only the original local
 * player candidates can receive effects, in their original request order. */
final class SplashEvents {
    private static final int MAX_TARGETS = 256;

    static final int WATER = 1, POTION = 2;

    // A Java upcall may be detached between phases. Preserve object identity
    // for listeners holding a reference, without pinning a proxy or its
    // shooter if the owner goes away before the next call.
    private static final WeakHashMap<UUID, WeakReference<ThrowableProjectile>> pending = new WeakHashMap<>();

    static ThrowableProjectile resume(ThrowableProjectile fresh, boolean last) {
        WeakReference<ThrowableProjectile> ref;
        var id = fresh.getUniqueId();
        synchronized (pending) {
            ref = last ? pending.remove(id) : pending.get(id);
        }
        var previous = ref == null ? null : ref.get();
        return previous != null && previous.getWorld() == fresh.getWorld()
            && previous.getEntityId() == fresh.getEntityId() && previous.getType() == fresh.getType()
            && previous.getTicksLived() == fresh.getTicksLived()
            && java.util.Objects.equals(previous.getOwnerUniqueId(), fresh.getOwnerUniqueId())
            && previous.getShooter() == fresh.getShooter() ? previous : fresh;
    }

    static String dispatch(LiveHost host, org.bukkit.entity.Projectile projectile, RegistryFriendlyByteBuf input,
                           int action, int phase) {
        var online = new HashMap<Integer, Player>();
        for (var player : host.onlinePlayers()) online.put(player.getEntityId(), player);
        var world = projectile.getWorld();
        int hit = input.readInt();
        if (hit == -2 && action == 63) {
            if (BoatEvents.current.get() != null) return "cancel";
            try {
                var vehicle = BoatEvents.contact(host, input);
                if (vehicle == null || vehicle.getWorld() != world || input.isReadable()) return "cancel";
                BoatEvents.current.set(vehicle);
                return hit(host, projectile, vehicle, null, null);
            } finally {
                BoatEvents.current.remove();
            }
        }
        Block block = null;
        BlockFace face = null;
        Player target = null;
        if (hit == -1) {
            int x = input.readInt(), y = input.readInt(), z = input.readInt(), dir = input.readUnsignedByte();
            if (dir >= 6 || y < world.getMinHeight() || y >= world.getMaxHeight()
                || !host.owns(world, x >> 4, z >> 4)) return "cancel";
            block = world.getBlockAt(x, y, z);
            face = CraftBlock.notchToBlockFace(Direction.from3DDataValue(dir));
        } else if (hit >= 0) {
            // A remote entity or an unrepresented mob has no player handle.
            Player player = online.get(hit);
            if (player != null && host.ownsEntity(player) && player.getWorld() == world) target = player;
        } else return "cancel";

        if (action == 69) {
            if (block == null || block.getType() != org.bukkit.Material.TARGET || input.readableBytes() != 1) return "cancel";
            int signal = input.readUnsignedByte();
            if (signal < 1 || signal > 15) return "cancel";
            var event = new TargetHitEvent(projectile, block, face, signal);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "signal " + event.getSignalStrength();
        }
        if (action == 63) {
            LivingEntity victim = target;
            if (hit >= 0 && input.isReadable()) {
                if (target != null) return "cancel";
                int type = input.getInt(input.readerIndex() + 16);
                if (DecorationEvents.supported(type)) {
                    if (!DecorationEvents.free()) return "cancel";
                    try {
                        var attachment = DecorationEvents.target(host, hit, input);
                        if (attachment == null || input.isReadable()) return "cancel";
                        return hit(host, projectile, attachment, null, null);
                    } finally {
                        DecorationEvents.clear();
                    }
                }
                victim = type == net.minecraft.core.registries.BuiltInRegistries.ENTITY_TYPE
                    .getId(net.minecraft.world.entity.EntityTypes.ARMOR_STAND)
                    ? StandEvents.target(host, world, hit, input)
                    : MobSnapshot.read(host, hit, input, 0, null, null, world);
            }
            if (input.isReadable() || (block == null && victim == null)) return "cancel";
            return hit(host, projectile, victim, block, face);
        }
        if (projectile instanceof ThrownExpBottle bottle) {
            int rolled = input.readInt();
            if (input.isReadable() || rolled < 3 || rolled > 11) return "cancel";
            var event = new ExpBottleEvent(bottle, target, block, face, rolled);
            host.manager.callEvent(event);
            // ThrownExperienceBottle.onHit reads only these two properties,
            // regardless of ProjectileHitEvent's inherited cancellation flag.
            return "xp " + event.getExperience() + " " + event.getShowEffect();
        }
        if (!(projectile instanceof ThrownPotion shot)) return "cancel";
        int size = input.readUnsignedShort();
        if (size > MAX_TARGETS) return "cancel";
        var victims = new Player[size];
        var affected = new HashMap<LivingEntity, Double>();
        for (int i = 0; i < size; i++) {
            Player player = local(host, world, online.get(input.readInt()));
            double scale = input.readDouble();
            if (!(scale > 0 && scale <= 1)) return "cancel";
            if (player != null && affected.put(player, scale) != null) return "cancel";
            victims[i] = player;
        }
        int burning = input.readUnsignedShort();
        if (burning > MAX_TARGETS) return "cancel";
        var fires = new Player[burning];
        var extinguish = new HashSet<LivingEntity>();
        for (int i = 0; i < burning; i++) {
            Player player = local(host, world, online.get(input.readInt()));
            if (player != null && !extinguish.add(player)) return "cancel";
            fires[i] = player;
        }
        boolean lingering = shot instanceof LingeringPotion;
        var cloud = lingering ? CloudEvents.read(host, shot, input) : null;
        if (input.isReadable() || (lingering && (size != 0 || cloud == null))) return "cancel";

        if ((phase != 0 && block == null) || (phase == WATER && size != 0)
            || (phase == POTION && burning != 0)) return "cancel";
        boolean allowWater = false;
        if (phase != POTION) {
            var water = new WaterBottleSplashEvent(shot, target, block, face,
                new HashMap<>(), new HashSet<>(), extinguish);
            host.manager.callEvent(water);
            allowWater = !water.isCancelled();
        }
        var result = new StringBuilder("splash ").append(allowWater);
        if (phase == WATER) {
            synchronized (pending) {
                pending.put(shot.getUniqueId(), new WeakReference<>(shot));
            }
            // Same reply layout as the combined event. The owner ignores the
            // potion fields until its second call with refreshed snapshots.
            result.append(cloud == null ? " false" : " false false");
        } else if (cloud != null) {
            cloud.dispatch(host, shot, target, block, face, result);
        } else {
            var potion = new PotionSplashEvent(shot, target, block, face, affected);
            host.manager.callEvent(potion);
            result.append(' ').append(!potion.isCancelled());
            for (var player : victims) {
                double scale = player == null || potion.isCancelled() ? 0 : potion.getIntensity(player);
                result.append(' ').append(Double.isFinite(scale) ? scale : 0);
            }
        }
        for (var player : fires) {
            result.append(' ').append(player != null && allowWater && extinguish.contains(player));
        }
        return result.toString();
    }

    // CraftEventFactory propagates the legacy veto before the modern
    // listener runs. Either listener can change the final decision.
    @SuppressWarnings("deprecation")
    private static String hit(LiveHost host, org.bukkit.entity.Projectile shot, org.bukkit.entity.Entity victim,
                              Block block, BlockFace face) {
        if (victim instanceof org.bukkit.entity.Mob mob) MobSnapshot.current.set(mob);
        if (victim instanceof org.bukkit.craftbukkit.entity.CraftArmorStand stand) StandEvents.current.set(stand);
        try {
            var event = new ProjectileHitEvent(shot, victim, block, face);
            if (victim != null) {
                var legacy = new ProjectileCollideEvent(shot, victim);
                host.manager.callEvent(legacy);
                event.setCancelled(legacy.isCancelled());
            }
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } finally {
            if (victim instanceof org.bukkit.craftbukkit.entity.CraftArmorStand) StandEvents.current.remove();
            MobSnapshot.current.remove();
        }
    }

    private static Player local(LiveHost host, org.bukkit.World world, Player player) {
        return player != null && player.getWorld() == world && host.ownsEntity(player)
            ? player : null;
    }
}
