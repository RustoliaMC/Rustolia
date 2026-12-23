import java.lang.reflect.Method;
import java.util.List;
import java.util.AbstractSet;
import java.util.Collection;
import java.util.Iterator;
import java.util.LinkedHashSet;
import java.util.Collections;
import java.util.HashMap;
import java.util.EnumMap;
import java.util.WeakHashMap;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Predicate;
import java.util.function.UnaryOperator;
import com.destroystokyo.paper.block.TargetBlockInfo;
import com.destroystokyo.paper.entity.TargetEntityInfo;
import io.papermc.paper.world.damagesource.CombatEntry;
import io.papermc.paper.world.damagesource.CombatTracker;
import io.papermc.paper.world.damagesource.FallLocationType;
import org.bukkit.Sound;
import org.bukkit.NamespacedKey;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeInstance;
import org.bukkit.attribute.AttributeModifier;
import org.bukkit.craftbukkit.attribute.CraftAttribute;
import org.bukkit.craftbukkit.attribute.CraftAttributeInstance;
import org.bukkit.craftbukkit.CraftSound;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.potion.CraftPotionUtil;
import org.bukkit.entity.Player;
import org.bukkit.entity.AnimalTamer;
import org.bukkit.entity.ArmorStand;
import org.bukkit.entity.Mob;
import org.bukkit.entity.Slime;
import org.bukkit.entity.Tameable;
import org.bukkit.entity.Villager;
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
import org.bukkit.metadata.MetadataStore;
import org.bukkit.metadata.MetadataValue;
import org.bukkit.plugin.Plugin;
import org.bukkit.SoundCategory;
import org.bukkit.block.Block;
import org.bukkit.block.PistonMoveReaction;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.EntityCategory;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.EntityEquipment;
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
import org.bukkit.craftbukkit.persistence.CraftPersistentDataContainer;
import org.bukkit.craftbukkit.persistence.CraftPersistentDataTypeRegistry;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntitySnapshot;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Fireball;
import org.bukkit.entity.Pose;
import org.bukkit.entity.Projectile;
import org.bukkit.entity.TNTPrimed;
import org.bukkit.entity.minecart.ExplosiveMinecart;
import org.bukkit.util.Vector;
import org.bukkit.World;
import org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason;
import io.papermc.paper.entity.LookAnchor;
import io.papermc.paper.math.Position;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.event.HoverEvent;
import org.mockito.MockSettings;
import org.mockito.invocation.InvocationOnMock;
import static org.mockito.Mockito.RETURNS_DEFAULTS;
import static org.mockito.Mockito.withSettings;

/** Common API behavior for entity views whose snapshots omit these fields. */
@SuppressWarnings({"deprecation", "removal"})
final class EntityAdapterDefaults {
    private static final Object UNHANDLED = new Object();
    static final int BABY_AGE = -24000;
    private static final Map<LivingEntity, LivingState> LIVING = Collections.synchronizedMap(new WeakHashMap<>());
    private static final Map<Entity, EntityState> ENTITIES = Collections.synchronizedMap(new WeakHashMap<>());
    private static final CraftPersistentDataTypeRegistry DATA_TYPES = new CraftPersistentDataTypeRegistry();
    // Synthetic probes have no native entity or world file. Keep their
    // wrappers coherent only while their identities are still referenced.
    private static final Map<Object, CraftPersistentDataContainer> DETACHED =
        Collections.synchronizedMap(new WeakHashMap<>());

    static CraftPersistentDataContainer detachedData(Entity entity) {
        var uuid = entity.getUniqueId();
        return DETACHED.computeIfAbsent(uuid == null ? entity : uuid,
            ignored -> new CraftPersistentDataContainer(DATA_TYPES));
    }

    static CraftPersistentDataContainer persistentData(Entity entity) {
        var level = RustWorld.liveLevel(entity.getWorld());
        return level == null ? detachedData(entity) : level.entityPersistentData(entity);
    }

    static boolean eventHolder(Entity entity) {
        return entity instanceof org.bukkit.entity.Projectile || entity instanceof org.bukkit.entity.Item;
    }

    static boolean hasNativePersistentData(Entity entity) {
        return eventHolder(entity) || entity instanceof LivingEntity && !(entity instanceof Player)
            || entity instanceof org.bukkit.entity.Boat || entity instanceof org.bukkit.entity.Minecart;
    }

    static CraftPersistentDataContainer eventPersistentData(LiveHost host, Entity entity) {
        if (host.worlds != null && hasNativePersistentData(entity)) {
            var level = host.worlds.level(entity.getWorld());
            if (level != null) return level.entityPersistentData(entity);
        }
        return persistentData(entity);
    }

    static MockSettings mockSettings() {
        return withSettings().stubOnly().defaultAnswer(EntityAdapterDefaults::mockDefault);
    }

    private static Object mobAI(Mob entity, String name, Object[] args) {
        var level = RustWorld.liveLevel(entity.getWorld());
        if (level != null) return level.mobAI(entity, name, args);
        return switch (name) {
            case "isAware" -> true;
            case "getTarget" -> null;
            case "isAggressive" -> false;
            default -> throw new IllegalStateException("Mob mutation requires a live owner");
        };
    }

    static void stageTags(Entity entity) {
        state(entity).localTags = new LinkedHashSet<>();
    }

    static void publishTags(Entity entity) {
        var state = state(entity);
        var pending = state.localTags;
        state.localTags = null;
        if (pending != null && !pending.isEmpty()) new Tags(entity).write(pending);
    }

    private static Set<String> tags(Entity entity) {
        return new io.papermc.paper.util.SizeLimitedSet<>(new Tags(entity), 1024);
    }

    // A retained set resolves its current dimension on every operation.
    // Only detached probes and the pre-publication spawn consumer use local data.
    private static final class Tags extends AbstractSet<String> {
        private final Entity entity;

        Tags(Entity entity) {
            this.entity = entity;
        }

