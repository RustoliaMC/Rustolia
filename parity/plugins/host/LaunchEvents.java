import com.destroystokyo.paper.event.entity.ThrownEggHatchEvent;
import com.destroystokyo.paper.event.player.PlayerLaunchProjectileEvent;
import io.netty.buffer.Unpooled;
import io.netty.handler.codec.DecoderException;
import io.papermc.paper.event.player.PlayerItemCooldownEvent;
import java.nio.ByteBuffer;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.EggItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemCooldowns;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.alchemy.Potions;
import org.bukkit.Location;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.inventory.CraftItemType;
import org.bukkit.craftbukkit.potion.CraftPotionUtil;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.entity.Egg;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.entity.Projectile;
import org.bukkit.entity.ThrowableProjectile;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.event.player.PlayerEggThrowEvent;
import org.bukkit.inventory.ItemType;
import org.bukkit.potion.PotionEffect;
import org.bukkit.util.Vector;

/** All events at launch or at impact share the current projectile proxy.
 * The launch happens before insertion and hand debit. */
final class LaunchEvents {
    static final ThreadLocal<Projectile> current = new ThreadLocal<>();

    // Both the Craft mocks and the dispenser proxies share this state across
    // the pre-launch and launch events. Unedited fields retain native defaults.
    static final class Edits {
        final Vector motion;
        double damage = 2;
        boolean critical, incendiary = true;
        int pickup = 1, pierce;
        float radius = 1;
        boolean arrowEdited, fireballEdited, motionEdited, pierceEdited;

        Edits(Vector motion) { this.motion = motion; }

        Object property(String method, Object[] args) {
            return switch (method) {
                case "getVelocity", "getPower", "getDirection", "getAcceleration" -> motion.clone();
                case "setVelocity", "setPower", "setAcceleration", "setDirection" -> {
                    var next = ((Vector) java.util.Objects.requireNonNull(args[0])).clone();
                    next.checkFinite();
                    if (method.equals("setDirection") && !next.isZero()) next.normalize().multiply(motion.length());
                    next.checkFinite();
                    motion.copy(next);
                    motionEdited = true;
                    yield null;
                }
                case "getDamage" -> damage;
                case "setDamage" -> {
                    double value = (double) args[0];
                    if (!Double.isFinite(value) || value < 0) throw new IllegalArgumentException("Invalid damage");
                    damage = value;
                    arrowEdited = true;
                    yield null;
                }
                case "isCritical" -> critical;
                case "setCritical" -> { critical = (boolean) args[0]; arrowEdited = true; yield null; }
                case "getPierceLevel" -> pierce;
                case "setPierceLevel" -> {
                    int level = (int) args[0];
                    if (level < 0 || level > 127) throw new IllegalArgumentException("Invalid pierce level");
                    pierce = level;
                    pierceEdited = true;
                    arrowEdited = true;
                    yield null;
                }
                case "getPickupStatus" -> org.bukkit.entity.AbstractArrow.PickupStatus.values()[pickup];
                case "setPickupStatus" -> {
                    if (args[0] == null) throw new IllegalArgumentException("Missing pickup status");
                    pickup = ((org.bukkit.entity.AbstractArrow.PickupStatus) args[0]).ordinal();
                    arrowEdited = true;
                    yield null;
                }
                case "isIncendiary" -> incendiary;
                case "setIsIncendiary" -> { incendiary = (boolean) args[0]; fireballEdited = true; yield null; }
                case "getYield" -> radius;
                case "setYield" -> {
                    float value = (float) args[0];
                    if (!Float.isFinite(value) || value < 0) throw new IllegalArgumentException("Invalid yield");
                    radius = value;
                    fireballEdited = true;
                    yield null;
                }
                default -> throw new UnsupportedOperationException(method);
            };
        }

        static boolean handles(String method) {
            return switch (method) {
                case "getVelocity", "setVelocity", "getDirection", "setDirection", "getAcceleration", "setAcceleration",
                    "getPower", "setPower", "isIncendiary", "setIsIncendiary", "getYield", "setYield",
                    "getDamage", "setDamage", "getPickupStatus", "setPickupStatus", "isCritical", "setCritical",
                    "getPierceLevel", "setPierceLevel" -> true;
                default -> false;
            };
        }

