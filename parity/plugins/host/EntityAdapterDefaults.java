import java.lang.reflect.Method;
import java.util.List;
import java.util.ArrayList;
import java.util.Objects;
import io.papermc.paper.threadedregions.scheduler.EntityScheduler;
import net.minecraft.core.registries.BuiltInRegistries;
import org.bukkit.FluidCollisionMode;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.SoundCategory;
import org.bukkit.block.Block;
import org.bukkit.block.PistonMoveReaction;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.EntityCategory;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.util.BlockIterator;
import org.bukkit.util.BoundingBox;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.craftbukkit.util.CraftSpawnCategory;
import java.util.Map;
import java.util.Set;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.util.TriState;
import net.minecraft.core.Direction;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Fireball;
import org.bukkit.entity.Pose;
import org.bukkit.entity.Projectile;
import org.bukkit.entity.TNTPrimed;
import org.bukkit.entity.minecart.ExplosiveMinecart;
import org.bukkit.util.Vector;

/** Common API behavior for entity views whose snapshots omit these fields. */
@SuppressWarnings({"deprecation", "removal"})
final class EntityAdapterDefaults {
    private static final Object UNHANDLED = new Object();

    private EntityAdapterDefaults() {}

    static Object read(Object proxy, Method method, Object... args) {
        var entity = (Entity) proxy;
        switch (method.getName()) {
            case "getScheduler": return scheduler(entity);
            case "getWidth": return entity.getBoundingBox().getWidthX();
            case "getHeight": return entity.getBoundingBox().getHeight();
            case "getBoundingBox": return bounds(entity.getLocation(), type(entity).getWidth(), type(entity).getHeight());
            case "getDefaultGravity": return gravity(entity);
            case "getGravity": return entity.hasGravity() ? gravity(entity) : 0.0;
            case "getAirDrag": return 0.98F;
            case "getSoundCategory": return soundCategory(entity);
            case "getSpawnCategory":
                return CraftSpawnCategory.toBukkit(type(entity).getCategory());
            case "getPistonMoveReaction": return PistonMoveReaction.MOVE;
            case "getAsString": return null;
            case "getPickItemStack":
                var material = Material.matchMaterial(entity.getType().getKey().asString() + "_spawn_egg");
                return material == null ? null : ItemStack.of(material);
            case "isInvulnerableTo": return entity.isInvulnerable();
            case "isAlliedTo": return args.length > 0 && alliedTo(entity, (Entity) args[0]);
            case "collidesAt": return args.length > 0 && collidesAt(entity, (Location) args[0]);
            case "wouldCollideUsing": return args.length > 0 && collides(entity, (BoundingBox) args[0]);
            case "addScoreboardTag", "removeScoreboardTag", "addPassenger", "removePassenger", "eject", "leaveVehicle":
                return false;
            case "broadcastHurtAnimation":
                if (args.length > 0) {
                    @SuppressWarnings("unchecked")
                    var viewers = (java.util.Collection<org.bukkit.entity.Player>) args[0];
                    for (var viewer : viewers) {
                        if (viewer instanceof org.bukkit.craftbukkit.entity.CraftPlayer craft) {
                            craft.sendHurtAnimation(0F, entity);
                        }
                    }
                }
                return null;
            case "setRotation", "setPose", "setGravity", "setPersistent", "setTicksLived", "setVelocity", "setVisibleByDefault":
                throw new IllegalStateException("Entity property is unavailable on this snapshot: " + method.getName());
            default: break;
        }
        if (proxy instanceof LivingEntity living) {
            var value = living(living, method.getName(), args);
            if (value != UNHANDLED) return value;
        }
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

    static EntityScheduler scheduler(Entity entity) {
        if (Bukkit.getServer() != null && Bukkit.getRegionScheduler() instanceof RustScheduler rust) {
            return rust.entity(entity.getEntityId());
        }
        return RetiredScheduler.INSTANCE;
    }

    private enum RetiredScheduler implements EntityScheduler {
        INSTANCE;

        @Override public boolean execute(org.bukkit.plugin.Plugin plugin, Runnable task, Runnable retired, long delay) {
            Objects.requireNonNull(plugin);
            Objects.requireNonNull(task);
            return false;
        }

        @Override public io.papermc.paper.threadedregions.scheduler.ScheduledTask run(org.bukkit.plugin.Plugin plugin,
                java.util.function.Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> task, Runnable retired) {
            return runDelayed(plugin, task, retired, 1);
        }

        @Override public io.papermc.paper.threadedregions.scheduler.ScheduledTask runDelayed(org.bukkit.plugin.Plugin plugin,
                java.util.function.Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> task,
                Runnable retired, long delay) {
            Objects.requireNonNull(plugin);
            Objects.requireNonNull(task);
            if (delay <= 0) throw new IllegalArgumentException("Delay must be positive");
            return null;
        }

        @Override public io.papermc.paper.threadedregions.scheduler.ScheduledTask runAtFixedRate(org.bukkit.plugin.Plugin plugin,
                java.util.function.Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> task,
                Runnable retired, long delay, long period) {
            if (period <= 0) throw new IllegalArgumentException("Period must be positive");
            return runDelayed(plugin, task, retired, delay);
        }
    }

    private static net.minecraft.world.entity.EntityType<?> type(Entity entity) {
        return BuiltInRegistries.ENTITY_TYPE.getValue(CraftNamespacedKey.toMinecraft(entity.getType().getKey()));
    }

    static double gravity(Entity entity) {
        return switch (entity.getType()) {
            case ITEM, FALLING_BLOCK, TNT, OAK_BOAT -> 0.04;
            case ARROW, SPECTRAL_ARROW, TRIDENT -> 0.05;
            case EGG, ENDER_PEARL, SNOWBALL, EXPERIENCE_BOTTLE -> 0.03;
            default -> entity instanceof LivingEntity ? 0.08 : 0.0;
        };
    }

    private static SoundCategory soundCategory(Entity entity) {
        if (entity instanceof org.bukkit.entity.Player) return SoundCategory.PLAYERS;
        return switch (type(entity).getCategory()) {
            case MONSTER -> SoundCategory.HOSTILE;
            case AMBIENT -> SoundCategory.AMBIENT;
            case MISC -> SoundCategory.NEUTRAL;
            default -> SoundCategory.NEUTRAL;
        };
    }

    static boolean alliedTo(Entity entity, Entity other) {
        if (entity == other) return true;
        var manager = Bukkit.getScoreboardManager();
        if (other == null || manager == null) return false;
        var board = manager.getMainScoreboard();
        var team = board.getEntryTeam(entity.getScoreboardEntryName());
        return team != null && team.equals(board.getEntryTeam(other.getScoreboardEntryName()));
    }

    static BoundingBox bounds(Location location, double width, double height) {
        double radius = width / 2;
        return new BoundingBox(location.getX() - radius, location.getY(), location.getZ() - radius,
            location.getX() + radius, location.getY() + height, location.getZ() + radius);
    }

    static boolean collidesAt(Entity entity, Location at) {
        Objects.requireNonNull(at, "location");
        if (entity.getWorld() != at.getWorld()) throw new IllegalArgumentException("Location is in a different world");
        return collides(entity, entity.getBoundingBox().shift(at.toVector().subtract(entity.getLocation().toVector())));
    }

    static boolean collides(Entity entity, BoundingBox box) {
        var world = entity.getWorld();
        int maxX = Location.locToBlock(Math.nextDown(box.getMaxX()));
        int maxY = Location.locToBlock(Math.nextDown(box.getMaxY()));
        int maxZ = Location.locToBlock(Math.nextDown(box.getMaxZ()));
        for (int x = Location.locToBlock(box.getMinX()); x <= maxX; x++) {
            for (int z = Location.locToBlock(box.getMinZ()); z <= maxZ; z++) {
                for (int y = Math.max(world.getMinHeight(), Location.locToBlock(box.getMinY()));
                     y <= Math.min(world.getMaxHeight() - 1, maxY); y++) {
                    if (world instanceof CraftWorld craft && world.getBlockData(x, y, z) instanceof CraftBlockData data) {
                        var pos = new net.minecraft.core.BlockPos(x, y, z);
                        var shape = data.getState().getCollisionShape(craft.getHandle(), pos);
                        for (var piece : shape.toAabbs()) {
                            if (box.overlaps(new BoundingBox(piece.minX + x, piece.minY + y, piece.minZ + z,
                                piece.maxX + x, piece.maxY + y, piece.maxZ + z))) return true;
                        }
                    } else {
                        for (var shape : world.getBlockAt(x, y, z).getCollisionShape().getBoundingBoxes()) {
                            if (box.overlaps(shape.clone().shift(x, y, z))) return true;
                        }
                    }
                }
            }
        }
        return false;
    }

    private static Object living(LivingEntity entity, String name, Object[] args) {
        return switch (name) {
            case "getEyeHeight" -> eyeHeight(entity, args.length > 0 && (boolean) args[0]);
            case "getEyeLocation" -> entity.getLocation().add(0, entity.getEyeHeight(), 0);
            case "getBodyYaw" -> entity.getYaw();
            case "getCategory" -> category(entity);
            case "getRemainingAir", "getMaximumAir" -> 300;
            case "getMaximumNoDamageTicks" -> 20;
            case "getNoDamageTicks", "getArrowsInBody", "getBeeStingersInBody", "getArrowCooldown", "getBeeStingerCooldown",
                "getItemInUseTicks", "getActiveItemRemainingTime", "getActiveItemUsedTime", "getHandRaisedTime" -> 0;
            case "getLastDamage" -> 0.0;
            case "getActivePotionEffects" -> List.of();
            case "hasPotionEffect", "isGliding", "isSleeping", "isClimbing", "isJumping", "isRiptiding",
                "getCanPickupItems", "isHandRaised" -> false;
            case "hasAI", "isCollidable" -> true;
            case "getRemoveWhenFarAway" -> !entity.isPersistent();
            case "getCollidableExemptions" -> Set.of();
            case "getActiveItem" -> ItemStack.empty();
            case "getActiveItemHand", "getHandRaised" -> EquipmentSlot.HAND;
            case "getPotionEffect", "getItemInUse", "getEquipment" -> null;
            case "hasLineOfSight" -> args.length > 0 && hasLineOfSight(entity, args[0]);
            case "getTargetBlockExact" -> args.length > 0 ? targetExact(entity, args) : null;
            case "getTargetBlock" -> args.length > 0 ? targetBlock(entity, args) : null;
            case "getLineOfSight" -> args.length > 0 ? lineOfSight(entity, args[0], (int) args[1]) : List.of();
            case "clearActiveItem" -> null;
            case "setNoDamageTicks", "setRemainingAir", "setMaximumAir", "setAI", "setGliding", "setCollidable",
                "setCanPickupItems", "setRemoveWhenFarAway", "setLastDamage" ->
                throw new IllegalStateException("Living entity property is unavailable on this snapshot: " + name);
            default -> UNHANDLED;
        };
    }

    private static EntityCategory category(Entity entity) {
        var type = entity.getType();
        if (org.bukkit.Tag.ENTITY_TYPES_UNDEAD.isTagged(type)) return EntityCategory.UNDEAD;
        if (org.bukkit.Tag.ENTITY_TYPES_ARTHROPOD.isTagged(type)) return EntityCategory.ARTHROPOD;
        if (org.bukkit.Tag.ENTITY_TYPES_ILLAGER.isTagged(type)) return EntityCategory.ILLAGER;
        if (org.bukkit.Tag.ENTITY_TYPES_AQUATIC.isTagged(type)) return EntityCategory.WATER;
        return EntityCategory.NONE;
    }

    static double eyeHeight(LivingEntity entity, boolean ignorePose) {
        if (!ignorePose && entity instanceof org.bukkit.entity.Player) {
            return switch (entity.getPose()) {
                case SNEAKING -> 1.27F;
                case FALL_FLYING, SWIMMING, SPIN_ATTACK -> 0.4F;
                case SLEEPING -> 0.2F;
                default -> type(entity).getDimensions().eyeHeight();
            };
        }
        return type(entity).getDimensions().eyeHeight();
    }

    static boolean hasLineOfSight(LivingEntity entity, Object target) {
        var from = entity.getEyeLocation();
        var to = target instanceof LivingEntity living ? living.getEyeLocation()
            : target instanceof Entity other ? other.getLocation() : (Location) target;
        if (to == null || to.getWorld() != from.getWorld()) return false;
        var delta = to.toVector().subtract(from.toVector());
        double distance = delta.length();
        return distance == 0 || distance <= 128 && from.getWorld().rayTraceBlocks(from, delta, distance,
            FluidCollisionMode.NEVER, true) == null;
    }

    static Block targetExact(LivingEntity entity, Object[] args) {
        var from = entity.getEyeLocation();
        var fluids = args.length == 1 ? FluidCollisionMode.NEVER : (FluidCollisionMode) args[1];
        var hit = from.getWorld().rayTraceBlocks(from, from.getDirection(), (int) args[0], fluids, false);
        return hit == null ? null : hit.getHitBlock();
    }

    private static Block targetBlock(LivingEntity entity, Object[] args) {
        if (args.length == 2 && args[1] instanceof com.destroystokyo.paper.block.TargetBlockInfo.FluidMode fluids) {
            return targetExact(entity, new Object[] {args[0], FluidCollisionMode.valueOf(fluids.name())});
        }
        var blocks = args.length == 1 ? lineOfSight(entity, null, (int) args[0])
            : lineOfSight(entity, args[0], (int) args[1]);
        return blocks.isEmpty() ? null : blocks.getLast();
    }

    static List<Block> lineOfSight(LivingEntity entity, Object transparent, int distance) {
        var blocks = new ArrayList<Block>();
        if (distance <= 0) return blocks;
        var ray = new BlockIterator(entity.getEyeLocation(), 0, Math.min(distance, 120));
        while (ray.hasNext()) {
            var block = ray.next();
            blocks.add(block);
            if (transparent instanceof Set<?> materials ? !materials.contains(block.getType()) : !block.getType().isAir()) break;
        }
        return blocks;
    }

}
