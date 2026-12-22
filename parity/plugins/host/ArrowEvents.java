import io.netty.buffer.Unpooled;
import java.nio.ByteBuffer;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicBoolean;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.effect.MobEffects;
import net.minecraft.world.entity.monster.Monster;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftMonster;
import org.bukkit.craftbukkit.entity.CraftPillager;
import org.bukkit.craftbukkit.entity.CraftAbstractArrow;
import org.bukkit.craftbukkit.entity.CraftArrow;
import org.bukkit.craftbukkit.entity.CraftSpectralArrow;
import org.bukkit.craftbukkit.entity.CraftTrident;
import org.bukkit.craftbukkit.entity.CraftDrowned;
import org.bukkit.craftbukkit.entity.CraftLivingEntity;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.entity.CraftSkeleton;
import org.bukkit.craftbukkit.entity.CraftStray;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.potion.CraftPotionUtil;
import org.bukkit.entity.AbstractArrow.PickupStatus;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.ArrowBodyCountChangeEvent;
import org.bukkit.event.entity.EntityCombustByEntityEvent;
import org.bukkit.event.entity.EntityShootBowEvent;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

/** The same projectile and shooter are visible throughout one owner callback.
 * The entity is not yet published during a launch. */
final class ArrowEvents {
    static final ThreadLocal<CraftAbstractArrow> current = new ThreadLocal<>();

    private static CraftMonster archer(LiveHost host, World world, RegistryFriendlyByteBuf input,
                                                   int id, UUID uuid, boolean stray, boolean bogged, boolean parched, boolean pillager, boolean drowned) {
        var actor = MobSnapshot.read(host, id, input, 0, null, null, world);
        boolean piglin = pillager && actor.getType() == EntityType.PIGLIN;
        if (actor.getType() != (drowned ? EntityType.DROWNED : piglin ? EntityType.PIGLIN
            : pillager ? EntityType.PILLAGER : parched ? EntityType.PARCHED : bogged ? EntityType.BOGGED : stray ? EntityType.STRAY : EntityType.SKELETON)
            || !actor.getUniqueId().equals(uuid)) throw new IllegalArgumentException("Invalid arrow owner");
        Monster handle = drowned
            ? mock(net.minecraft.world.entity.monster.zombie.Drowned.class, withSettings().stubOnly())
            : piglin ? mock(net.minecraft.world.entity.monster.piglin.Piglin.class, withSettings().stubOnly())
            : pillager
            ? mock(net.minecraft.world.entity.monster.illager.Pillager.class, withSettings().stubOnly())
            : parched ? mock(net.minecraft.world.entity.monster.skeleton.Parched.class, withSettings().stubOnly())
            : bogged
            ? mock(net.minecraft.world.entity.monster.skeleton.Bogged.class, withSettings().stubOnly())
            : stray ? mock(net.minecraft.world.entity.monster.skeleton.Stray.class, withSettings().stubOnly())
            : mock(net.minecraft.world.entity.monster.skeleton.Skeleton.class, withSettings().stubOnly());
        CraftMonster mob = drowned
            ? mock(CraftDrowned.class, EntityAdapterDefaults.mockSettings())
            : piglin ? mock(org.bukkit.craftbukkit.entity.CraftPiglin.class, EntityAdapterDefaults.mockSettings())
            : pillager
            ? mock(CraftPillager.class, EntityAdapterDefaults.mockSettings())
            : parched ? mock(org.bukkit.craftbukkit.entity.CraftParched.class, EntityAdapterDefaults.mockSettings())
            : bogged
            ? mock(org.bukkit.craftbukkit.entity.CraftBogged.class, EntityAdapterDefaults.mockSettings())
            : stray ? mock(CraftStray.class, EntityAdapterDefaults.mockSettings())
            : mock(CraftSkeleton.class, EntityAdapterDefaults.mockSettings());
        doReturn(mob).when(handle).getBukkitEntity();
        doReturn(id).when(handle).getId();
        doReturn(uuid).when(handle).getUUID();
        doReturn(handle).when(mob).getHandle();
        doReturn(id).when(mob).getEntityId();
        doReturn(uuid).when(mob).getUniqueId();
        doAnswer(call -> actor.getPersistentDataContainer()).when(mob).getPersistentDataContainer();
        doReturn(actor.getType()).when(mob).getType();
        doReturn(world).when(mob).getWorld();
        doAnswer(call -> actor.getLocation()).when(mob).getLocation();
        doAnswer(call -> actor.getVelocity()).when(mob).getVelocity();
        doReturn(actor.getX()).when(mob).getX();
        doReturn(actor.getY()).when(mob).getY();
        doReturn(actor.getZ()).when(mob).getZ();
        doReturn(actor.getYaw()).when(mob).getYaw();
        doReturn(actor.getPitch()).when(mob).getPitch();
        doReturn(actor.getHealth()).when(mob).getHealth();
        doReturn(actor.isDead()).when(mob).isDead();
        doAnswer(call -> current.get() != null && current.get().getShooter() == mob
            || MobSnapshot.current.get() == mob).when(mob).isInWorld();
        doAnswer(call -> mob.isInWorld() && !mob.isDead()).when(mob).isValid();
        return mob;
    }

