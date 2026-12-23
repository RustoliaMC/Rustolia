import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.UUID;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.alchemy.Potions;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.effect.MobEffects;
import org.bukkit.Color;
import org.bukkit.Location;
import org.bukkit.Particle;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.potion.CraftPotionType;
import org.bukkit.craftbukkit.potion.CraftPotionUtil;
import org.bukkit.entity.AreaEffectCloud;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.entity.ThrownPotion;
import org.bukkit.event.entity.AreaEffectCloudApplyEvent;
import org.bukkit.event.entity.LingeringPotionSplashEvent;

/** The initial cloud is detached. Only stock cloud parameters are supported
 * by the native tick and save paths. */
final class CloudEvents {
    static final ThreadLocal<AreaEffectCloud> current = new ThreadLocal<>();
    private final AreaEffectCloud cloud;
    private final boolean empty;
    private boolean removed;

    static CloudEvents read(LiveHost host, ThrownPotion shot, RegistryFriendlyByteBuf input) {
        if (input.readableBytes() != 44 || current.get() != null) return null;
        int id = input.readInt();
        var uuid = input.readUUID();
        var pos = new Location(shot.getWorld(), input.readDouble(), input.readDouble(), input.readDouble());
        pos.checkFinite();
        if (id <= 0 || id == shot.getEntityId() || uuid.equals(shot.getUniqueId())
            || !host.owns(shot.getWorld(), pos.getBlockX() >> 4, pos.getBlockZ() >> 4)) return null;
        var contents = CraftItemStack.asNMSCopy(shot.getItem())
            .getOrDefault(DataComponents.POTION_CONTENTS, PotionContents.EMPTY);
        var source = shot.getShooter() instanceof Player player ? player : null;
        return new CloudEvents(id, uuid, pos, 0, 3.0F, contents, source,
            source == null ? null : source.getUniqueId(), false, false, false, false);
    }

    static AreaEffectCloud perchedFlame(int id, UUID uuid, Location pos, LivingEntity dragon) {
        var contents = PotionContents.EMPTY.withEffectAdded(new MobEffectInstance(MobEffects.INSTANT_DAMAGE));
        return new CloudEvents(id, uuid, pos, 0, 5F, contents, dragon,
            dragon.getUniqueId(), true, false, false, false).cloud;
    }

    static AreaEffectCloud fireballImpact(int id, UUID uuid, Location pos, LivingEntity source, UUID owner) {
        var contents = PotionContents.EMPTY.withEffectAdded(new MobEffectInstance(MobEffects.INSTANT_DAMAGE, 1, 1));
        return new CloudEvents(id, uuid, pos, 0, 3F, contents, source, owner, true, true, false, false).cloud;
    }

    private CloudEvents(int id, UUID uuid, Location pos, int age, float radius, PotionContents contents,
                        LivingEntity source, UUID owner, boolean breath, boolean fireball, boolean creeper,
                        boolean partial) {
        empty = !contents.hasEffects();
        var custom = contents.customEffects().stream().map(CraftPotionUtil::toBukkit).toList();
        cloud = RustWorld.adapter(AreaEffectCloud.class, (proxy, method, args) -> switch (method.getName()) {
            case "getType" -> EntityType.AREA_EFFECT_CLOUD;
            case "getEntityId" -> id;
            case "getUniqueId" -> uuid;
            case "getSource" -> source;
            case "getOwnerUniqueId" -> owner;
            case "isValid", "isInWorld" -> age > 0 && current.get() == proxy;
            case "hasCustomEffects" -> partial || creeper || !custom.isEmpty();
            case "hasCustomEffect", "getCustomEffects", "getColor" -> {
                // Per-player effect deliveries carry the source identity only.
                // The owner callback has the full captured list.
                if ((creeper && empty) || (partial && (!method.getName().equals("getColor")
                    || contents.customColor().isEmpty()))) throw new UnsupportedOperationException(method.toString());
                yield switch (method.getName()) {
                    case "hasCustomEffect" -> custom.stream().anyMatch(e -> e.getType().equals(args[0]));
                    case "getCustomEffects" -> custom;
                    default -> Color.fromRGB(contents.getColor() & 0x00ffffff);
                };
            }
            case "getBasePotionType" -> contents.potion().map(CraftPotionType::minecraftHolderToBukkit).orElse(null);
            case "getParticle" -> breath ? Particle.DRAGON_BREATH : Particle.ENTITY_EFFECT;
            case "getRadius" -> radius;
            case "getRadiusOnUse" -> breath ? 0F : -0.5F;
            case "getRadiusPerTick" -> fireball ? 4F / 600 : breath ? 0F : creeper ? -2.5F / 300 : -3F / 600;
            case "getDuration" -> breath && !fireball ? 200 : creeper ? 300 : 600;
            case "getDurationOnUse" -> 0;
            case "getTicksLived" -> age;
            case "getWaitTime" -> breath ? 20 : 10;
            case "getReapplicationDelay" -> 20;
            case "getWorld" -> pos.getWorld();
            case "getX" -> pos.getX();
            case "getY" -> pos.getY();
            case "getZ" -> pos.getZ();
            case "getLocation" -> {
                if (args == null) yield pos.clone();
                var target = (Location) args[0];
                if (target == null) yield null;
                target.setWorld(pos.getWorld());
                target.setYaw(0);
                target.setPitch(0);
                yield target.set(pos.getX(), pos.getY(), pos.getZ());
            }
            case "remove" -> {
                if (age > 0) throw new UnsupportedOperationException(method.toString());
                removed = true;
                yield null;
            }
            case "isDead" -> removed;
            default -> EntityAdapterDefaults.read(proxy, method, args);
        });
    }