        private Set<String> snapshot() {
            var state = state(entity);
            var level = RustWorld.liveLevel(entity.getWorld());
            if ((level == null || entity.getEntityId() <= 0) && state.localTags == null) state.localTags = new LinkedHashSet<>();
            if (state.localTags != null) return new LinkedHashSet<>(state.localTags);
            var fields = level.entityFields(entity, RustApiBridge.PersistentHolder.TAGS);
            if (fields == null) throw new IllegalStateException("Entity tags are unavailable");
            var tags = new LinkedHashSet<String>();
            for (var tag : fields.getListOrEmpty("Tags")) tags.add(tag.asString().orElseThrow());
            return tags;
        }

        private void write(Set<String> tags) {
            var state = state(entity);
            if (state.localTags != null) {
                state.localTags = tags;
                return;
            }
            var fields = new net.minecraft.nbt.CompoundTag();
            var list = new net.minecraft.nbt.ListTag();
            for (var tag : tags) list.add(net.minecraft.nbt.StringTag.valueOf(tag));
            fields.put("Tags", list);
            var level = RustWorld.liveLevel(entity.getWorld());
            if (eventHolder(entity)) {
                var at = entity.getLocation();
                if (!Bukkit.isOwnedByCurrentRegion(at.getWorld(), at.getBlockX() >> 4, at.getBlockZ() >> 4))
                    throw new IllegalStateException("Wrong scoreboard tag owner");
            }
            level.editEntityFields(entity, RustApiBridge.PersistentHolder.TAGS, fields);
        }

        @Override public Iterator<String> iterator() { return Collections.unmodifiableSet(snapshot()).iterator(); }
        @Override public int size() { return snapshot().size(); }
        @Override public boolean add(String value) {
            var tags = snapshot();
            if (!tags.add(Objects.requireNonNull(value))) return false;
            write(tags);
            return true;
        }
        @Override public boolean remove(Object value) { return removeIf(tag -> tag.equals(value)); }
        @Override public boolean removeAll(Collection<?> values) { return removeIf(values::contains); }
        @Override public boolean retainAll(Collection<?> values) { return removeIf(tag -> !values.contains(tag)); }
        @Override public void clear() { removeIf(tag -> true); }
        @Override public boolean removeIf(Predicate<? super String> filter) {
            var tags = snapshot();
            if (!tags.removeIf(filter)) return false;
            write(tags);
            return true;
        }
    }

    private static Object metadata(Entity entity, String method, Object[] args) {
        var server = (org.bukkit.craftbukkit.CraftServer) Bukkit.getServer();
        return entity instanceof Player player
            ? metadata(server.getPlayerMetadata(), player, method, args)
            : metadata(server.getEntityMetadata(), entity, method, args);
    }

    private static <T> Object metadata(MetadataStore<T> store, T subject, String method, Object[] args) {
        String key = (String) args[0];
        synchronized (store) {
            return switch (method) {
                case "getMetadata" -> store.getMetadata(subject, key);
                case "hasMetadata" -> store.hasMetadata(subject, key);
                case "setMetadata" -> {
                    store.setMetadata(subject, key, (MetadataValue) args[1]);
                    yield null;
                }
                case "removeMetadata" -> {
                    store.removeMetadata(subject, key, (Plugin) args[1]);
                    yield null;
                }
                default -> throw new IllegalArgumentException(method);
            };
        }
    }

    static Object mockDefault(InvocationOnMock call) throws Throwable {
        return switch (call.getMethod().getName()) {
            case "saveData", "loadData" -> throw new IllegalStateException("Player data requires a live login owner");
            case "getPersistentDataContainer", "getPersistentDataView" -> persistentData((Entity) call.getMock());
            case "isAware", "setAware", "getTarget", "setTarget", "isAggressive", "setAggressive" ->
                call.getMock() instanceof Mob mob ? mobAI(mob, call.getMethod().getName(), call.getArguments())
                    : RETURNS_DEFAULTS.answer(call);
            case "getMetadata", "hasMetadata", "setMetadata", "removeMetadata",
                "getScoreboardEntryName", "getScoreboardTags", "addScoreboardTag", "removeScoreboardTag" ->
                read(call.getMock(), call.getMethod(), call.getArguments());
            default -> RETURNS_DEFAULTS.answer(call);
        };
    }

    private static EntityState state(Entity entity) {
        return ENTITIES.computeIfAbsent(entity, ignored -> new EntityState());
    }

    private static final class EntityState {
        volatile Set<String> localTags;
        final Map<Key, Predicate<Entity>> alliedRules = new ConcurrentHashMap<>();
        volatile boolean freezeLocked, noPhysics, sneaking;
        volatile int portalCooldown, invulnerableTime;
        volatile Float fallDistance;
        volatile TriState visualFire = TriState.NOT_SET;
        volatile Rotation rotation;
    }

    record Rotation(float yaw, float pitch, float priorYaw, float priorPitch) {}

    private static LivingState state(LivingEntity entity) {
        return LIVING.computeIfAbsent(entity, LivingState::new);
    }

    private static final class LivingState {
        final Map<MemoryKey<?>, Object> memories = new HashMap<>();
        final Map<PotionEffectType, PotionEffect> effects = new HashMap<>();
        final CombatTracker combat;
        volatile Integer arrows;
        int stingers, arrowCooldown, stingerCooldown, noActionTicks, shieldDelay = 5, useTime;
        boolean jumping;
        Float bodyYaw;
        float hurtDirection;
        EquipmentSlot activeSlot;
        org.bukkit.Color waypointColor;
        net.kyori.adventure.key.Key waypointStyle;
        Vector velocity;
        volatile int maximumNoDamageTicks = 20;
        volatile boolean swimming;
        volatile Boolean riptiding;
        volatile Player killer;
        volatile Entity leashHolder;
        volatile int age, slimeSize = 1, maxFuseTicks = 30, fuseTicks, explosionRadius = 3;
        volatile int villagerLevel = 1, villagerExperience, conversionTime = -1;
        volatile boolean ageLocked, canBreed = true, awake = true, tamed, sitting, saddled, powered, ignited;
        volatile boolean burnsInDay = true, leftHanded;
        volatile AnimalTamer owner;
        volatile Entity igniter;
        volatile Villager.Profession profession;
        volatile Villager.Type villagerType;
        private EntityEquipment equipment;
        private final Map<Attribute, AttributeInstance> attributes = new HashMap<>();