        org.mockito.MockSettings settings() {
            return EntityAdapterDefaults.mockSettings().defaultAnswer(call -> handles(call.getMethod().getName())
                ? property(call.getMethod().getName(), call.getArguments()) : EntityAdapterDefaults.mockDefault(call));
        }

        String reply(String decision) {
            if (decision.equals("allow") && !motionEdited && !arrowEdited && !fireballEdited) return decision;
            String result = (decision.equals("allow") ? "velocity" : decision)
                + " " + motion.getX() + " " + motion.getY() + " " + motion.getZ();
            if (arrowEdited) return result + " arrow " + damage + " " + critical + " " + pickup + " " + (pierceEdited ? pierce : "-");
            if (fireballEdited) return result + " fireball " + radius + " " + incendiary;
            return result;
        }
    }

    // Unowned non-player projectiles use a zero UUID in fixed-width snapshots.
    static java.util.UUID ownerId(java.util.UUID id) {
        return id != null && id.getMostSignificantBits() == 0 && id.getLeastSignificantBits() == 0 ? null : id;
    }

    static boolean impact(int action) {
        return action == 56 || action == 57 || action == 60 || action == 62 || action == 63 || action == 67 || action == 69 || action == 118 || action == 165;
    }

    static boolean validLength(int length) {
        return length > 76 && length <= 256 * 1024;
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length, int action) {
        return dispatch(host, player, data, length, action, null);
    }

    static String dispense(LiveHost host, org.bukkit.block.Block block, RegistryFriendlyByteBuf input) {
        var bytes = new byte[input.readableBytes()];
        input.readBytes(bytes);
        var source = org.mockito.Mockito.mock(org.bukkit.craftbukkit.projectiles.CraftBlockProjectileSource.class,
            org.mockito.Mockito.withSettings().stubOnly());
        org.mockito.Mockito.when(source.getBlock()).thenReturn(block);
        return dispatch(host, null, bytes, bytes.length, 164, source);
    }