    static boolean validLength(int length) {
        return length >= 59 && length <= 81 + 256 * (10 + Integer.BYTES);
    }

    /** The same owner snapshot supplies both application and effect events. */
    static AreaEffectCloud active(LiveHost host, Player source, ByteBuffer input, World world) {
        if (input.remaining() < 57 || current.get() != null) return null;
        int id = input.getInt();
        var uuid = new UUID(input.getLong(), input.getLong());
        var pos = new Location(world, input.getDouble(), input.getDouble(), input.getDouble());
        pos.checkFinite();
        int age = input.getInt();
        float radius = input.getFloat();
        int key = input.getInt();
        var potion = key == -1 ? null : BuiltInRegistries.POTION.get(key).orElse(null);
        int flags = input.get();
        int present = flags & 1;
        boolean breath = flags == 3;
        boolean extra = (flags & 8) != 0;
        boolean colored = (flags & 16) != 0;
        boolean partial = (flags & 32) != 0;
        boolean creeper = key == -1 && !extra && !partial;
        if (creeper) {
            if ((flags != 5 && flags != 1) || source != null || age >= 310 || !(radius >= 0.5F && radius <= 2.5F)) return null;
        } else if ((key != -1 && potion == null) || (extra && partial)
            || (!breath && (flags & ~(1 | 8 | 16 | 32)) != 0)) return null;
        if (id <= 0 || age < 10 || age % 5 != 0 || input.remaining() < 16 * present
            || !host.owns(world, pos.getBlockX() >> 4, pos.getBlockZ() >> 4)) return null;
        boolean fireball = breath && potion == Potions.STRONG_HARMING;
        var contents = potion == null ? PotionContents.EMPTY : new PotionContents(potion);
        if (breath) {
            if (source != null || world.getEnvironment() != World.Environment.THE_END
                || (!fireball && potion != Potions.HARMING) || age < 20 || age >= (fireball ? 620 : 220)
                || !(radius >= 0F && radius <= (fireball ? 7.001F : 5F))) return null;
            contents = PotionContents.EMPTY.withEffectAdded(fireball
                ? new MobEffectInstance(MobEffects.INSTANT_DAMAGE, 1, 1)
                : new MobEffectInstance(MobEffects.INSTANT_DAMAGE));
        } else if (!(radius >= 0.5F && radius <= 3F)) return null;
        var owner = present == 1 ? new UUID(input.getLong(), input.getLong()) : null;
        if (source != null && (!source.getUniqueId().equals(owner) || !host.ownsEntity(source)
            || source.getWorld() != world)) return null;
        if (colored) {
            if (input.remaining() < Integer.BYTES) return null;
            contents = new PotionContents(contents.potion(), java.util.Optional.of(input.getInt()),
                contents.customEffects(), contents.customName());
        }
        if (flags == 5 || extra) {
            if (input.remaining() < 2) return null;
            int count = Short.toUnsignedInt(input.getShort());
            if (count == 0 || count > (extra ? 16 : 256) || input.remaining() < 10 * count) return null;
            for (int i = 0; i < count; ++i) {
                var effect = BuiltInRegistries.MOB_EFFECT.get(input.getInt());
                int duration = input.getInt(), amplifier = Byte.toUnsignedInt(input.get()), bits = input.get();
                if (effect.isEmpty() || duration < -1 || (bits & ~7) != 0) return null;
                contents = contents.withEffectAdded(new MobEffectInstance(effect.get(), duration, amplifier,
                    (bits & 1) != 0, (bits & 2) != 0, (bits & 4) != 0));
            }
        }
        var state = new CloudEvents(id, uuid, pos, age, radius, contents, source, owner, breath, fireball,
            creeper, partial);
        return state.empty && !creeper && !partial ? null : state.cloud;
    }

    /** Only local players have live handles. Mobs are retained by the
     * simulation unless a listener cancels the entire application. */
    static String apply(LiveHost host, Player source, byte[] data, int length) {
        if (!validLength(length) || data.length < length) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        var cloud = active(host, source, input, LiveHost.captured(host).world);
        if (cloud == null || input.remaining() < 2) return "cancel";
        int size = Short.toUnsignedInt(input.getShort());
        if (size > 256 || input.remaining() != size * Integer.BYTES) return "cancel";
        var online = new HashMap<Integer, Player>();
        for (var player : host.onlinePlayers()) online.put(player.getEntityId(), player);
        var targets = new ArrayList<LivingEntity>();
        var eligible = new IdentityHashMap<LivingEntity, Integer>();
        for (int i = 0; i < size; i++) {
            var player = online.remove(input.getInt());
            if (player != null && player.getWorld() == cloud.getWorld() && host.ownsEntity(player)) {
                targets.add(player);
                eligible.put(player, player.getEntityId());
            }
        }
        var event = new AreaEffectCloudApplyEvent(cloud, targets);
        current.set(cloud);
        try {
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            var result = new StringBuilder("targets");
            for (var target : event.getAffectedEntities()) {
                var retained = eligible.remove(target);
                if (retained != null) result.append(' ').append(retained);
            }
            return result.toString();
        } finally {
            current.remove();
        }
    }

    void dispatch(LiveHost host, ThrownPotion shot, Player target, Block block, BlockFace face, StringBuilder result) {
        var event = new LingeringPotionSplashEvent(shot, target, block, face, cloud);
        current.set(cloud);
        try {
            host.manager.callEvent(event);
            boolean create = !event.isCancelled() && !removed && (!empty || event.allowsEmptyCreation());
            result.append(' ').append(!event.isCancelled()).append(' ').append(create);
        } finally {
            current.remove();
        }
    }
}
