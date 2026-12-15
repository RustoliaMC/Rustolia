import io.netty.buffer.Unpooled;
import io.papermc.paper.event.entity.EntityBreakByEntityEvent;
import io.papermc.paper.event.entity.EntityBreakEvent;
import io.papermc.paper.event.player.PlayerItemFrameChangeEvent;
import java.nio.charset.StandardCharsets;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import org.bukkit.Art;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.damage.CraftDamageSource;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.damage.DamageSource;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Hanging;
import org.bukkit.entity.ItemFrame;
import org.bukkit.entity.Painting;
import org.bukkit.entity.Player;
import org.bukkit.entity.Projectile;
import org.bukkit.event.entity.EntityDamageByEntityEvent;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.hanging.HangingBreakByEntityEvent;
import org.bukkit.event.hanging.HangingBreakEvent;
import org.bukkit.event.hanging.HangingPlaceEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.util.Vector;

/** BlockAttachedEntity removal first delivers the legacy Hanging event if applicable. */
final class DecorationEvents {
    static final ThreadLocal<Painting> current = new ThreadLocal<>();
    private record Attachment(Entity actor, int x, int y, int z, ItemStack stack, ItemStack displayed) {}

    static boolean free() {
        return current.get() == null && FrameEvents.current.get() == null && CushionEvents.current.get() == null;
    }

    static void clear() {
        current.remove();
        FrameEvents.current.remove();
        CushionEvents.current.remove();
    }

    static boolean supported(int type) {
        var registry = BuiltInRegistries.ENTITY_TYPE;
        return type == registry.getId(EntityTypes.CUSHION) || type == registry.getId(EntityTypes.PAINTING)
            || type == registry.getId(EntityTypes.ITEM_FRAME) || type == registry.getId(EntityTypes.GLOW_ITEM_FRAME);
    }

    static Entity target(LiveHost host, int id, RegistryFriendlyByteBuf input) {
        var image = read(host, id, input, true);
        return image == null ? null : image.actor();
    }