    private static String dispatch(LiveHost host, Player player, byte[] data, int length, int action,
                                   org.bukkit.projectiles.BlockProjectileSource dispenser) {
        boolean impact = impact(action) || action == 170 || action == 192 || action == 199 || action == 205 || action == 226;
        boolean automated = action == 164;
        boolean framed = impact || automated;
        if (!framed && action != 55) return "cancel";
        if (!validLength(length) || data.length < length || current.get() != null) return "cancel";
        if (player == null ? !framed : automated || !host.ownsEntity(player)) return "cancel";
        var world = framed ? LiveHost.captured(host).world : player.getWorld();
        if (player != null && player.getWorld() != world) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int id = input.readInt();
            var uuid = input.readUUID();
            double x = input.readDouble(), y = input.readDouble(), z = input.readDouble();
            var velocity = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
            float yaw = input.readFloat(), pitch = input.readFloat();
            var location = new Location(world, x, y, z, yaw, pitch);
            location.checkFinite();
            velocity.checkFinite();
            if (id <= 0 || (player != null && id == player.getEntityId())
                || !host.owns(world, location.getBlockX() >> 4, location.getBlockZ() >> 4)) return "cancel";
            int ticks = framed ? input.readInt() : 0;
            byte count = framed ? input.readByte() : 0;
            int flags = framed ? input.readUnsignedByte() : 0;
            var owner = !framed ? player.getUniqueId() : (flags & 2) != 0 ? ownerId(input.readUUID()) : null;
            var ranged = (flags & 4) != 0 ? MobSnapshot.read(host, input.readInt(), input, 0, null, null, world) : null;
            if (ranged != null && (player != null || !framed || ranged.isDead()
                || !ranged.getUniqueId().equals(owner))) return "cancel";
            // Only egg impacts carry a hatch count. Potion impacts use this
            // byte to separate the two callbacks around actual block edits.
            int phase = action == 57 || action == 60 ? count : 0;
            if (impact && (ticks < (action == 118 || action == 165 || action == 192 ? 0 : 1) || flags > 15
                || (action == 56 ? count != 0 && count != 1 && count != 4
                                 : count != phase || phase < 0 || phase > 2)
                || (player != null && !player.getUniqueId().equals(owner)))) return "cancel";
            if (automated && (ticks != 0 || count != 0 || (flags != 0 && flags != 2 && flags != 6 && flags != 14))) return "cancel";
            boolean spit = (flags & 8) != 0;
            if (spit && (player != null || dispenser != null)) return "cancel";
            var held = spit ? ItemStack.EMPTY : ItemStack.STREAM_CODEC.decode(input);
            if ((action == 55 || action == 56) && input.isReadable()) return "cancel";
            EntityType type;
            boolean wind = held.is(Items.WIND_CHARGE);
            int charge = wind && framed ? input.readUnsignedByte() : 0;
            if (charge > 2 || charge == 2 && (player != null || owner == null)) return "cancel";
            var breeze = charge == 2 ? MobSnapshot.read(host, input.readInt(), input, 0, null, null, world) : null;
            if (breeze != null && (breeze.getType() != EntityType.BREEZE || !breeze.getUniqueId().equals(owner)
                || breeze.isDead())) return "cancel";
            if (ranged != null && !(ranged instanceof org.bukkit.entity.Witch && held.is(Items.SPLASH_POTION)
                || ranged instanceof org.bukkit.entity.Snowman && held.is(Items.SNOWBALL)
                || spit && ranged instanceof org.bukkit.entity.Llama)) return "cancel";
            if (automated && (input.isReadable() || owner != null && breeze == null && ranged == null)) return "cancel";
            if (spit) type = EntityType.LLAMA_SPIT;
            else if (wind) type = charge == 0 ? EntityType.WIND_CHARGE : EntityType.BREEZE_WIND_CHARGE;
            else if (dispenser != null && held.is(Items.TIPPED_ARROW)) type = EntityType.ARROW;
            else if (dispenser != null && held.is(Items.SPECTRAL_ARROW)) type = EntityType.SPECTRAL_ARROW;
            else if (dispenser != null && held.is(Items.FIREWORK_ROCKET)) type = EntityType.FIREWORK_ROCKET;
            else if (automated && held.is(Items.ARROW)) type = EntityType.ARROW;
            else if (automated && held.is(Items.FIRE_CHARGE)) type = EntityType.SMALL_FIREBALL;
            else if (held.is(Items.SNOWBALL)) type = EntityType.SNOWBALL;
            else if (held.is(Items.ENDER_PEARL)) type = EntityType.ENDER_PEARL;
            else if (held.is(Items.EXPERIENCE_BOTTLE)) type = EntityType.EXPERIENCE_BOTTLE;
            else if (held.is(Items.SPLASH_POTION)) type = EntityType.SPLASH_POTION;
            else if (held.is(Items.LINGERING_POTION)) type = EntityType.LINGERING_POTION;
            else if (held.getItem() instanceof EggItem) type = EntityType.EGG;
            else return "cancel";
            if (framed && !spit && held.getCount() != 1) return "cancel";
            if (action == 56 && type != EntityType.EGG) return "cancel";
            if (action == 57 && type != EntityType.SPLASH_POTION) return "cancel";
            if (action == 60 && type != EntityType.LINGERING_POTION) return "cancel";
            if (action == 62 && type != EntityType.EXPERIENCE_BOTTLE) return "cancel";

            var removed = new java.util.concurrent.atomic.AtomicBoolean();
            var edits = new Edits(velocity);
            Projectile shot = RustWorld.adapter(type.getEntityClass().asSubclass(Projectile.class),
                (proxy, method, args) -> Edits.handles(method.getName()) ? edits.property(method.getName(), args)
                    : switch (method.getName()) {
                    case "getEntityId" -> id;
                    case "getUniqueId" -> uuid;
                    case "getShooter" -> dispenser != null ? dispenser : ranged != null ? ranged : breeze != null ? breeze : player;
                    case "getEntitySpawnReason" -> automated && dispenser == null && breeze == null && ranged == null
                        ? org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.OMINOUS_ITEM_SPAWNER
                        : org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.DEFAULT;
                    case "getOwnerUniqueId", "getSpawningEntity" -> owner;
                    case "getGlowingTicks" -> 200;
                    case "getFireworkMeta" -> CraftItemStack.asBukkitCopy(held).getItemMeta();
                    case "getAttachedTo" -> null;
                    case "getItem", "getItemStack" -> CraftItemStack.asBukkitCopy(held.copyWithCount(1));
                    case "isInBlock" -> false;
                    case "hasCustomEffects" -> !held.getOrDefault(DataComponents.POTION_CONTENTS,
                        PotionContents.EMPTY).customEffects().isEmpty();
                    case "getWeapon" -> null;
                    case "getKnockbackStrength" -> 0;
                    case "getCustomEffects" -> held.getOrDefault(DataComponents.POTION_CONTENTS,
                        PotionContents.EMPTY).customEffects().stream().map(CraftPotionUtil::toBukkit).toList();
                    case "getBasePotionType" -> held.getOrDefault(DataComponents.POTION_CONTENTS, PotionContents.EMPTY)
                        .potion().map(org.bukkit.craftbukkit.potion.CraftPotionType::minecraftHolderToBukkit).orElse(null);
                    case "getPotionMeta" -> CraftItemStack.getItemMeta(held,
                        type == EntityType.LINGERING_POTION ? ItemType.LINGERING_POTION : ItemType.SPLASH_POTION);
                    case "getEffects" -> {
                        var effects = new java.util.ArrayList<PotionEffect>();
                        var contents = held.getOrDefault(DataComponents.POTION_CONTENTS, PotionContents.EMPTY);
                        for (var effect : contents.getAllEffects()) effects.add(CraftPotionUtil.toBukkit(effect));
                        yield java.util.List.copyOf(effects);
                    }
                    case "getType" -> type;
                    case "getWorld" -> world;
                    case "isInWorld", "isValid" -> impact && current.get() == proxy && !removed.get();
                    case "hasLeftShooter" -> (flags & 1) != 0;
                    case "hasBeenShot" -> impact;
                    case "isOnGround" -> false;
                    case "isDead" -> removed.get();
                    case "remove" -> { removed.set(true); yield null; }
                    case "getTicksLived" -> ticks;
                    case "getX" -> x;
                    case "getY" -> y;
                    case "getZ" -> z;
                    case "getYaw" -> yaw;
                    case "getPitch" -> pitch;
                    case "getLocation" -> {
                        if (args == null) yield location.clone();
                        var target = (Location) args[0];
                        if (target == null) yield null;
                        target.setWorld(world);
                        target.setYaw(yaw);
                        target.setPitch(pitch);
                        yield target.set(x, y, z);
                    }
                    default -> EntityAdapterDefaults.read(proxy, method, args);
                });
            if (phase != 0 || action == 67) {
                if ((type != EntityType.SPLASH_POTION && type != EntityType.LINGERING_POTION)
                    || !held.getOrDefault(DataComponents.POTION_CONTENTS, PotionContents.EMPTY).is(Potions.WATER)) return "cancel";
                if (phase != SplashEvents.WATER) shot = SplashEvents.resume((ThrowableProjectile) shot, phase == SplashEvents.POTION);
            }
            current.set(shot);
            if (automated) {
                var event = new ProjectileLaunchEvent(shot);
                host.manager.callEvent(event);
                return event.isCancelled() || removed.get() ? "cancel" : edits.reply("allow");
            }
            if (action == 165) {
                if (!wind || input.readableBytes() != 4) return "cancel";
                float radius = input.readFloat();
                if (!(radius >= 0 && radius <= 6)) return "cancel";
                var event = new org.bukkit.event.entity.ExplosionPrimeEvent(shot, radius, false);
                host.manager.callEvent(event);
                return event.isCancelled() || event.getFire() || removed.get() ? "cancel" : "radius " + event.getRadius();
            }
            if (action == 118) return gateway(host, shot, input);
            if (action == 56) return hatch(host, player, (Egg) shot, count);
            if (action == 67 || action == 170) return EnvironmentEvents.change(host, shot, input.nioBuffer());
            if (action == 192) return PortalEvents.projectile(host, shot, input.nioBuffer());
            if (action == 199) return DecorationEvents.projectile(host, shot, input);
            if (action == 205) return TntEvents.projectile(host, shot, input.nioBuffer());
            if (action == 226) return FireEvents.projectile(host, shot, input.nioBuffer());
            if (impact) return SplashEvents.dispatch(host, shot, input, action, phase);
            var use = new PlayerLaunchProjectileEvent(player, CraftItemStack.asBukkitCopy(held), shot);
            host.manager.callEvent(use);
            if (use.isCancelled() || removed.get()) return "cancel";
            var launch = new ProjectileLaunchEvent(shot);
            host.manager.callEvent(launch);
            // Hand edits have no safe counterpart in this launch contract.
            if (launch.isCancelled() || removed.get()
                || !ItemStack.matches(held, CraftItemStack.asNMSCopy(use.getItemStack()))) return "cancel";
            return edits.reply(use.shouldConsume() ? "consume" : "keep");
        } catch (IndexOutOfBoundsException | IllegalArgumentException | DecoderException malformed) {
            return "cancel";
        } finally {
            current.remove();
            input.release();
        }
    }

    private static String gateway(LiveHost host, Projectile shot, RegistryFriendlyByteBuf input) {
        var world = shot.getWorld();
        int x = input.readInt(), y = input.readInt(), z = input.readInt();
        int stage = input.readUnsignedByte();
        if (stage > 2 || input.readableBytes() != (stage == 2 ? 24 : 0)
            || y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4)) return "cancel";
        var block = world.getBlockAt(x, y, z);
        if (block.getType() != org.bukkit.Material.END_GATEWAY) return "cancel";
        if (stage < 2) {
            var inside = new io.papermc.paper.event.entity.EntityInsideBlockEvent(shot, block);
            host.manager.callEvent(inside);
            if (inside.isCancelled() || shot.isDead()) return "cancel";
            if (stage == 0) return "allow";
            var enter = new org.bukkit.event.entity.EntityPortalEnterEvent(shot,
                new Location(world, x, y, z), org.bukkit.PortalType.END_GATEWAY);
            host.manager.callEvent(enter);
            return enter.isCancelled() || shot.isDead() ? "cancel" : "allow";
        }
        var from = shot.getLocation();
        boolean pearl = shot.getType() == EntityType.ENDER_PEARL;
        float yaw = pearl ? 0 : from.getYaw(), pitch = pearl ? 0 : from.getPitch();
        var target = new Location(world, input.readDouble(), input.readDouble(), input.readDouble(), yaw, pitch);
        target.checkFinite();
        var teleport = new io.canvasmc.canvas.event.EntityTeleportAsyncEvent(shot, from, target,
            org.bukkit.event.player.PlayerTeleportEvent.TeleportCause.END_GATEWAY);
        host.manager.callEvent(teleport);
        var to = teleport.getTo();
        if (teleport.isCancelled() || shot.isDead() || to == null || (to.getWorld() != null && to.getWorld() != world)
            || to.getYaw() != yaw || to.getPitch() != pitch) return "cancel";
        to.checkFinite();
        return "to " + to.getX() + " " + to.getY() + " " + to.getZ();
    }

    // ServerItemCooldowns.addCooldown(ItemStack, int) fires the item subclass
    // once. Listeners for the group event share that same handler list.
    static String cooldown(LiveHost host, Player player, byte[] data, int length) {
        if (length < 8 || length > 8 + 32767 || data.length < length || !host.ownsEntity(player)) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        int item = input.getInt(), ticks = input.getInt();
        Item material = Item.byId(item);
        if (material == null || material == Items.AIR || Item.getId(material) != item || ticks < 0) return "cancel";
        var group = length == 8 ? new ItemCooldowns().getCooldownGroup(material.getDefaultInstance())
            : net.minecraft.resources.Identifier.tryParse(new String(data, 8, length - 8, java.nio.charset.StandardCharsets.US_ASCII));
        if (group == null) return "cancel";
        var event = new PlayerItemCooldownEvent(player, CraftItemType.minecraftToBukkit(material),
            CraftNamespacedKey.fromMinecraft(group), ticks);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "cooldown " + event.getCooldown();
    }

    private static String hatch(LiveHost host, Player player, Egg egg, byte count) {
        boolean hatching = count != 0;
        var type = EntityType.CHICKEN;
        if (player != null) {
            var event = new PlayerEggThrowEvent(player, egg, hatching, count, type);
            host.manager.callEvent(event);
            hatching = event.isHatching();
            count = hatching ? event.getNumHatches() : 0;
            type = event.getHatchingType();
        }
        var event = new ThrownEggHatchEvent(egg, hatching, count, type);
        host.manager.callEvent(event);
        // Never substitute a chicken for a requested unsupported mob.
        int children = event.isHatching() && event.getHatchingType() == EntityType.CHICKEN
            ? Math.max(0, event.getNumHatches()) : 0;
        return "hatch " + children;
    }
}