    private record Shot(CraftAbstractArrow arrow, ItemStack bow, ItemStack item, int hand, float force, boolean consume, LaunchEvents.Edits edits) {}

    private static Shot read(LiveHost host, World world, RegistryFriendlyByteBuf input,
                             CraftPlayer player, boolean placed) {
        int id = input.readInt();
        var uuid = input.readUUID();
        var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
        var motion = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
        at.setYaw(input.readFloat());
        at.setPitch(input.readFloat());
        at.checkFinite();
        motion.checkFinite();
        if (id <= 0 || current.get() != null || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            throw new IllegalArgumentException("Invalid arrow");
        int ticks, hand, flags, pickup;
        boolean consume;
        float force;
        double damage;
        UUID shooter;
        CraftLivingEntity owner = null;
        ItemStack bow, item;
        var contents = PotionContents.EMPTY;
        if (player != null) {
            hand = input.readUnsignedByte();
            force = input.readFloat();
            int debit = input.readUnsignedByte();
            consume = debit == 1;
            pickup = debit == 0 ? 2 : 1;
            ticks = 0;
            damage = 2;
            shooter = player.getUniqueId();
            owner = player;
            flags = 4 | (force == 1 ? 16 : 0);
            bow = ItemStack.STREAM_CODEC.decode(input);
            item = ItemStack.STREAM_CODEC.decode(input);
            if (hand > 1 || debit > 2 || !(force >= 0 && force <= 1) || !(bow.is(Items.BOW) || bow.is(Items.CROSSBOW))
                || !(item.is(Items.ARROW) || item.is(Items.TIPPED_ARROW) || item.is(Items.SPECTRAL_ARROW)))
                throw new IllegalArgumentException("Invalid bow shot");
            if (pickup == 2) item.set(DataComponents.INTANGIBLE_PROJECTILE, net.minecraft.util.Unit.INSTANCE);
            contents = item.getOrDefault(DataComponents.POTION_CONTENTS, PotionContents.EMPTY);
        } else {
            int ownerId = input.readInt();
            shooter = input.readUUID();
            ticks = input.readInt();
            flags = input.readUnsignedByte();
            damage = input.readDouble();
            pickup = input.readUnsignedByte();
            int ammo = input.readUnsignedByte(), potion = input.readInt();
            int coating = flags & 129;
            boolean stray = coating == 1, bogged = coating == 128, parched = coating == 129;
            // Ominous item spawners fire ordinary arrows carrying a potion component.
            boolean ominous = pickup == 1 && (flags & 135) == 0 && ammo == 0;
            boolean pillager = ammo == 3;
            boolean trident = ammo == 4 || ammo == 5;
            if (pickup > 2 || ammo > 5 || (pillager || ammo == 4) && (flags & 4) != 0
                || ammo == 5 && (flags & 4) == 0
                || potion < -1 || potion >= 0 && ammo != 1 && !ominous
                || coating != 0 && ammo != 0)
                throw new IllegalArgumentException("Invalid arrow contents");
            if (id == ownerId || ticks < 0 || (flags & 4) != 0 && (flags & 131) != 0
                || !Double.isFinite(damage) || damage < 0) throw new IllegalArgumentException("Invalid arrow source");
            if ((flags & 2) != 0) {
                owner = archer(host, world, input, ownerId, shooter, stray, bogged, parched, pillager, trident);
            } else if ((flags & 4) != 0) {
                for (var online : host.onlinePlayers()) {
                    if (online instanceof CraftPlayer local && local.getEntityId() == ownerId
                        && local.getUniqueId().equals(shooter) && host.ownsEntity(local) && local.getWorld() == world) {
                        owner = local;
                        break;
                    }
                }
            }
            hand = 0;
            consume = true;
            force = 1.0F;
            if (ammo == 5) {
                item = ItemStack.STREAM_CODEC.decode(input);
                if (!item.is(Items.TRIDENT) || item.getCount() != 1) throw new IllegalArgumentException("Invalid trident");
            } else {
                item = new ItemStack(trident ? Items.TRIDENT : ammo == 2 ? Items.SPECTRAL_ARROW : ammo == 1 ? Items.TIPPED_ARROW : Items.ARROW);
            }
            if (potion >= 0) {
                contents = new PotionContents(net.minecraft.core.registries.BuiltInRegistries.POTION.get(potion).orElseThrow());
                item.set(DataComponents.POTION_CONTENTS, contents);
            }
            bow = ominous ? ItemStack.EMPTY : trident ? item : new ItemStack(pillager ? Items.CROSSBOW : Items.BOW);
            if (coating != 0) {
                contents = contents.withEffectAdded(parched
                    ? new MobEffectInstance(MobEffects.WEAKNESS, 600)
                    : bogged
                    ? new MobEffectInstance(MobEffects.POISON, 100)
                    : new MobEffectInstance(MobEffects.SLOWNESS, 600));
                item.set(DataComponents.POTION_CONTENTS, contents);
            }
        }
        var effects = contents.customEffects().stream().map(CraftPotionUtil::toBukkit).toList();
        var actor = owner;
        var removed = new AtomicBoolean();
        boolean spectral = item.is(Items.SPECTRAL_ARROW);
        boolean trident = item.is(Items.TRIDENT);
        net.minecraft.world.entity.projectile.arrow.AbstractArrow handle = trident
            ? mock(net.minecraft.world.entity.projectile.arrow.ThrownTrident.class, withSettings().stubOnly())
            : spectral
            ? mock(net.minecraft.world.entity.projectile.arrow.SpectralArrow.class, withSettings().stubOnly())
            : mock(net.minecraft.world.entity.projectile.arrow.Arrow.class, withSettings().stubOnly());
        var edits = new LaunchEvents.Edits(motion);
        edits.damage = damage;
        edits.pickup = pickup;
        edits.critical = (flags & 16) != 0;
        CraftAbstractArrow arrow = trident ? mock(CraftTrident.class, edits.settings())
            : spectral ? mock(CraftSpectralArrow.class, edits.settings())
            : mock(CraftArrow.class, edits.settings());
        doReturn(arrow).when(handle).getBukkitEntity();
        doAnswer(call -> actor == null ? null : actor.getHandle()).when(handle).getOwner();
        doReturn(id).when(handle).getId();
        doReturn(uuid).when(handle).getUUID();
        doReturn(new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ())).when(handle).position();
        doReturn(handle).when(arrow).getHandle();
        doReturn(id).when(arrow).getEntityId();
        doReturn(uuid).when(arrow).getUniqueId();
        doReturn(trident ? EntityType.TRIDENT : spectral ? EntityType.SPECTRAL_ARROW : EntityType.ARROW).when(arrow).getType();
        doReturn(world).when(arrow).getWorld();
        doAnswer(call -> at.clone()).when(arrow).getLocation();
        doReturn(at.getX()).when(arrow).getX();
        doReturn(at.getY()).when(arrow).getY();
        doReturn(at.getZ()).when(arrow).getZ();
        doReturn(at.getYaw()).when(arrow).getYaw();
        doReturn(at.getPitch()).when(arrow).getPitch();
        doReturn(actor).when(arrow).getShooter();
        doReturn(LaunchEvents.ownerId(shooter)).when(arrow).getOwnerUniqueId();
        doReturn(ticks).when(arrow).getTicksLived();
        doReturn(bow.is(Items.CROSSBOW)).when(arrow).isShotFromCrossbow();
        doReturn((flags & 64) != 0).when(arrow).isInBlock();
        doReturn((flags & 32) != 0).when(arrow).hasLeftShooter();
        doReturn(placed).when(arrow).hasBeenShot();
        doAnswer(call -> CraftItemStack.asBukkitCopy(item.copyWithCount(1))).when(arrow).getItemStack();
        doAnswer(call -> bow.isEmpty() ? null : CraftItemStack.asBukkitCopy(bow)).when(arrow).getWeapon();
        if (bow.isEmpty()) {
            doReturn(org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.OMINOUS_ITEM_SPAWNER).when(arrow).getEntitySpawnReason();
        }
        if (arrow instanceof CraftTrident thrown) {
            var loyalty = CraftRegistry.getMinecraftRegistry().lookupOrThrow(net.minecraft.core.registries.Registries.ENCHANTMENT)
                .getOrThrow(net.minecraft.world.item.enchantment.Enchantments.LOYALTY);
            int level = net.minecraft.world.item.enchantment.EnchantmentHelper.getItemEnchantmentLevel(loyalty, item);
            doReturn(Math.clamp(level, 0, 127)).when(thrown).getLoyaltyLevel();
            doReturn(item.hasFoil()).when(thrown).hasGlint();
            doAnswer(call -> CraftItemStack.asBukkitCopy(item)).when(thrown).getItem();
        } else if (arrow instanceof CraftArrow normal) {
            var base = contents.potion().map(org.bukkit.craftbukkit.potion.CraftPotionType::minecraftHolderToBukkit).orElse(null);
            doReturn(base).when(normal).getBasePotionType();
            doReturn(!effects.isEmpty()).when(normal).hasCustomEffects();
            doReturn(effects).when(normal).getCustomEffects();
            doAnswer(call -> effects.stream()
                .anyMatch(e -> e.getType().equals(call.getArgument(0)))).when(normal).hasCustomEffect(any());
        } else if (arrow instanceof CraftSpectralArrow glow) {
            doReturn(200).when(glow).getGlowingTicks();
        }
        doAnswer(call -> removed.get()).when(arrow).isDead();
        doAnswer(call -> { removed.set(true); return null; }).when(arrow).remove();
        doAnswer(call -> placed
            && (current.get() == arrow || PlateEvents.current.get() == arrow) && !removed.get()).when(arrow).isInWorld();
        doAnswer(call -> arrow.isInWorld()).when(arrow).isValid();
        return new Shot(arrow, bow, item, hand, force, consume, edits);
    }