        LivingState(LivingEntity entity) {
            combat = new SnapshotCombatTracker(entity);
        }

        synchronized EntityEquipment equipment(LivingEntity holder) {
            if (!(holder instanceof Mob || holder instanceof ArmorStand)) return null;
            if (equipment == null) equipment = snapshotEquipment(holder);
            return equipment;
        }

        synchronized AttributeInstance attribute(LivingEntity entity, Attribute type) {
            return attributes.computeIfAbsent(type, key -> {
                var handle = CraftAttribute.bukkitToMinecraftHolder(key);
                double base = defaultAttribute(entity, handle, Double.NaN);
                if (Double.isNaN(base)) return null;
                var instance = new net.minecraft.world.entity.ai.attributes.AttributeInstance(handle, ignored -> {});
                instance.setBaseValue(base);
                return new CraftAttributeInstance(instance, key);
            });
        }
    }

    // Retained instances resolve the current owner and sample the native
    // attribute on each access, including after a dimension transfer.
    static AttributeInstance liveAttribute(LivingEntity entity, Attribute attribute, RustApiBridge api,
            java.util.function.IntSupplier target) {
        if (attribute == null) throw new IllegalArgumentException("attribute cannot be null");
        var holder = CraftAttribute.bukkitToMinecraftHolder(attribute);
        double initial = defaultAttribute(entity, holder, Double.NaN);
        if (Double.isNaN(initial)) return null;
        String key = attribute.getKey().asString();
        int index = api.registryId("minecraft:attribute", key);
        if (index < 0) return null;
        return RustWorld.adapter(AttributeInstance.class, (proxy, method, args) -> {
            int owner = target.getAsInt(), id = entity.getEntityId();
            String name = method.getName();
            if (name.equals("getAttribute")) return attribute;
            if (name.equals("getDefaultValue")) return attribute.getDefaultValue();
            var row = api.livingView(owner, id, 2 + index);
            if (row == null) {
                if (attribute == Attribute.MAX_HEALTH && (name.equals("getValue") || name.equals("getBaseValue")))
                    return entity.getMaxHealth();
                throw new IllegalStateException("Attribute is no longer available");
            }
            double base = row.getDouble(), value = row.getDouble();
            if (name.equals("getBaseValue")) return base;
            if (name.equals("getValue")) return value;
            if (name.equals("setBaseValue")) {
                double next = (double) args[0];
                if (!Double.isFinite(next)) throw new IllegalArgumentException("Invalid attribute base");
                return api.editLiving(owner, id, RustApiBridge.ATTRIBUTE, 0, key + " base " + next);
            }
            var handle = new net.minecraft.world.entity.ai.attributes.AttributeInstance(holder, ignored -> {});
            while (row.hasRemaining()) {
                byte[] bytes = new byte[row.getInt()];
                row.get(bytes);
                var identifier = net.minecraft.resources.Identifier.parse(new String(bytes, java.nio.charset.StandardCharsets.UTF_8));
                handle.addPermanentModifier(new net.minecraft.world.entity.ai.attributes.AttributeModifier(
                    identifier, row.getDouble(), net.minecraft.world.entity.ai.attributes.AttributeModifier.Operation.values()[row.get()]));
            }
            var instance = new CraftAttributeInstance(handle, attribute);
            if (name.equals("getModifiers")) return instance.getModifiers();
            if (args[0] == null) throw new IllegalArgumentException("Modifier or key cannot be null");
            AttributeModifier modifier = args[0] instanceof AttributeModifier m ? m
                : args[0] instanceof UUID uuid ? instance.getModifier(uuid) : instance.getModifier((Key) args[0]);
            if (name.equals("getModifier")) return modifier;
            if (name.equals("removeModifier")) {
                if (modifier == null) return null;
                return api.editLiving(owner, id, RustApiBridge.ATTRIBUTE, 0, key + " remove " + modifier.getKey());
            }
            if (!Double.isFinite(modifier.getAmount())) throw new IllegalArgumentException("Invalid modifier amount");
            if (instance.getModifier(modifier.getKey()) != null) throw new IllegalArgumentException("Duplicate modifier");
            String op = name.equals("addTransientModifier") ? " transient " : " add ";
            return api.editLiving(owner, id, RustApiBridge.ATTRIBUTE, 0,
                key + op + modifier.getKey() + " " + modifier.getAmount() + " " + modifier.getOperation().ordinal());
        });
    }