    private static Attachment read(LiveHost host, int id, RegistryFriendlyByteBuf input, boolean live) {
        var world = LiveHost.captured(host).world;
        var uuid = input.readUUID();
        int type = input.readInt();
        var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
        var motion = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
        at.setYaw(input.readFloat());
        at.setPitch(input.readFloat());
        at.checkFinite();
        motion.checkFinite();
        int x = input.readInt(), y = input.readInt(), z = input.readInt();
        int face = input.readUnsignedByte(), rotation = input.readUnsignedByte();
        int size = input.readUnsignedShort();
        var variant = input.readCharSequence(size, StandardCharsets.US_ASCII).toString();
        var displayed = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
        var stack = ItemStack.STREAM_CODEC.decode(input);
        if (id <= 0 || !supported(type) || face > 5 || rotation > 7 || input.isReadable()
            || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4) || !host.owns(world, x >> 4, z >> 4))
            return null;
        var direction = Direction.from3DDataValue(face);
        var registry = BuiltInRegistries.ENTITY_TYPE;
        Entity actor;
        if (type == registry.getId(EntityTypes.PAINTING)) {
            if (face < 2 || !displayed.isEmpty() || !stack.is(Items.PAINTING)) return null;
            var key = NamespacedKey.fromString(variant);
            Art art = key == null ? null : org.bukkit.Registry.ART.get(key);
            if (art == null) return null;
            var painting = RustWorld.adapter(Painting.class, (proxy, method, args) -> switch (method.getName()) {
                case "getUniqueId" -> uuid;
                case "getEntityId" -> id;
                case "getWorld" -> world;
                case "getServer" -> org.bukkit.Bukkit.getServer();
                case "getType" -> EntityType.PAINTING;
                case "getArt" -> art;
                case "getFacing" -> CraftBlock.notchToBlockFace(direction);
                case "getAttachedFace" -> CraftBlock.notchToBlockFace(direction.getOpposite());
                case "isValid", "isInWorld" -> live && current.get() == proxy;
                case "isDead" -> false;
                case "getX" -> at.getX();
                case "getY" -> at.getY();
                case "getZ" -> at.getZ();
                case "getYaw" -> at.getYaw();
                case "getPitch" -> at.getPitch();
                case "getVelocity" -> motion.clone();
                case "getLocation" -> {
                    if (args == null) yield at.clone();
                    var dest = (Location) args[0];
                    if (dest == null) yield null;
                    dest.setWorld(world);
                    dest.setYaw(at.getYaw());
                    dest.setPitch(at.getPitch());
                    yield dest.set(at.getX(), at.getY(), at.getZ());
                }
                default -> throw new UnsupportedOperationException(method.toString());
            });
            current.set(painting);
            actor = painting;
        } else if (type == registry.getId(EntityTypes.CUSHION)) {
            var cushion = CushionEvents.snapshot(host, -1, live, id, uuid, at, motion, stack);
            if (cushion == null) return null;
            CushionEvents.current.set(cushion);
            actor = cushion;
        } else {
            boolean glow = type == registry.getId(EntityTypes.GLOW_ITEM_FRAME);
            if (!stack.is(glow ? Items.GLOW_ITEM_FRAME : Items.ITEM_FRAME)) return null;
            var frame = FrameEvents.snapshot(id, uuid, at, direction, glow, rotation, displayed, live);
            FrameEvents.current.set(frame);
            actor = frame;
        }
        return new Attachment(actor, x, y, z, stack, displayed);
    }

    static String dispatch(LiveHost host, Player actor, byte[] data, int length) {
        if (!free()) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int action = input.readUnsignedByte(), hand = input.readUnsignedByte();
            input.readFloat();
            var image = read(host, input.readInt(), input, action != 0);
            if (image == null || hand > 1 || (action <= 1) != (actor != null)) return "cancel";
            if (action <= 1) {
                if (!(image.actor() instanceof Painting painting) || actor.getWorld() != painting.getWorld()
                    || !host.ownsEntity(actor)) return "cancel";
                if (action == 0) {
                    var event = new HangingPlaceEvent(painting, actor,
                        painting.getWorld().getBlockAt(image.x(), image.y(), image.z()), painting.getFacing(),
                        hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND, CraftItemStack.asBukkitCopy(image.stack()));
                    host.manager.callEvent(event);
                    return event.isCancelled() ? "cancel" : "allow";
                }
                return remove(host, painting, actor, new CraftDamageSource(LifeEvents.source("player_attack",
                    (CraftPlayer) actor)), EntityBreakEvent.RemoveCause.ENTITY);
            }
            return switch (action) {
                case 2 -> remove(host, image.actor(), null, null, EntityBreakEvent.RemoveCause.PHYSICS);
                case 3 -> remove(host, image.actor(), null, null, EntityBreakEvent.RemoveCause.OBSTRUCTION);
                case 6 -> remove(host, image.actor(), null, null, EntityBreakEvent.RemoveCause.EXPLOSION);
                case 7 -> {
                    // HangingEntity.move only fires the legacy event for a piston.
                    if (!(image.actor() instanceof Hanging hanging)) yield "cancel";
                    var event = new HangingBreakEvent(hanging, HangingBreakEvent.RemoveCause.PHYSICS);
                    host.manager.callEvent(event);
                    yield event.isCancelled() ? "cancel" : "allow";
                }
                default -> "cancel";
            };
        } finally {
            clear();
            input.release();
        }
    }

    private static String remove(LiveHost host, Entity actor, Entity damager, DamageSource source,
                                 EntityBreakEvent.RemoveCause cause) {
        boolean cancelled = false;
        if (actor instanceof Hanging hanging) {
            var legacyCause = HangingBreakEvent.RemoveCause.valueOf(cause.name());
            var legacy = damager == null ? new HangingBreakEvent(hanging, legacyCause)
                : new HangingBreakByEntityEvent(hanging, damager, source, legacyCause);
            host.manager.callEvent(legacy);
            cancelled = legacy.isCancelled();
        }
        var event = damager == null ? new EntityBreakEvent(actor, cause)
            : new EntityBreakByEntityEvent(actor, damager, source, cause);
        event.setCancelled(cancelled);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "allow";
    }

    private static DamageSource damage(Projectile shot, Entity shooter) {
        String name = switch (shot.getType()) {
            case ARROW, SPECTRAL_ARROW -> "arrow";
            case TRIDENT -> "trident";
            case SMALL_FIREBALL -> shooter == null ? "unattributed_fireball" : "fireball";
            case WIND_CHARGE, BREEZE_WIND_CHARGE -> "wind_charge";
            case FIREWORK_ROCKET -> "fireworks";
            default -> "thrown";
        };
        var source = new CraftDamageSource(LifeEvents.source(name));
        return RustWorld.adapter(DamageSource.class, (proxy, method, args) -> switch (method.getName()) {
            case "getDirectEntity" -> shot;
            case "getCausingEntity" -> shooter == null ? shot : shooter;
            case "getDamageType" -> source.getDamageType();
            case "getFoodExhaustion" -> source.getFoodExhaustion();
            case "getDamageLocation" -> null;
            case "getSourceLocation" -> shot.getLocation();
            case "isIndirect" -> shooter != null;
            case "scalesWithDifficulty" -> shooter instanceof org.bukkit.entity.Mob;
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }

    static String projectile(LiveHost host, Projectile shot, RegistryFriendlyByteBuf input) {
        if (!free()) return "cancel";
        try {
            int action = input.readUnsignedByte(), hand = input.readUnsignedByte();
            float amount = input.readFloat();
            var image = read(host, input.readInt(), input, true);
            if (action != 4 || hand > 1 || image == null || !Float.isFinite(amount)) return "cancel";
            var shooter = shot.getShooter() instanceof Entity owner ? owner : null;
            var source = damage(shot, shooter);
            if (!(image.actor() instanceof ItemFrame frame) || image.displayed().isEmpty())
                return remove(host, image.actor(), shot, source, EntityBreakEvent.RemoveCause.ENTITY);
            // ItemFrame.hurtServer uses cancelOnZeroDamage=false. An egg
            // or snowball may dislodge the item without breaking the frame.
            var modifiers = new java.util.EnumMap<EntityDamageEvent.DamageModifier, Double>(
                EntityDamageEvent.DamageModifier.class);
            var functions = new java.util.EnumMap<EntityDamageEvent.DamageModifier, com.google.common.base.Function<Double, Double>>(
                EntityDamageEvent.DamageModifier.class);
            modifiers.put(EntityDamageEvent.DamageModifier.BASE, (double) amount);
            functions.put(EntityDamageEvent.DamageModifier.BASE, value -> 0D);
            var event = new EntityDamageByEntityEvent(shot, frame, EntityDamageEvent.DamageCause.PROJECTILE, source,
                modifiers, functions, shot instanceof org.bukkit.entity.AbstractArrow arrow && arrow.isCritical());
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            if (!(shooter instanceof Player player)) return "allow";
            var change = new PlayerItemFrameChangeEvent(player, frame, CraftItemStack.asBukkitCopy(image.displayed()),
                PlayerItemFrameChangeEvent.ItemFrameChangeAction.REMOVE);
            host.manager.callEvent(change);
            if (change.isCancelled()) return "cancel";
            long item = ItemChanges.encode(image.displayed(), change.getItemStack());
            return item < 0 ? "cancel" : "item " + item;
        } finally {
            clear();
        }
    }
}
