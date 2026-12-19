import java.lang.reflect.Method;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.util.TriState;
import net.minecraft.core.Direction;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Fireball;
import org.bukkit.entity.Pose;
import org.bukkit.entity.Projectile;
import org.bukkit.entity.TNTPrimed;
import org.bukkit.entity.minecart.ExplosiveMinecart;
import org.bukkit.util.Vector;

/** Read-only defaults for entity views whose snapshots omit these fields. */
final class EntityAdapterDefaults {
    private EntityAdapterDefaults() {}

    static Object read(Object proxy, Method method) {
        var entity = (Entity) proxy;
        // Nameable.customName is both a getter and a setter.
        if (method.getParameterCount() == 0) {
            return switch (method.getName()) {
                case "getTicksLived" -> 1;
                case "getFireTicks", "getFreezeTicks", "getPortalCooldown", "getInvulnerableTime" -> 0;
                case "getMaxFireTicks" -> 20;
                case "getMaxFreezeTicks" -> 140;
                case "getFallDistance" -> 0.0F;
                case "getVisualFire" -> TriState.NOT_SET;
                case "isValid", "isDead", "isOnGround", "isVisualFire", "isFrozen", "isSilent",
                    "isMarkedInvulnerable", "isGlowing", "isCustomNameVisible", "fromMobSpawner",
                    "isSneaking", "isSprinting", "isSwimming", "isInWater", "isUnderWater", "isInRain",
                    "isInBubbleColumn", "isInLava", "isInPowderedSnow", "isInvisible", "hasNoPhysics",
                    "isFreezeTickingLocked", "hasFixedPose", "doesBounce", "hasLeftShooter",
                    "hasBeenShot", "isIgnited", "isIncendiary" -> false;
                case "isInWorld", "isTicking" -> entity.isValid();
                case "isInvulnerable" -> entity.isMarkedInvulnerable();
                case "isInWaterOrRain" -> entity.isInWater() || entity.isInRain();
                case "isInWaterOrBubbleColumn" -> entity.isInWater() || entity.isInBubbleColumn();
                case "isInWaterOrRainOrBubbleColumn" -> entity.isInWaterOrRain() || entity.isInBubbleColumn();
                case "hasGravity", "isPersistent", "isVisibleByDefault" -> true;
                case "getCustomName", "customName", "getVehicle", "getOrigin", "getLastDamageCause",
                    "getSource", "getShooter", "getRemoveEventCause", "getRemovalReason" -> null;
                case "isInsideVehicle" -> entity.getVehicle() != null;
                case "getOwnerUniqueId" -> entity instanceof Projectile projectile
                    && projectile.getShooter() instanceof Entity shooter ? shooter.getUniqueId() : null;
                case "getName" -> {
                    var name = entity.getCustomName();
                    yield name == null ? entity.getType().name() : name;
                }
                case "name", "teamDisplayName" -> {
                    var name = entity.customName();
                    yield name == null ? Component.text(entity.getName()) : name;
                }
                case "getScoreboardEntryName" -> entity.getUniqueId().toString();
                case "getScoreboardTags", "getTrackedBy", "getTrackedPlayers" -> Set.of();
                case "getAdditionalAlliedRules" -> Map.of();
                case "getPassengers" -> List.of();
                case "getPassenger" -> entity.getPassengers().stream().findFirst().orElse(null);
                case "isEmpty" -> entity.getPassengers().isEmpty();
                case "getChunk" -> entity.getLocation().getChunk();
                case "getServer" -> Bukkit.getServer();
                case "getFacing" -> CraftBlock.notchToBlockFace(Direction.fromYRot(entity.getYaw()));
                case "getPose" -> Pose.STANDING;
                case "getX" -> entity.getLocation().getX();
                case "getY" -> entity.getLocation().getY();
                case "getZ" -> entity.getLocation().getZ();
                case "getYaw" -> entity.getLocation().getYaw();
                case "getPitch" -> entity.getLocation().getPitch();
                case "getVelocity" -> new Vector();
                case "getFuseTicks" -> entity instanceof ExplosiveMinecart ? -1 : 0;
                case "getYield" -> entity instanceof TNTPrimed || entity instanceof ExplosiveMinecart ? 4.0F
                    : entity instanceof Fireball ? 1.0F : 0.0F;
                case "getExplosionSpeedFactor" -> 1.0F;
                default -> throw new UnsupportedOperationException(method.toString());
            };
        }
        if (method.getParameterCount() == 1 && method.getParameterTypes()[0] == String.class) {
            return switch (method.getName()) {
                case "getMetadata" -> List.of();
                case "hasMetadata" -> false;
                default -> throw new UnsupportedOperationException(method.toString());
            };
        }
        throw new UnsupportedOperationException(method.toString());
    }
}