    static Void setMaxHealth(LivingEntity entity, double amount) {
        if (!(amount > 0) || !Double.isFinite(amount)) throw new IllegalArgumentException("Invalid maximum health");
        entity.getAttribute(Attribute.MAX_HEALTH).setBaseValue(amount);
        return null;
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
        if (entity instanceof org.bukkit.entity.LightningStrike strike && LightningEvents.handles(method.getName()))
            return LightningEvents.property(strike, method.getName(), args);
        var value = entity(entity, method.getName(), args);
        if (value != UNHANDLED) return value;
        switch (method.getName()) {
            case "saveData", "loadData": throw new IllegalStateException("Player data requires a live login owner");
            case "getPersistentDataContainer", "getPersistentDataView": return persistentData(entity);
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
            case "isInvulnerableTo": return invulnerableTo(entity, (org.bukkit.damage.DamageSource) args[0]);
            case "isAlliedTo": return args.length > 0 && alliedTo(entity, (Entity) args[0]);
            case "collidesAt": return args.length > 0 && collidesAt(entity, (Location) args[0]);
            case "wouldCollideUsing": return args.length > 0 && collides(entity, (BoundingBox) args[0]);
            case "getMetadata", "hasMetadata", "setMetadata", "removeMetadata":
                return metadata(entity, method.getName(), args);
            case "getScoreboardEntryName":
                return entity instanceof Player player ? player.getName() : entity.getUniqueId().toString();
            case "getScoreboardTags": return tags(entity);
            case "addScoreboardTag": return tags(entity).add((String) args[0]);
            case "removeScoreboardTag": return tags(entity).remove(args[0]);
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
            value = living(living, method.getName(), args);
            if (value != UNHANDLED) return value;
        }
        // Nameable.customName is both a getter and a setter.
        if (method.getParameterCount() == 0) {
            return switch (method.getName()) {
                case "getTicksLived" -> 1;
                case "getFireTicks", "getFreezeTicks" -> 0;
                case "getMaxFireTicks" -> 20;
                case "getMaxFreezeTicks" -> 140;
                case "isValid", "isDead", "isOnGround", "isFrozen", "isSilent",
                    "isMarkedInvulnerable", "isGlowing", "isCustomNameVisible", "fromMobSpawner",
                    "isSprinting", "isInWater", "isUnderWater", "isInRain",
                    "isInBubbleColumn", "isInLava", "isInPowderedSnow", "isInvisible",
                    "hasFixedPose", "doesBounce", "hasLeftShooter",
                    "hasBeenShot", "isIgnited", "isIncendiary" -> false;
                case "isInWorld", "isTicking" -> entity.isValid();
                case "isInvulnerable" -> entity.isMarkedInvulnerable();
                case "isInWaterOrRain" -> entity.isInWater() || entity.isInRain();
                case "isInWaterOrBubbleColumn" -> entity.isInWater() || entity.isInBubbleColumn();
                case "isInWaterOrRainOrBubbleColumn" -> entity.isInWaterOrRain() || entity.isInBubbleColumn();
                case "hasGravity", "isPersistent", "isVisibleByDefault" -> true;
                case "getCustomName", "customName", "getOrigin", "getLastDamageCause",
                    "getSource", "getShooter", "getRemoveEventCause", "getRemovalReason" -> null;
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
                case "getTrackedBy", "getTrackedPlayers" -> Set.of();
                case "getChunk" -> entity.getLocation().getChunk();
                case "getServer" -> Bukkit.getServer();
                case "getFacing" -> CraftBlock.notchToBlockFace(Direction.fromYRot(entity.getYaw()));
                case "getPose" -> Pose.STANDING;
                case "getX" -> entity.getLocation().getX();
                case "getY" -> entity.getLocation().getY();
                case "getZ" -> entity.getLocation().getZ();
                case "getYaw" -> orientation(entity, entity.getLocation()).getYaw();
                case "getPitch" -> orientation(entity, entity.getLocation()).getPitch();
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
        throw new UnsupportedOperationException(method.toString());
    }

    private static int vehicleId(LiveHost host, Entity rider) {
        int id = rider.getEntityId();
        if (rider instanceof Player) return host.api.playerState(id, RustApiBridge.PlayerState.VEHICLE);
        var links = host.api.livingView(host.worlds.index(rider.getWorld()), id, RustApiBridge.MOUNTS);
        return links == null ? 0 : links.getInt();
    }

    private static Entity vehicle(Entity entity) {
        var level = RustWorld.liveLevel(entity.getWorld());
        if (level == null || level.host() == null) return null;
        return level.liveEntity(vehicleId(level.host(), entity));
    }

    private static List<Entity> passengers(Entity entity) {
        var riders = new ArrayList<Entity>();
        var level = RustWorld.liveLevel(entity.getWorld());
        if (level == null || level.host() == null) return riders;
        var host = level.host();
        int id = entity.getEntityId();
        var links = host.api.livingView(host.worlds.index(entity.getWorld()), id,
            entity instanceof Player ? RustApiBridge.PLAYER_RIDERS : RustApiBridge.MOUNTS);
        if (links != null) {
            if (!(entity instanceof Player)) links.getInt();
            while (links.hasRemaining()) {
                var rider = level.liveEntity(links.getInt());
                if (rider != null && (!(rider instanceof Player) || vehicleId(host, rider) == id)) riders.add(rider);
            }
        }
        // Pending player edits are visible immediately, before the session installs its seat.
        for (var player : entity.getWorld().getPlayers()) {
            if (player != entity && player.isOnline() && vehicleId(host, player) == id && !riders.contains(player))
                riders.add(player);
        }
        return riders;
    }

    private static void requireMountOwner(LiveHost host, RustWorld level, Entity entity) {
        if (entity instanceof Player) {
            if (!host.ownsEntity(entity)) throw new IllegalStateException("Not on player owner");
        } else {
            int dimension = host.worlds.index(entity.getWorld());
            RustWorld.checkEntityWrite(host.api.checkEntityOwner(dimension, entity.getEntityId()));
            var current = level.liveEntity(entity.getEntityId());
            if (current == null || !current.getUniqueId().equals(entity.getUniqueId()))
                throw new IllegalStateException("Stale mount handle");
        }
    }

    private static boolean passenger(Entity mount, Entity rider, String operation) {
        boolean remove = operation.equals("removePassenger");
        boolean replace = operation.equals("setPassenger");
        if (rider == null && replace) return false;
        if (rider == null || !remove && mount.equals(rider))
            throw new IllegalArgumentException("A distinct passenger is required");
        var level = RustWorld.liveLevel(mount.getWorld());
        if (level == null || level.host() == null || mount.getWorld() != rider.getWorld()) return false;
        var host = level.host();
        requireMountOwner(host, level, mount);
        requireMountOwner(host, level, rider);
        if (!(rider instanceof LivingEntity living) || !(rider instanceof Player || rider instanceof Mob)
            || !(mount instanceof Player || mount instanceof Mob || mount instanceof org.bukkit.entity.Vehicle))
            return false;
        int id = mount.getEntityId();
        if (remove) {
            if (vehicleId(host, rider) != id) return false;
        } else {
            var seen = new java.util.HashSet<Integer>();
            for (Entity parent = mount; parent != null; parent = parent.getVehicle()) {
                if (parent.getEntityId() == rider.getEntityId() || !seen.add(parent.getEntityId())) return false;
            }
            if (rider.isDead() || mount.isDead()) return false;
            if (rider instanceof Player player && (player.isSleeping()
                || player.getGameMode() == org.bukkit.GameMode.SPECTATOR)) return false;
            if (replace) mount.eject();
            if (rider instanceof Player && !(mount instanceof Player)) {
                var passengers = mount.getPassengers();
                boolean boat = mount instanceof org.bukkit.entity.Boat;
                boolean twoSeats = mount instanceof org.bukkit.entity.Camel
                    || boat && !(mount instanceof org.bukkit.entity.ChestBoat);
                if (passengers.size() >= (twoSeats ? 2 : 1)
                    || mount instanceof Mob && passengers.stream().anyMatch(e -> !(e instanceof Player))
                    || mount instanceof org.bukkit.entity.Minecart
                        && !(mount instanceof org.bukkit.entity.minecart.RideableMinecart)) return false;
            }
            var current = rider.getVehicle();
            if (current != null && (current.getEntityId() == id || !rider.leaveVehicle())) return false;
            if (rider.isInsideVehicle()) return false;
        }
        // Native mob-to-mob and mob-to-boat edits already fire the ride hooks.
        if (rider instanceof Player || mount instanceof Player) {
            if (mount instanceof org.bukkit.entity.Vehicle vehicle
                && !AnimalEvents.vehicle(host, living, vehicle, remove ? 2 : 0, true).equals("allow")) return false;
            org.bukkit.event.Event event = remove
                ? new org.bukkit.event.entity.EntityDismountEvent(rider, mount, true)
                : new org.bukkit.event.entity.EntityMountEvent(rider, mount);
            host.manager.callEvent(event);
            if (((org.bukkit.event.Cancellable) event).isCancelled()
                || vehicleId(host, rider) != (remove ? id : 0)) return false;
            requireMountOwner(host, level, mount);
            requireMountOwner(host, level, rider);
        }
        if (rider instanceof Player) {
            host.api.editPlayerState(rider.getEntityId(), RustApiBridge.PlayerState.VEHICLE, remove ? 0 : id);
            return true;
        }
        int field = mount instanceof Player
            ? (remove ? RustApiBridge.LEAVE_PLAYER : RustApiBridge.RIDE_PLAYER) : RustApiBridge.RIDE_MOB;
        int status = host.api.editEntity(host.worlds.index(mount.getWorld()), rider.getEntityId(), field,
            remove && !(mount instanceof Player) ? 0 : id, null);
        if (status < 0) RustWorld.checkEntityWrite(status);
        return status == 1 && vehicleId(host, rider) == (remove ? 0 : id);
    }

    static Object entity(Entity entity, String method, Object... args) {
        return switch (method) {
            case "getAdditionalAlliedRules" -> Map.copyOf(state(entity).alliedRules);
            case "addAdditionalAlliedRule" -> {
                @SuppressWarnings("unchecked")
                var rule = (Predicate<Entity>) args[1];
                state(entity).alliedRules.put((Key) args[0], rule);
                yield null;
            }
            case "removeAdditionalAlliedRule" -> {
                var rules = state(entity).alliedRules;
                if (args[0] instanceof Key key) rules.remove(key);
                else {
                    var namespace = ((net.kyori.adventure.key.Namespaced) Objects.requireNonNull(args[0])).namespace();
                    rules.keySet().removeIf(key -> key.namespace().equals(namespace));
                }
                yield null;
            }
            case "asHoverEvent" -> {
                @SuppressWarnings("unchecked")
                var operator = args.length == 0 ? UnaryOperator.<HoverEvent.ShowEntity>identity()
                    : (UnaryOperator<HoverEvent.ShowEntity>) args[0];
                yield HoverEvent.showEntity(operator.apply(
                    HoverEvent.ShowEntity.showEntity(entity.getType().getKey(), entity.getUniqueId(), entity.name())));
            }
            case "createSnapshot" -> new Snapshot(entity.getType(), orientation(entity, entity.getLocation().clone()), entity.getAsString());
            case "lockFreezeTicks" -> { state(entity).freezeLocked = (boolean) args[0]; yield null; }
            case "isFreezeTickingLocked" -> state(entity).freezeLocked;
            case "lookAt" -> {
                if (args.length == 4) {
                    lookAt(entity, (double) args[0], (double) args[1], (double) args[2], (LookAnchor) args[3]);
                } else if (args.length == 2) {
                    var position = (Position) args[0];
                    lookAt(entity, position.x(), position.y(), position.z(), (LookAnchor) args[1]);
                } else {
                    var target = (Entity) args[0];
                    var at = anchor(target, (LookAnchor) args[2]);
                    lookAt(entity, at.getX(), at.getY(), at.getZ(), (LookAnchor) args[1]);
                }
                yield null;
            }
            case "getFallDistance" -> playerFallDistance(entity, 0F);
            case "setFallDistance" -> { state(entity).fallDistance = (float) args[0]; yield null; }
            case "getInvulnerableTime" -> state(entity).invulnerableTime;
            case "setInvulnerableTime" -> { state(entity).invulnerableTime = (int) args[0]; yield null; }
            case "hasNoPhysics" -> state(entity).noPhysics;
            case "setNoPhysics" -> { state(entity).noPhysics = (boolean) args[0]; yield null; }
            case "getVehicle" -> vehicle(entity);
            case "isInsideVehicle" -> entity.getVehicle() != null;
            case "getPassengers" -> passengers(entity);
            case "getPassenger" -> entity.getPassengers().stream().findFirst().orElse(null);
            case "isEmpty" -> entity.getPassengers().isEmpty();
            case "setPassenger", "addPassenger", "removePassenger" ->
                passenger(entity, (Entity) args[0], method);
            case "leaveVehicle" -> {
                var current = entity.getVehicle();
                yield current != null && current.removePassenger(entity);
            }
            case "eject" -> {
                var riders = entity.getPassengers();
                for (var rider : riders.reversed()) entity.removePassenger(rider);
                yield !riders.isEmpty();
            }
            case "getPortalCooldown" -> state(entity).portalCooldown;
            case "setPortalCooldown" -> { state(entity).portalCooldown = (int) args[0]; yield null; }
            case "isSneaking" -> state(entity).sneaking;
            case "setSneaking" -> { state(entity).sneaking = (boolean) args[0]; yield null; }
            case "getVisualFire" -> state(entity).visualFire;
            case "isVisualFire" -> state(entity).visualFire == TriState.TRUE;
            case "setVisualFire" -> {
                state(entity).visualFire = args[0] instanceof Boolean fire ? TriState.byBoolean(fire) : (TriState) Objects.requireNonNull(args[0]);
                yield null;
            }
            // Existing views represent entities already created by the server.
            case "spawnAt" -> false;
            default -> UNHANDLED;
        };
    }

    private static Location anchor(Entity entity, LookAnchor anchor) {
        Objects.requireNonNull(anchor, "anchor");
        return anchor == LookAnchor.EYES && entity instanceof LivingEntity living
            ? living.getEyeLocation() : entity.getLocation();
    }

    private static void lookAt(Entity entity, double x, double y, double z, LookAnchor anchor) {
        var at = anchor(entity, anchor);
        var direction = new Vector(x - at.getX(), y - at.getY(), z - at.getZ());
        direction.checkFinite();
        if (direction.lengthSquared() == 0) return;
        var origin = entity.getLocation();
        var facing = origin.clone().setDirection(direction);
        state(entity).rotation = new Rotation(facing.getYaw(), facing.getPitch(), origin.getYaw(), origin.getPitch());
    }

    static Location orientation(Entity entity, Location nativeLocation) {
        var rotation = state(entity).rotation;
        if (rotation == null || rotation.priorYaw() != nativeLocation.getYaw() || rotation.priorPitch() != nativeLocation.getPitch()) {
            return nativeLocation;
        }
        var adjusted = nativeLocation.clone();
        adjusted.setYaw(rotation.yaw());
        adjusted.setPitch(rotation.pitch());
        return adjusted;
    }

    static float playerFallDistance(Entity entity, float fallback) {
        var distance = state(entity).fallDistance;
        return distance == null ? fallback : distance;
    }

    private record Snapshot(EntityType type, Location location, String serialized) implements EntitySnapshot {
        @Override public EntityType getEntityType() { return type; }
        @Override public String getAsString() { return serialized; }

        @Override public Entity createEntity(World world) {
            var at = location.clone();
            at.setWorld(Objects.requireNonNull(world, "world"));
            return detached(at);
        }

        @Override public Entity createEntity(Location location) {
            var at = Objects.requireNonNull(location, "location").clone();
            var copy = detached(at);
            copy.spawnAt(at);
            return copy;
        }

        private Entity detached(Location at) {
            var uuid = UUID.randomUUID();
            Class<? extends Entity> entityClass = type.getEntityClass();
            if (entityClass == null) entityClass = Entity.class;
            return RustWorld.adapter(entityClass, new java.lang.reflect.InvocationHandler() {
                private Entity spawned;

                @Override public synchronized Object invoke(Object proxy, Method method, Object[] args) throws Throwable {
                    if (spawned != null) {
                        try {
                            return method.invoke(spawned, args);
                        } catch (java.lang.reflect.InvocationTargetException error) {
                            throw error.getCause();
                        }
                    }
                    return switch (method.getName()) {
                        case "getType" -> type;
                        case "getUniqueId" -> uuid;
                        case "getEntityId" -> -1;
                        case "getWorld" -> at.getWorld();
                        case "getLocation" -> args == null ? at.clone() : copyLocation(at, (Location) args[0]);
                        case "getAsString" -> serialized;
                        case "spawnAt" -> {
                            var destination = (Location) Objects.requireNonNull(args[0], "location");
                            var world = Objects.requireNonNull(destination.getWorld(), "world");
                            if (!type.isSpawnable()) yield false;
                            var reason = args.length == 1 ? SpawnReason.DEFAULT : (SpawnReason) args[1];
                            spawned = reason == SpawnReason.DEFAULT ? world.spawnEntity(destination, type)
                                : world.spawnEntity(destination, type, reason);
                            yield spawned != null;
                        }
                        default -> read(proxy, method, args);
                    };
                }
            });
        }
    }

    private static Location copyLocation(Location from, Location to) {
        if (to == null) return null;
        to.setWorld(from.getWorld());
        to.set(from.getX(), from.getY(), from.getZ());
        to.setYaw(from.getYaw());
        to.setPitch(from.getPitch());
        return to;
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

    static boolean invulnerableTo(Entity entity, org.bukkit.damage.DamageSource source) {
        if (source == null) throw new IllegalArgumentException("damageSource cannot be null");
        return entity.isMarkedInvulnerable()
            && !org.bukkit.craftbukkit.damage.CraftDamageType.bukkitToMinecraftHolder(source.getDamageType())
                .is(net.minecraft.tags.DamageTypeTags.BYPASSES_INVULNERABILITY);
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
        if (other == null) return false;
        for (var rule : state(entity).alliedRules.values()) {
            if (rule.test(other)) return true;
        }
        var manager = Bukkit.getScoreboardManager();
        if (manager == null) return false;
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
            case "getAttribute" -> data.attribute(entity, (Attribute) Objects.requireNonNull(args[0]));
            case "getMaxHealth" -> data.attribute(entity, Attribute.MAX_HEALTH).getValue();
            case "getAge" -> data.age;
            case "isAdult" -> data.age >= 0;
            case "isBaby" -> data.age < 0;
            case "setAge" -> { data.age = (int) args[0]; yield null; }
            case "setBaby" -> { data.age = args.length == 0 || (boolean) args[0] ? BABY_AGE : 0; yield null; }
            case "setAdult" -> { data.age = 0; yield null; }
            case "getAgeLock" -> data.ageLocked;
            case "setAgeLock" -> { data.ageLocked = (boolean) args[0]; yield null; }
            case "canBreed" -> data.canBreed;
            case "setBreed" -> { data.canBreed = (boolean) args[0]; yield null; }
            case "isAwake" -> data.awake;
            case "setAwake" -> { data.awake = (boolean) args[0]; yield null; }
            case "isTamed" -> data.tamed;
            case "setTamed" -> { data.tamed = (boolean) args[0]; yield null; }
            case "getOwner" -> data.owner;
            case "getOwnerUniqueId" -> {
                if (!(entity instanceof Tameable)) yield UNHANDLED;
                var owner = data.owner;
                yield owner == null ? null : owner.getUniqueId();
            }
            case "setOwner" -> {
                var owner = (AnimalTamer) args[0];
                data.owner = owner;
                data.tamed = owner != null;
                yield null;
            }
            case "isSitting" -> data.sitting;
            case "setSitting" -> { data.sitting = (boolean) args[0]; yield null; }
            case "hasSaddle" -> data.saddled;
            case "setSaddle" -> { data.saddled = (boolean) args[0]; yield null; }
            case "getSize" -> entity instanceof Slime ? data.slimeSize : UNHANDLED;
            case "setSize" -> {
                if (!(entity instanceof Slime)) yield UNHANDLED;
                data.slimeSize = Math.clamp((int) args[0], 1, 127);
                yield null;
            }
            case "isPowered" -> data.powered;
            case "setPowered" -> { data.powered = (boolean) args[0]; yield null; }
            case "getMaxFuseTicks" -> data.maxFuseTicks;
            case "setMaxFuseTicks" -> { data.maxFuseTicks = (int) args[0]; yield null; }
            case "getFuseTicks" -> data.fuseTicks;
            case "setFuseTicks" -> { data.fuseTicks = (int) args[0]; yield null; }
            case "getExplosionRadius" -> data.explosionRadius;
            case "setExplosionRadius" -> { data.explosionRadius = (int) args[0]; yield null; }
            case "isIgnited" -> data.ignited;
            case "setIgnited" -> { data.ignited = (boolean) args[0]; yield null; }
            case "ignite" -> {
                data.igniter = args.length == 0 ? null : (Entity) args[0];
                data.ignited = true;
                yield null;
            }
            case "getIgniter" -> data.igniter;
            case "getProfession", "getVillagerProfession" -> data.profession == null ? Villager.Profession.NONE : data.profession;
            case "setProfession", "setVillagerProfession" -> {
                data.profession = (Villager.Profession) Objects.requireNonNull(args[0]);
                yield null;
            }
            case "getVillagerType" -> data.villagerType == null ? Villager.Type.PLAINS : data.villagerType;
            case "setVillagerType" -> { data.villagerType = (Villager.Type) Objects.requireNonNull(args[0]); yield null; }
            case "getVillagerLevel" -> data.villagerLevel;
            case "setVillagerLevel" -> { data.villagerLevel = (int) args[0]; yield null; }
            case "getVillagerExperience" -> data.villagerExperience;
            case "setVillagerExperience" -> { data.villagerExperience = (int) args[0]; yield null; }
            case "isConverting" -> data.conversionTime >= 0;
            case "getConversionTime" -> data.conversionTime;
            case "setConversionTime" -> { data.conversionTime = Math.max(-1, (int) args[0]); yield null; }
            case "shouldBurnInDay" -> data.burnsInDay;
            case "setShouldBurnInDay" -> { data.burnsInDay = (boolean) args[0]; yield null; }
            case "isAware", "setAware", "getTarget", "setTarget", "isAggressive", "setAggressive" ->
                mobAI((Mob) entity, name, args);
            case "isLeftHanded" -> data.leftHanded;
            case "setLeftHanded" -> { data.leftHanded = (boolean) args[0]; yield null; }
            case "getEyeHeight" -> eyeHeight(entity, args.length > 0 && (boolean) args[0]);
            case "getEyeLocation" -> entity.getLocation().add(0, entity.getEyeHeight(), 0);
            case "getBodyYaw" -> data.bodyYaw == null ? entity.getYaw() : data.bodyYaw;
            case "setBodyYaw" -> { data.bodyYaw = (float) args[0]; yield null; }
            case "getCategory" -> category(entity);
            case "getRemainingAir", "getMaximumAir" -> 300;
            case "getMaximumNoDamageTicks" -> data.maximumNoDamageTicks;
            case "setMaximumNoDamageTicks" -> { data.maximumNoDamageTicks = (int) args[0]; yield null; }
            case "getNoDamageTicks", "getActiveItemUsedTime", "getHandRaisedTime" -> 0;
            case "getItemInUseTicks", "getItemUseRemainingTime", "getActiveItemRemainingTime" -> data.useTime;
            case "setItemInUseTicks", "setActiveItemRemainingTime" -> { data.useTime = Math.max(0, (int) args[0]); yield null; }
            case "getArrowsInBody", "getArrowsStuck" -> data.arrows == null ? 0 : data.arrows;
            case "setArrowsInBody", "setArrowsStuck" -> { data.arrows = (int) args[0]; yield null; }
            case "getKiller" -> data.killer;
            case "setKiller" -> { data.killer = (Player) args[0]; yield null; }
            case "isLeashed" -> data.leashHolder != null;
            case "getLeashHolder" -> {
                var holder = data.leashHolder;
                if (holder == null) throw new IllegalStateException("Entity is not leashed");
                yield holder;
            }
            case "setLeashHolder" -> {
                var holder = (Entity) args[0];
                if (holder == entity || holder == null && data.leashHolder == null) yield false;
                data.leashHolder = holder;
                yield true;
            }
            case "playHurtAnimation" -> { data.hurtDirection = (float) args[0]; yield null; }
            case "playPickupItemAnimation" -> null;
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
            case "isRiptiding" -> data.riptiding == null ? entity.getPose() == Pose.SPIN_ATTACK : data.riptiding;
            case "setRiptiding" -> { data.riptiding = (boolean) args[0]; yield null; }
            case "isSwimming" -> data.swimming;
            case "setSwimming" -> { data.swimming = (boolean) args[0]; yield null; }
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
            case "getEquipment" -> data.equipment(entity);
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
            case "rayTraceBlocks" -> targetHit(entity, args);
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
            case "swingHand" -> {
                switch ((EquipmentSlot) args[0]) {
                    case HAND -> entity.swingMainHand();
                    case OFF_HAND -> entity.swingOffHand();
                    default -> throw new IllegalArgumentException("Slot must be a hand");
                }
                yield null;
            }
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

    static Integer arrowsInBody(LivingEntity entity) {
        return state(entity).arrows;
    }

    private static EntityEquipment snapshotEquipment(LivingEntity holder) {
        var owner = new java.lang.ref.WeakReference<>(holder);
        var chances = new DropChances();
        Map<EquipmentSlot, ItemStack> items = Collections.synchronizedMap(new EnumMap<>(EquipmentSlot.class));
        var armor = List.of(EquipmentSlot.FEET, EquipmentSlot.LEGS, EquipmentSlot.CHEST, EquipmentSlot.HEAD);
        return RustWorld.adapter(EntityEquipment.class, (proxy, method, args) -> {
            String name = method.getName();
            return switch (name) {
                case "getHolder" -> owner.get();
                case "getArmorContents" -> {
                    synchronized (items) {
                        yield armor.stream().map(slot -> equipmentItem(items, slot)).toArray(ItemStack[]::new);
                    }
                }
                case "setArmorContents" -> {
                    var contents = (ItemStack[]) args[0];
                    synchronized (items) {
                        for (int i = 0; i < armor.size(); i++) {
                            setEquipmentItem(items, armor.get(i), contents == null || i >= contents.length ? null : contents[i]);
                        }
                    }
                    yield null;
                }
                case "clear" -> { items.clear(); yield null; }
                default -> {
                    if (name.endsWith("DropChance")) yield chances.invoke(name, args);
                    var slot = switch (name) {
                        case "getItem", "setItem" -> (EquipmentSlot) Objects.requireNonNull(args[0], "slot");
                        case "getItemInHand", "setItemInHand", "getItemInMainHand", "setItemInMainHand" -> EquipmentSlot.HAND;
                        case "getItemInOffHand", "setItemInOffHand" -> EquipmentSlot.OFF_HAND;
                        case "getHelmet", "setHelmet" -> EquipmentSlot.HEAD;
                        case "getChestplate", "setChestplate" -> EquipmentSlot.CHEST;
                        case "getLeggings", "setLeggings" -> EquipmentSlot.LEGS;
                        case "getBoots", "setBoots" -> EquipmentSlot.FEET;
                        default -> throw new IllegalArgumentException(name);
                    };
                    if (name.startsWith("get")) yield equipmentItem(items, slot);
                    setEquipmentItem(items, slot, (ItemStack) args[name.equals("setItem") ? 1 : 0]);
                    yield null;
                }
            };
        });
    }

    private static ItemStack equipmentItem(Map<EquipmentSlot, ItemStack> items, EquipmentSlot slot) {
        var item = items.get(slot);
        return item == null ? ItemStack.empty() : item.clone();
    }

    private static void setEquipmentItem(Map<EquipmentSlot, ItemStack> items, EquipmentSlot slot, ItemStack item) {
        if (item == null || item.isEmpty()) items.remove(slot);
        else items.put(slot, item.clone());
    }

    static final class DropChances {
        private final EnumMap<EquipmentSlot, Float> chances = new EnumMap<>(EquipmentSlot.class);

        synchronized Object invoke(String method, Object[] args) {
            var slot = switch (method) {
                case "getDropChance", "setDropChance" -> (EquipmentSlot) args[0];
                case "getHelmetDropChance", "setHelmetDropChance" -> EquipmentSlot.HEAD;
                case "getChestplateDropChance", "setChestplateDropChance" -> EquipmentSlot.CHEST;
                case "getLeggingsDropChance", "setLeggingsDropChance" -> EquipmentSlot.LEGS;
                case "getBootsDropChance", "setBootsDropChance" -> EquipmentSlot.FEET;
                case "getItemInMainHandDropChance", "setItemInMainHandDropChance",
                     "getItemInHandDropChance", "setItemInHandDropChance" -> EquipmentSlot.HAND;
                case "getItemInOffHandDropChance", "setItemInOffHandDropChance" -> EquipmentSlot.OFF_HAND;
                default -> throw new IllegalArgumentException(method);
            };
            Objects.requireNonNull(slot, "slot");
            if (method.startsWith("get")) return chances.getOrDefault(slot, 0.085F);
            float chance = (float) args[args.length - 1];
            if (!(chance >= 0.0F) || !Float.isFinite(chance)) {
                throw new IllegalArgumentException("Drop chance must be finite and nonnegative");
            }
            chances.put(slot, chance);
            return null;
        }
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
        var key = net.minecraft.world.entity.ai.attributes.Attributes.ATTACK_DAMAGE;
        double base = defaultAttribute(entity, key, 0);
        var equipment = entity.getEquipment();
        if (equipment == null) return base;
        var hand = CraftItemStack.asNMSCopy(equipment.getItemInMainHand());
        var modifiers = hand.getOrDefault(net.minecraft.core.component.DataComponents.ATTRIBUTE_MODIFIERS,
            net.minecraft.world.item.component.ItemAttributeModifiers.EMPTY);
        return modifiers.compute(key, base, net.minecraft.world.entity.EquipmentSlot.MAINHAND);
    }

    static double defaultMaxHealth(LivingEntity entity) {
        return defaultAttribute(entity, net.minecraft.world.entity.ai.attributes.Attributes.MAX_HEALTH, 20.0);
    }

    private static double defaultAttribute(LivingEntity entity,
            net.minecraft.core.Holder<net.minecraft.world.entity.ai.attributes.Attribute> key, double fallback) {
        @SuppressWarnings("unchecked")
        var livingType = (net.minecraft.world.entity.EntityType<? extends net.minecraft.world.entity.LivingEntity>) type(entity);
        var defaults = net.minecraft.world.entity.ai.attributes.DefaultAttributes.getSupplier(livingType);
        return defaults != null && defaults.hasAttribute(key) ? defaults.getBaseValue(key) : fallback;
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
        var hit = world.rayTraceEntities(from, direction, distance, 0, filter);
        if (ignoreBlocks || hit == null) return hit;
        var block = world.rayTraceBlocks(from, direction, distance, FluidCollisionMode.NEVER, false);
        return block == null || from.toVector().distanceSquared(hit.getHitPosition())
            < from.toVector().distanceSquared(block.getHitPosition()) ? hit : null;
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