    static Entity contact(LiveHost host, World world, RegistryFriendlyByteBuf input) {
        return read(host, world, input, null, true).arrow();
    }

    static DamageSource source(LiveHost host, Player player, RegistryFriendlyByteBuf input, String cause) {
        return sourceIn(host, player.getWorld(), input, cause);
    }

    static DamageSource sourceIn(LiveHost host, World world, RegistryFriendlyByteBuf input, String cause) {
        var arrow = read(host, world, input, null, true).arrow();
        String expected = arrow instanceof CraftTrident ? "trident" : "arrow";
        if (cause != null && !cause.equals(expected)) return null;
        cause = expected;
        if (arrow instanceof CraftTrident trident) doReturn(true).when(trident).hasDealtDamage();
        var owner = arrow.getHandle().getOwner();
        var source = new DamageSource(LifeEvents.source(cause).typeHolder(),
            arrow.getHandle(), owner == null ? arrow.getHandle() : owner);
        return arrow.isCritical() ? source.critical() : source;
    }

    static Entity effect(LiveHost host, Player player, ByteBuffer input, int id) {
        var bytes = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(input.slice()), CraftRegistry.getMinecraftRegistry());
        try {
            var arrow = read(host, player.getWorld(), bytes, null, true).arrow();
            input.position(input.position() + bytes.readerIndex());
            if (arrow instanceof CraftArrow normal && normal.getBasePotionType() == null && !normal.hasCustomEffects()) return null;
            if (arrow.getShooter() instanceof Entity owner && owner.getEntityId() == id) return owner;
            return arrow.getEntityId() == id ? arrow : null;
        } finally {
            bytes.release();
        }
    }

    static boolean validLength(int action, int length) {
        return switch (action) {
            case 130 -> length == 115 || length == 195;
            case 133, 177 -> length >= 115 && length <= 256 * 1024;
            case 205, 226 -> length >= 127 && length <= 256 * 1024;
            case 170 -> length >= 132 && length <= 256 * 1024;
            case 192, 199 -> length >= 131 && length <= 256 * 1024;
            case 131, 132 -> length >= 119 && length <= 256 * 1024;
            case 178 -> length > 24 && length <= 256 * 1024;
            case 181 -> length == 4 || length == 4 + MobSnapshot.LENGTH;
            case 135 -> length == 9;
            case 138 -> length > 115 && length <= 256 * 1024;
            case 136 -> length > 82 && length <= 256 * 1024;
            case 270, 271 -> length > 1 && length <= 256 * 1024;
            default -> false;
        };
    }

    static String count(LiveHost host, Player player, byte[] data) {
        var input = ByteBuffer.wrap(data);
        int old = input.getInt(), next = input.getInt(), reset = input.get();
        if (reset != 0 && reset != 1 || reset == 1 && next != 0) return "cancel";
        if (reset == 0 && !host.ownsEntity(player)) return "cancel";
        var event = new ArrowBodyCountChangeEvent(player, old, next, reset == 1);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "count " + event.getNewAmount();
    }

    static String dispatch(LiveHost host, Player player, int action, byte[] data, int length) {
        if (!validLength(action, length) || data.length < length || current.get() != null) return "cancel";
        if (action == 135) return count(host, player, data);
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            if (action == 270) {
                var bow = ItemStack.STREAM_CODEC.decode(input);
                var ammo = ItemStack.STREAM_CODEC.decode(input);
                if (input.isReadable() || !(bow.is(Items.BOW) || bow.is(Items.CROSSBOW))
                    || !(ammo.is(Items.ARROW) || ammo.is(Items.TIPPED_ARROW) || ammo.is(Items.SPECTRAL_ARROW)
                        || bow.is(Items.CROSSBOW) && ammo.is(Items.FIREWORK_ROCKET))) return "cancel";
                var event = PaperExtraEvents.playerReadyArrow(host.manager, player,
                    CraftItemStack.asBukkitCopy(bow), CraftItemStack.asBukkitCopy(ammo));
                return event != null && event.isCancelled() ? "cancel" : "allow";
            }
            if (action == 271) {
                int hand = input.readUnsignedByte();
                var crossbow = ItemStack.STREAM_CODEC.decode(input);
                if (hand > 1 || !crossbow.is(Items.CROSSBOW) || input.isReadable()) return "cancel";
                var event = PaperExtraEvents.entityLoadCrossbow(host.manager, player,
                    CraftItemStack.asBukkitCopy(crossbow), hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND);
                if (event != null && event.isCancelled()) return "cancel";
                return event == null || event.shouldConsumeItem() ? "consume" : "keep";
            }
            var world = player == null ? LiveHost.captured(host).world : player.getWorld();
            if (action == 181) {
                int id = input.readInt();
                if (id == player.getEntityId() || MobSnapshot.current.get() != null) return "cancel";
                org.bukkit.entity.LivingEntity target;
                if (input.isReadable()) {
                    var mob = MobSnapshot.read(host, id, input, 0, null, null, world);
                    if (input.isReadable() || mob.isDead()) return "cancel";
                    target = mob;
                    MobSnapshot.current.set(mob);
                } else {
                    target = host.onlinePlayers().stream().filter(p -> p.getEntityId() == id
                        && p.getWorld() == world && host.ownsEntity(p)).findFirst().orElse(null);
                    if (target == null) return "cancel";
                }
                try {
                    var event = new io.papermc.paper.event.entity.EntityAttemptSpinAttackEvent(player, target);
                    host.manager.callEvent(event);
                    return event.isCancelled() ? "cancel" : "allow";
                } finally {
                    MobSnapshot.current.remove();
                }
            }
            if (action == 178) {
                var velocity = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
                velocity.checkFinite();
                var item = ItemStack.STREAM_CODEC.decode(input);
                if (!item.is(Items.TRIDENT) || item.getCount() != 1 || input.isReadable()) return "cancel";
                var event = new org.bukkit.event.player.PlayerRiptideEvent(player, CraftItemStack.asBukkitCopy(item), velocity);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            boolean placed = action != 130 && action != 136 && action != 177;
            var shot = read(host, world, input, action == 136 ? (CraftPlayer) player : null, placed);
            var arrow = shot.arrow();
            current.set(arrow);
            if (action == 170) return EnvironmentEvents.change(host, arrow, input.nioBuffer());
            if (action == 192) return PortalEvents.projectile(host, arrow, input.nioBuffer());
            if (action == 199) return DecorationEvents.projectile(host, arrow, input);
            if (action == 205) return TntEvents.projectile(host, arrow, input.nioBuffer());
            if (action == 226) return FireEvents.projectile(host, arrow, input.nioBuffer());
            if (action == 138) {
                if (!arrow.isInBlock() || arrow.getPickupStatus() != PickupStatus.ALLOWED
                    || HopperEvents.current.get() != null) return "cancel";
                var item = new GroundItemView(input, world, false);
                if (input.isReadable() || item.view.getLocation().distanceSquared(arrow.getLocation()) != 0)
                    return "cancel";
                HopperEvents.current.set(item.view);
                try {
                    var event = new org.bukkit.event.player.PlayerPickupArrowEvent(player, item.view, arrow);
                    host.manager.callEvent(event);
                    if (event.isCancelled()) return "cancel";
                    long edit = item.change();
                    return edit < 0 || edit == 1 ? "cancel" : "pickup " + edit;
                } finally {
                    HopperEvents.current.remove();
                }
            }
            if (action == 131 || action == 132)
                return SplashEvents.dispatch(host, arrow, input, action == 131 ? 63 : 69, 0);
            if (input.isReadable()) return "cancel";
            if (action == 133) {
                var event = new EntityCombustByEntityEvent(arrow, player, 5.0F);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "combust " + event.getDuration();
            }
            if (!(arrow.getShooter() instanceof CraftLivingEntity shooter)) return "cancel";
            boolean consume = shot.consume();
            if (action == 177) {
                if (!(arrow instanceof CraftTrident) || shooter != player || arrow.getTicksLived() != 0
                    || arrow.getPickupStatus() == PickupStatus.DISALLOWED) return "cancel";
                var use = new com.destroystokyo.paper.event.player.PlayerLaunchProjectileEvent(
                    player, CraftItemStack.asBukkitCopy(shot.item()), arrow);
                host.manager.callEvent(use);
                if (use.isCancelled() || arrow.isDead() || ItemChanges.encode(shot.item(), use.getItemStack()) != 0)
                    return "cancel";
                consume = use.shouldConsume();
            } else if (!(arrow instanceof CraftTrident)) {
                // Drowned.performRangedAttack spawns its projectile directly.
                var event = new EntityShootBowEvent(shooter, CraftItemStack.asBukkitCopy(shot.bow()),
                    CraftItemStack.asBukkitCopy(shot.item()), arrow,
                    shot.hand() == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND, shot.force(), true);
                host.manager.callEvent(event);
                if (event.isCancelled() || event.getProjectile() != arrow || arrow.isDead()) return "cancel";
            }
            var launch = new ProjectileLaunchEvent(arrow);
            host.manager.callEvent(launch);
            if (launch.isCancelled() || arrow.isDead()) return "cancel";
            // ProjectileWeaponItem has already split the arrow and does not
            // consult the deprecated shouldConsumeItem flag after dispatch.
            return shot.edits().reply(action == 130 ? "velocity" : consume ? "consume" : "keep");
        } finally {
            current.remove();
            input.release();
        }
    }
}
