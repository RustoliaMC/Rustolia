import java.lang.reflect.Method;
import java.util.List;
import java.util.Collections;
import java.util.HashMap;
import java.util.WeakHashMap;
import com.destroystokyo.paper.block.TargetBlockInfo;
import com.destroystokyo.paper.entity.TargetEntityInfo;
import io.papermc.paper.world.damagesource.CombatEntry;
import io.papermc.paper.world.damagesource.CombatTracker;
import io.papermc.paper.world.damagesource.FallLocationType;
import org.bukkit.Sound;
import org.bukkit.NamespacedKey;
import org.bukkit.attribute.Attribute;
import org.bukkit.craftbukkit.CraftSound;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.potion.CraftPotionUtil;
import org.bukkit.entity.Player;
import org.bukkit.entity.memory.MemoryKey;
import org.bukkit.event.entity.EntityPotionEffectEvent;
import org.bukkit.inventory.meta.Damageable;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.util.RayTraceResult;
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
    private static final Map<LivingEntity, LivingState> LIVING = Collections.synchronizedMap(new WeakHashMap<>());

    private static LivingState state(LivingEntity entity) {
        return LIVING.computeIfAbsent(entity, LivingState::new);
    }

    private static final class LivingState {
        final Map<MemoryKey<?>, Object> memories = new HashMap<>();
        final Map<PotionEffectType, PotionEffect> effects = new HashMap<>();
        final CombatTracker combat;
        int arrows, stingers, arrowCooldown, stingerCooldown, noActionTicks, shieldDelay = 5, useTime;
        boolean jumping;
        Float bodyYaw;
        float hurtDirection;
        EquipmentSlot activeSlot;
        org.bukkit.Color waypointColor;
        net.kyori.adventure.key.Key waypointStyle;
        Vector velocity;

        LivingState(LivingEntity entity) {
            combat = new SnapshotCombatTracker(entity);
        }
    }

    private static final class SnapshotCombatTracker implements CombatTracker {
        private final List<CombatEntry> entries = new ArrayList<>();
        private final java.lang.ref.WeakReference<LivingEntity> entity;

        SnapshotCombatTracker(LivingEntity entity) {
            this.entity = new java.lang.ref.WeakReference<>(entity);
        }

        @Override public LivingEntity getEntity() { return entity.get(); }
        @Override public List<CombatEntry> getCombatEntries() { return List.copyOf(entries); }
        @Override public void setCombatEntries(List<CombatEntry> values) { entries.clear(); entries.addAll(values); }
        @Override public CombatEntry computeMostSignificantFall() {
            return entries.stream().filter(entry -> entry.getFallDistance() > 0)
                .max(java.util.Comparator.comparingDouble(CombatEntry::getFallDistance)).orElse(null);
        }
        @Override public boolean isInCombat() {
            return entries.stream().anyMatch(entry -> entry.getDamageSource().getCausingEntity() instanceof LivingEntity);
        }
        @Override public boolean isTakingDamage() { return !entries.isEmpty(); }
        @Override public int getCombatDuration() { return 0; }
        @Override public void addCombatEntry(CombatEntry entry) { entries.add(Objects.requireNonNull(entry)); }
        @Override public Component getDeathMessage() { return Component.empty(); }
        @Override public void resetCombatState() { entries.clear(); }
        @Override public FallLocationType calculateFallLocationType() { return FallLocationType.GENERIC; }
        @Override public int getLastDamageTime() { return 0; }
    }

    private EntityAdapterDefaults() {}

    static Object read(Object proxy, Method method, Object... args) {
        if (args == null) args = new Object[0];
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
                case "getVelocity" -> {
                    var velocity = entity instanceof LivingEntity living ? state(living).velocity : null;
                    yield velocity == null ? new Vector() : velocity.clone();
                }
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

    @SuppressWarnings("unchecked")
    static Object living(LivingEntity entity, String name, Object... args) {
        var data = state(entity);
        return switch (name) {
            case "getEyeHeight" -> eyeHeight(entity, args.length > 0 && (boolean) args[0]);
            case "getEyeLocation" -> entity.getLocation().add(0, entity.getEyeHeight(), 0);
            case "getBodyYaw" -> data.bodyYaw == null ? entity.getYaw() : data.bodyYaw;
            case "setBodyYaw" -> { data.bodyYaw = (float) args[0]; yield null; }
            case "getCategory" -> category(entity);
            case "getRemainingAir", "getMaximumAir" -> 300;
            case "getMaximumNoDamageTicks" -> 20;
            case "getNoDamageTicks", "getActiveItemUsedTime", "getHandRaisedTime" -> 0;
            case "getItemInUseTicks", "getItemUseRemainingTime", "getActiveItemRemainingTime" -> data.useTime;
            case "setItemInUseTicks", "setActiveItemRemainingTime" -> { data.useTime = Math.max(0, (int) args[0]); yield null; }
            case "getArrowsInBody" -> data.arrows;
            case "setArrowsInBody" -> { data.arrows = (int) args[0]; yield null; }
            case "getBeeStingersInBody" -> data.stingers;
            case "setBeeStingersInBody" -> { data.stingers = (int) args[0]; yield null; }
            case "getArrowCooldown", "getNextArrowRemoval" -> data.arrowCooldown;
            case "setArrowCooldown", "setNextArrowRemoval" -> { data.arrowCooldown = (int) args[0]; yield null; }
            case "getBeeStingerCooldown", "getNextBeeStingerRemoval" -> data.stingerCooldown;
            case "setBeeStingerCooldown", "setNextBeeStingerRemoval" -> { data.stingerCooldown = (int) args[0]; yield null; }
            case "getNoActionTicks" -> data.noActionTicks;
            case "setNoActionTicks" -> { data.noActionTicks = (int) args[0]; yield null; }
            case "getShieldBlockingDelay" -> data.shieldDelay;
            case "setShieldBlockingDelay" -> { data.shieldDelay = (int) args[0]; yield null; }
            case "getLastDamage" -> 0.0;
            case "getActivePotionEffects" -> List.copyOf(data.effects.values());
            case "getPotionEffect" -> data.effects.get(Objects.requireNonNull(args[0]));
            case "hasPotionEffect" -> data.effects.containsKey(Objects.requireNonNull(args[0]));
            case "addPotionEffect" -> editEffect(entity, data, (PotionEffect) Objects.requireNonNull(args[0]), null, false);
            case "addPotionEffects" -> {
                boolean success = true;
                for (var effect : (java.util.Collection<PotionEffect>) args[0]) success &= entity.addPotionEffect(effect);
                yield success;
            }
            case "removePotionEffect" -> {
                editEffect(entity, data, null, (PotionEffectType) Objects.requireNonNull(args[0]), false);
                yield null;
            }
            case "clearActivePotionEffects" -> {
                boolean changed = false;
                for (var type : List.copyOf(data.effects.keySet())) changed |= editEffect(entity, data, null, type, true);
                yield changed;
            }
            case "isGliding" -> entity.getPose() == Pose.FALL_FLYING;
            case "isSleeping" -> entity.getPose() == Pose.SLEEPING;
            case "isRiptiding" -> entity.getPose() == Pose.SPIN_ATTACK;
            case "isClimbing" -> {
                var at = entity.getLocation();
                yield at != null && at.getWorld() != null && org.bukkit.Tag.CLIMBABLE.isTagged(at.getBlock().getType());
            }
            case "isJumping" -> data.jumping || entity instanceof Player player
                && player.getCurrentInput() != null && player.getCurrentInput().isJump();
            case "setJumping" -> { data.jumping = (boolean) args[0]; yield null; }
            case "getCanPickupItems" -> false;
            case "hasAI", "isCollidable" -> true;
            case "getRemoveWhenFarAway" -> !entity.isPersistent();
            case "getCollidableExemptions" -> Set.of();
            case "getActiveItem" -> {
                var equipment = entity.getEquipment();
                var item = data.activeSlot == null || equipment == null ? null : equipment.getItem(data.activeSlot);
                yield item == null ? ItemStack.empty() : item;
            }
            case "getActiveItemHand" -> data.activeSlot == null ? EquipmentSlot.HAND : data.activeSlot;
            case "hasActiveItem", "isHandRaised" -> data.activeSlot != null;
            case "getHandRaised" -> data.activeSlot;
            case "getItemInUse" -> data.activeSlot == null ? null : entity.getActiveItem();
            case "getEquipment" -> null;
            case "startUsingItem" -> { data.activeSlot = Objects.requireNonNull((EquipmentSlot) args[0]); yield null; }
            case "clearActiveItem", "completeUsingActiveItem" -> { data.activeSlot = null; data.useTime = 0; yield null; }
            case "getTargetEntity", "getTargetEntityInfo", "rayTraceEntities" -> {
                var hit = targetEntity(entity, (int) args[0], args.length > 1 && (boolean) args[1]);
                yield hit == null ? null : switch (name) {
                    case "getTargetEntity" -> hit.getHitEntity();
                    case "getTargetEntityInfo" -> new TargetEntityInfo(hit.getHitEntity(), hit.getHitPosition());
                    default -> hit;
                };
            }
            case "getTargetBlockFace", "getTargetBlockInfo" -> {
                var hit = targetHit(entity, args);
                yield hit == null ? null : name.equals("getTargetBlockFace") ? hit.getHitBlockFace()
                    : new TargetBlockInfo(hit.getHitBlock(), hit.getHitBlockFace());
            }
            case "getLastTwoTargetBlocks" -> {
                var blocks = lineOfSight(entity, args[0], (int) args[1]);
                yield List.copyOf(blocks.subList(Math.max(0, blocks.size() - 2), blocks.size()));
            }
            case "getMemory" -> data.memories.get(Objects.requireNonNull(args[0]));
            case "setMemory" -> {
                var key = (MemoryKey<?>) Objects.requireNonNull(args[0]);
                if (args[1] == null) data.memories.remove(key);
                else data.memories.put(key, key.getMemoryClass().cast(args[1]));
                yield null;
            }
            case "getForwardsMovement", "getSidewaysMovement", "getUpwardsMovement" -> movement(entity, name);
            case "getWaypointColor" -> data.waypointColor;
            case "setWaypointColor" -> { data.waypointColor = (org.bukkit.Color) args[0]; yield null; }
            case "getWaypointStyle" -> data.waypointStyle;
            case "setWaypointStyle" -> { data.waypointStyle = (net.kyori.adventure.key.Key) args[0]; yield null; }
            case "getCombatTracker" -> data.combat;
            case "getHurtDirection" -> data.hurtDirection;
            case "setHurtDirection" -> { data.hurtDirection = (float) args[0]; yield null; }
            case "getSoundPitch", "getSoundVolume" -> 1.0F;
            case "getHurtSound" -> sound(entity, "hurt");
            case "getDeathSound" -> sound(entity, "death");
            case "getFallDamageSoundSmall" -> sound(entity, "small_fall");
            case "getFallDamageSoundBig" -> sound(entity, "big_fall");
            case "getFallDamageSound" -> sound(entity, (int) args[0] > 4 ? "big_fall" : "small_fall");
            case "getSwimSound" -> sound(entity, "swim");
            case "getSwimSplashSound" -> sound(entity, "splash");
            case "getSwimHighSpeedSplashSound" -> sound(entity, "splash.high_speed");
            case "getEatingSound", "getDrinkingSound" -> consumeSound((ItemStack) args[0]);
            case "canBreatheUnderwater" -> type(entity).builtInRegistryHolder().is(net.minecraft.tags.EntityTypeTags.CAN_BREATHE_UNDER_WATER);
            case "canUseEquipmentSlot" -> {
                var slot = (EquipmentSlot) Objects.requireNonNull(args[0]);
                yield entity.getEquipment() != null && (slot.isHand() || slot.isArmor());
            }
            case "attack" -> {
                if (args[0] instanceof org.bukkit.entity.Damageable target && target != entity) {
                    double damage = attackDamage(entity);
                    if (damage > 0) target.damage(damage, entity);
                }
                yield null;
            }
            case "knockback" -> {
                knockback(entity, data, (double) args[0], (double) args[1], (double) args[2]);
                yield null;
            }
            case "swingMainHand", "swingOffHand", "broadcastSlotBreak" -> null;
            case "damageItemStack" -> {
                int damage = (int) args[1];
                if (args[0] instanceof ItemStack item) yield damageItem(entity, item, damage);
                var equipment = entity.getEquipment();
                var slot = (EquipmentSlot) Objects.requireNonNull(args[0]);
                if (equipment != null) {
                    var item = equipment.getItem(slot);
                    if (item != null) {
                        var result = damageItem(entity, item, damage);
                        equipment.setItem(slot, result);
                        if (!item.isEmpty() && result.isEmpty()) entity.broadcastSlotBreak(slot);
                    }
                }
                yield null;
            }
            case "hasLineOfSight" -> args.length > 0 && hasLineOfSight(entity, args[0]);
            case "getTargetBlockExact" -> args.length > 0 ? targetExact(entity, args) : null;
            case "getTargetBlock" -> args.length > 0 ? targetBlock(entity, args) : null;
            case "getLineOfSight" -> args.length > 0 ? lineOfSight(entity, args[0], (int) args[1]) : List.of();
            case "setNoDamageTicks", "setRemainingAir", "setMaximumAir", "setAI", "setGliding", "setCollidable",
                "setCanPickupItems", "setRemoveWhenFarAway", "setLastDamage" ->
                throw new IllegalStateException("Living entity property is unavailable on this snapshot: " + name);
            default -> UNHANDLED;
        };
    }

    private static boolean editEffect(LivingEntity entity, LivingState data, PotionEffect proposed,
            PotionEffectType type, boolean clear) {
        if (proposed != null) type = proposed.getType();
        var previous = data.effects.get(type);
        if (proposed == null && previous == null) return false;
        var edited = proposed;
        boolean override = true;
        if (previous != null && proposed != null) {
            var merged = CraftPotionUtil.fromBukkit(previous);
            override = merged.update(CraftPotionUtil.fromBukkit(proposed));
            edited = CraftPotionUtil.toBukkit(merged);
        }
        if (EntityPotionEffectEvent.getHandlerList().getRegisteredListeners().length != 0
                && Bukkit.getServer() != null && Bukkit.isPrimaryThread()) {
            var action = clear ? EntityPotionEffectEvent.Action.CLEARED : proposed == null
                ? EntityPotionEffectEvent.Action.REMOVED : previous == null
                    ? EntityPotionEffectEvent.Action.ADDED : EntityPotionEffectEvent.Action.CHANGED;
            var event = new EntityPotionEffectEvent(entity, previous, proposed, null,
                EntityPotionEffectEvent.Cause.PLUGIN, action, override);
            Bukkit.getPluginManager().callEvent(event);
            if (event.isCancelled() || proposed != null && previous != null && !event.isOverride()) return false;
            if (!override) edited = proposed;
        } else if (!override) {
            return false;
        }
        if (!Objects.equals(previous, data.effects.get(type))) return false;
        if (edited == null) data.effects.remove(type);
        else data.effects.put(type, edited);
        return true;
    }

    private static Sound consumeSound(ItemStack item) {
        var stack = CraftItemStack.asNMSCopy(Objects.requireNonNull(item));
        var consumable = stack.get(net.minecraft.core.component.DataComponents.CONSUMABLE);
        var sound = consumable == null ? net.minecraft.sounds.SoundEvents.GENERIC_DRINK : consumable.sound();
        return CraftSound.minecraftToBukkit(sound.value());
    }

    private static Sound sound(LivingEntity entity, String suffix) {
        var key = entity.getType().getKey();
        var sound = org.bukkit.Registry.SOUND_EVENT.get(new NamespacedKey(key.getNamespace(), "entity." + key.getKey() + "." + suffix));
        return sound == null ? org.bukkit.Registry.SOUND_EVENT.get(NamespacedKey.minecraft("entity.generic." + suffix)) : sound;
    }

    private static float movement(LivingEntity entity, String axis) {
        if (!(entity instanceof Player player) || player.getCurrentInput() == null) return 0.0F;
        var input = player.getCurrentInput();
        return switch (axis) {
            case "getForwardsMovement" -> (input.isForward() ? 1 : 0) - (input.isBackward() ? 1 : 0);
            case "getSidewaysMovement" -> (input.isLeft() ? 1 : 0) - (input.isRight() ? 1 : 0);
            default -> (input.isJump() ? 1 : 0) - (input.isSneak() ? 1 : 0);
        };
    }

    static double attackDamage(LivingEntity entity) {
        var attribute = attribute(entity, Attribute.ATTACK_DAMAGE);
        if (attribute != null) return attribute.getValue();
        var type = type(entity);
        var key = net.minecraft.world.entity.ai.attributes.Attributes.ATTACK_DAMAGE;
        @SuppressWarnings("unchecked")
        var livingType = (net.minecraft.world.entity.EntityType<? extends net.minecraft.world.entity.LivingEntity>) type;
        var defaults = net.minecraft.world.entity.ai.attributes.DefaultAttributes.getSupplier(livingType);
        double base = defaults != null && defaults.hasAttribute(key) ? defaults.getBaseValue(key) : 0;
        var equipment = entity.getEquipment();
        if (equipment == null) return base;
        var hand = CraftItemStack.asNMSCopy(equipment.getItemInMainHand());
        var modifiers = hand.getOrDefault(net.minecraft.core.component.DataComponents.ATTRIBUTE_MODIFIERS,
            net.minecraft.world.item.component.ItemAttributeModifiers.EMPTY);
        return modifiers.compute(key, base, net.minecraft.world.entity.EquipmentSlot.MAINHAND);
    }

    private static org.bukkit.attribute.AttributeInstance attribute(LivingEntity entity, Attribute type) {
        try {
            return entity.getAttribute(type);
        } catch (UnsupportedOperationException unavailable) {
            return null;
        }
    }

    private static void knockback(LivingEntity entity, LivingState data, double strength, double x, double z) {
        if (!Double.isFinite(strength) || strength <= 0 || !Double.isFinite(x) || !Double.isFinite(z)) {
            throw new IllegalArgumentException("Invalid knockback");
        }
        double length = Math.hypot(x, z);
        if (length == 0) return;
        var resistance = attribute(entity, Attribute.KNOCKBACK_RESISTANCE);
        if (resistance != null) strength *= 1 - resistance.getValue();
        var old = entity.getVelocity();
        if (old == null) old = new Vector();
        var next = new Vector(old.getX() / 2 - x / length * strength,
            entity.isOnGround() ? Math.min(0.4, old.getY() / 2 + strength) : old.getY(),
            old.getZ() / 2 - z / length * strength);
        if (entity instanceof Player) entity.setVelocity(next);
        else data.velocity = next;
    }

    private static ItemStack damageItem(LivingEntity entity, ItemStack item, int amount) {
        if (item.isEmpty() || amount <= 0) return item;
        var result = item.clone();
        if (!(result.getItemMeta() instanceof Damageable meta) || meta.isUnbreakable()) return item;
        int maximum = meta.hasMaxDamage() ? meta.getMaxDamage() : item.getType().getMaxDurability();
        if (maximum <= 0) return item;
        if (entity instanceof Player player) {
            if (player.getGameMode() == org.bukkit.GameMode.CREATIVE) return item;
            if (PlayerEntityExtraEvents.listening(2)) {
                var event = PlayerEntityExtraEvents.fire(Bukkit.getPluginManager(),
                    new org.bukkit.event.player.PlayerItemDamageEvent(player, result, amount));
                if (event.isCancelled()) return item;
                amount = event.getDamage();
            }
        }
        long damage = (long) meta.getDamage() + amount;
        if (damage >= maximum) {
            result.subtract();
            damage = 0;
        }
        meta.setDamage((int) Math.max(0, damage));
        result.setItemMeta(meta);
        return result;
    }

    private static RayTraceResult targetHit(LivingEntity entity, Object[] args) {
        var from = entity.getEyeLocation();
        if (from == null || from.getWorld() == null) return null;
        var fluids = args.length < 2 ? FluidCollisionMode.NEVER
            : args[1] instanceof FluidCollisionMode mode ? mode
                : FluidCollisionMode.valueOf(((TargetBlockInfo.FluidMode) args[1]).name());
        return from.getWorld().rayTraceBlocks(from, from.getDirection(), ((Number) args[0]).doubleValue(), fluids, false);
    }

    private static RayTraceResult targetEntity(LivingEntity entity, int distance, boolean ignoreBlocks) {
        var from = entity.getEyeLocation();
        if (from == null || from.getWorld() == null) return null;
        var world = from.getWorld();
        var direction = from.getDirection();
        java.util.function.Predicate<Entity> filter = candidate -> candidate != entity
            && (!(candidate instanceof Player player) || player.getGameMode() != org.bukkit.GameMode.SPECTATOR);
        if (ignoreBlocks) return world.rayTraceEntities(from, direction, distance, 0, filter);
        var hit = world.rayTrace(from, direction, distance, FluidCollisionMode.NEVER, true, 0, filter);
        return hit == null || hit.getHitEntity() == null ? null : hit;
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
        var hit = targetHit(entity, args);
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
        var from = entity.getEyeLocation();
        if (from == null || from.getWorld() == null) return blocks;
        var ray = new BlockIterator(from, 0, Math.min(distance, 120));
        while (ray.hasNext()) {
            var block = ray.next();
            blocks.add(block);
            if (transparent instanceof Set<?> materials ? !materials.contains(block.getType()) : !block.getType().isAir()) break;
        }
        return blocks;
    }

}
