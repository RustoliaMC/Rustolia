import com.google.common.base.Function;
import io.netty.buffer.Unpooled;
import io.papermc.paper.event.player.PlayerSwapWithEquipmentSlotEvent;
import java.nio.charset.StandardCharsets;
import net.minecraft.core.BlockPos;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.RespawnAnchorBlock;
import net.minecraft.world.phys.Vec3;
import org.bukkit.craftbukkit.CraftEquipmentSlot;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.CraftBlockState;
import org.bukkit.craftbukkit.entity.CraftEnderPearl;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.EntityDamageEvent.DamageCause;
import org.bukkit.event.entity.EntityDamageEvent.DamageModifier;
import org.bukkit.event.entity.EntityExhaustionEvent.ExhaustionReason;
import org.bukkit.event.entity.EntityRegainHealthEvent;
import org.bukkit.event.player.PlayerItemConsumeEvent;
import org.bukkit.event.player.PlayerItemDamageEvent;
import org.bukkit.inventory.EquipmentSlot;
import static org.mockito.Mockito.*;

/** Run Canvas factories against the detached player using the live Rust hit snapshot. */
final class LifeEvents {
    @SuppressWarnings("removal")
    static void attach(CraftPlayer player) {
        doReturn(org.bukkit.entity.EntityType.PLAYER).when(player).getType();
        doAnswer(call -> {
            var killer = DeathEvents.killer(player);
            return killer != null ? killer : call.callRealMethod();
        }).when(player).getKiller();
        doCallRealMethod().when(player).setKiller(nullable(Player.class));
        // CraftEventFactory updates this field only for accepted damage.
        doCallRealMethod().when(player).getLastDamageCause();
        doCallRealMethod().when(player).setLastDamageCause(nullable(EntityDamageEvent.class));
        var handle = player.getHandle();
        doReturn(handle).when(player).getHandleRaw();
        doCallRealMethod().when(handle).getLastHurtByPlayer();
        doCallRealMethod().when(handle).setLastHurtByPlayer(
            any(net.minecraft.world.entity.player.Player.class), anyInt());
        doCallRealMethod().when(handle).setLastHurtByMob(nullable(net.minecraft.world.entity.LivingEntity.class));
        doAnswer(call -> {
            var pos = player.getLocation();
            return new net.minecraft.world.phys.Vec3(pos.getX(), pos.getY(), pos.getZ());
        }).when(handle).position();
    }

    static CraftPlayer attacker(LiveHost host, Player victim, String cause, int id) {
        if (id < 0 || !cause.equals("player_attack")) return null;
        for (var actor : host.onlinePlayers()) {
            if (actor.getEntityId() == id && actor != victim && actor instanceof CraftPlayer player
                && player.getWorld() == victim.getWorld() && host.ownsEntity(player)) return player;
        }
        return null;
    }

    static DamageSource source(String cause) {
        return source(cause, null);
    }

    static DamageSource source(String cause, CraftPlayer attacker) {
        var key = ResourceKey.create(Registries.DAMAGE_TYPE, Identifier.withDefaultNamespace(cause));
        var type = CraftRegistry.getMinecraftRegistry().lookupOrThrow(Registries.DAMAGE_TYPE).getOrThrow(key);
        if (attacker != null) return new DamageSource(type, attacker.getHandle());
        var source = new DamageSource(type);
        // Other native causes carry no entity or contact block.
        return switch (cause) {
            case "mob_attack", "mob_attack_no_aggro" -> source.knownCause(DamageCause.ENTITY_ATTACK);
            case "mob_projectile" -> source.knownCause(DamageCause.PROJECTILE);
            case "in_fire" -> source.knownCause(DamageCause.FIRE);
            case "magic" -> source.knownCause(DamageCause.POISON);
            case "indirect_magic" -> source.knownCause(DamageCause.MAGIC);
            case "campfire", "sweet_berry_bush", "hot_floor", "cactus" -> source.knownCause(DamageCause.CONTACT);
            default -> source;
        };
    }

    // Canvas discards the pearl after scheduling its owner's teleport. The
    // event sees a projectile damager but DamageSource has no direct entity.
    private static CraftEnderPearl pearl(CraftPlayer player, int id, java.util.UUID uuid) {
        var entity = mock(net.minecraft.world.entity.projectile.throwableitemprojectile.ThrownEnderpearl.class,
            withSettings().stubOnly());
        var pearl = mock(CraftEnderPearl.class, EntityAdapterDefaults.mockSettings());
        doReturn(pearl).when(entity).getBukkitEntity();
        doReturn(id).when(entity).getId();
        doReturn(uuid).when(entity).getUUID();
        doAnswer(call -> player.getHandle()).when(entity).getOwner();
        doReturn(entity).when(pearl).getHandle();
        doReturn(id).when(pearl).getEntityId();
        doReturn(uuid).when(pearl).getUniqueId();
        doReturn(player).when(pearl).getShooter();
        doAnswer(call -> player.getUniqueId()).when(pearl).getOwnerUniqueId();
        doReturn(org.bukkit.entity.EntityType.ENDER_PEARL).when(pearl).getType();
        doAnswer(call -> player.getWorld()).when(pearl).getWorld();
        var location = player.getLocation();
        doAnswer(call -> location.clone()).when(pearl).getLocation();
        doReturn(location.getX()).when(pearl).getX();
        doReturn(location.getY()).when(pearl).getY();
        doReturn(location.getZ()).when(pearl).getZ();
        doReturn(true).when(pearl).isDead();
        doAnswer(call -> org.bukkit.inventory.ItemStack.of(org.bukkit.Material.ENDER_PEARL)).when(pearl).getItem();
        return pearl;
    }

    // The explosion already removed the anchor. Keep the captured state
    // detached so a later damage or death callback cannot read the world.
    static DamageSource anchor(RegistryFriendlyByteBuf input) {
        if (input.readableBytes() < 16) return null;
        var pos = new BlockPos(input.readInt(), input.readInt(), input.readInt());
        int id = input.readInt();
        var state = Block.stateById(id);
        boolean bed = state.getBlock() instanceof net.minecraft.world.level.block.BedBlock
            && state.getValue(net.minecraft.world.level.block.BedBlock.PART)
                == net.minecraft.world.level.block.state.properties.BedPart.HEAD;
        boolean charged = state.is(Blocks.RESPAWN_ANCHOR) && state.getValue(RespawnAnchorBlock.CHARGE) > 0;
        if (pos.getY() < -64 || pos.getY() >= 320 || !(bed || charged) || Block.getId(state) != id) return null;
        return new DamageSource(source("bad_respawn_point").typeHolder(), Vec3.atCenterOf(pos))
            .causingBlockSnapshot(new CraftBlockState(null, pos, state) {});
    }

    static DamageSource explosion(LiveHost host, Player victim, int id, RegistryFriendlyByteBuf input) {
        return host.ownsEntity(victim) ? explosionIn(host, victim.getWorld(), id, input) : null;
    }

    static DamageSource explosionIn(LiveHost host, org.bukkit.World world, int id, RegistryFriendlyByteBuf input) {
        if (id == -20) return FireballEvents.sourceIn(host, world, input);
        if (id == -5) return TntEvents.source(host, world, input);
        if (id == -2) {
            if (input.readableBytes() < CreeperEvents.ACTOR) return null;
            var mob = CreeperEvents.read(host, world, input.readSlice(CreeperEvents.ACTOR).nioBuffer(), true);
            return new DamageSource(source("player_explosion").typeHolder(), mob.getHandle());
        }
        if (input.readableBytes() < CrystalEvents.LENGTH || CrystalEvents.current.get() != null)
            return null;
        var actor = CrystalEvents.read(host, world, input.readSlice(CrystalEvents.LENGTH).nioBuffer(), false, true);
        CraftPlayer attacker = null;
        for (var player : host.onlinePlayers()) {
            if (player.getEntityId() == id && player instanceof CraftPlayer candidate
                && player.getWorld() == world && host.ownsEntity(player)) {
                attacker = candidate;
                break;
            }
        }
        // The crystal is already removed. A remote or retired attacker
        // cannot be exposed as an owner-local player.
        var kind = source(id == -1 ? "explosion" : "player_explosion").typeHolder();
        return new DamageSource(kind, actor.getHandle(), attacker == null ? null : attacker.getHandle());
    }

    static DamageSource stalactite(LiveHost host, Player player, RegistryFriendlyByteBuf input) {
        if (!host.ownsEntity(player) || input.readableBytes() < FallingEvents.ACTOR) return null;
        var data = input.readSlice(FallingEvents.ACTOR).nioBuffer();
        var actor = (org.bukkit.craftbukkit.entity.CraftFallingBlock)
            FallingEvents.read(host, player.getWorld(), data, null);
        return new DamageSource(source("falling_stalactite").typeHolder(), actor.getHandle());
    }

    private static String damage(LiveHost host, CraftPlayer player, RegistryFriendlyByteBuf input) {
        float amount = input.readFloat();
        float prior = input.readFloat();
        int id = input.readInt();
        int attack = input.readUnsignedByte();
        float blocked = input.readFloat();
        var hitModifiers = Mitigation.read(input);
        if (attack == 11) {
            if (id != -6 || !Float.isFinite(blocked) || blocked > 0) return "cancel";
            var source = CommandDamage.read(host, player, input, null);
            return source == null ? "cancel" : apply(player, source, amount, prior, blocked, hitModifiers);
        }
        if (attack == 4 && input.readableBytes() < 16) return "cancel";
        var uuid = attack == 4 ? input.readUUID() : null;
        var lightning = attack == 5 ? LightningEvents.read(host, player.getWorld(),
            input.readSlice(LightningEvents.LENGTH).nioBuffer(), true) : null;
        var mob = attack == 7 ? new RegistryFriendlyByteBuf(input.readSlice(4 + MobSnapshot.LENGTH),
            CraftRegistry.getMinecraftRegistry()) : null;
        var fangs = attack == 10 ? FangEvents.source(host, player, input) : null;
        var wind = attack == 9 ? FireballEvents.wind(host, player, input) : null;
        // Arrow ammunition is variable length. Decode it first and compare
        // the trailing cause to the actual projectile type below.
        var arrow = attack == 6 ? ArrowEvents.source(host, player, input, null) : null;
        var anchor = attack == 8 ? anchor(input) : null;
        var falling = attack == 16 ? stalactite(host, player, input) : null;
        var explosion = attack == 32 ? explosion(host, player, id, input) : null;
        var fireworks = attack == 64 ? RocketEvents.source(host, player, id, input) : null;
        var fireball = attack == 128 ? FireballEvents.source(host, player, input) : null;
        String cause = input.readCharSequence(input.readableBytes(), StandardCharsets.US_ASCII).toString();
        var attacker = attacker(host, player, cause, id);
        if (!Float.isFinite(blocked) || blocked > 0) return "cancel";
        if (attack == 7 || cause.equals("sting")) {
            if (mob == null || id != -1) return "cancel";
            var hit = BeeEvents.source(host, player, mob, cause);
            if (hit == null) return "cancel";
            MobSnapshot.current.set((org.bukkit.entity.Mob) hit.getDirectEntity().getBukkitEntity());
            try {
                return apply(player, hit, amount, prior, blocked, hitModifiers);
            } finally {
                MobSnapshot.current.remove();
            }
        }
        if (attack == 10) {
            if (fangs == null || id != -1 || !FangEvents.matches(fangs, cause)) return "cancel";
            FangEvents.enter(fangs);
            try {
                return apply(player, fangs, amount, prior, blocked, hitModifiers);
            } finally {
                FangEvents.exit();
            }
        }
        if (attack == 9 || cause.equals("wind_charge")) {
            if (wind == null || id != -1 || !cause.equals("wind_charge")) return "cancel";
            LaunchEvents.current.set((org.bukkit.entity.AbstractWindCharge) wind.getDirectEntity().getBukkitEntity());
            try {
                return apply(player, wind, amount, prior, blocked, hitModifiers);
            } finally {
                LaunchEvents.current.remove();
            }
        }
        if (attack == 6 || cause.equals("arrow") || cause.equals("trident")) {
            if (arrow == null || !cause.equals(arrow.getDirectEntity().getBukkitEntity()
                instanceof org.bukkit.entity.Trident ? "trident" : "arrow")) return "cancel";
            ArrowEvents.current.set((org.bukkit.craftbukkit.entity.CraftAbstractArrow) arrow.getDirectEntity().getBukkitEntity());
            try {
                return apply(player, arrow, amount, prior, blocked, hitModifiers);
            } finally {
                ArrowEvents.current.remove();
            }
        }
        if (attack == 5 || cause.equals("lightning_bolt")) {
            if (lightning == null || id != -1 || !cause.equals("lightning_bolt")) return "cancel";
            LightningEvents.current.set(lightning);
            try {
                return apply(player, source(cause).eventEntityDamager(lightning.getHandle()), amount, prior, blocked, hitModifiers);
            } finally {
                LightningEvents.current.remove();
            }
        }
        if (attack == 128 || cause.equals("fireball") || cause.equals("unattributed_fireball")) {
            if (id != -1 || fireball == null || !FireballEvents.matches(fireball, cause)) return "cancel";
            var direct = fireball.getDirectEntity() != null ? fireball.getDirectEntity() : fireball.eventEntityDamager();
            if (direct == null) return "cancel";
            var actor = direct.getBukkitEntity();
            if (actor instanceof org.bukkit.entity.Fireball shot) FireballEvents.current.set(shot);
            else if (actor instanceof org.bukkit.entity.Wither boss) MobSnapshot.current.set(boss);
            else return "cancel";
            try {
                return apply(player, fireball, amount, prior, blocked, hitModifiers);
            } finally {
                FireballEvents.current.remove();
                if (actor instanceof org.bukkit.entity.Wither) MobSnapshot.current.remove();
            }
        }
        if (attack == 64 || cause.equals("fireworks")) {
            if (fireworks == null || !cause.equals("fireworks")) return "cancel";
            RocketEvents.current.set((org.bukkit.entity.Firework) fireworks.getDirectEntity().getBukkitEntity());
            try {
                return apply(player, fireworks, amount, prior, blocked, hitModifiers);
            } finally {
                RocketEvents.current.remove();
            }
        }
        if (attack == 32) {
            if (id == -5) {
                if (explosion == null || !cause.equals("explosion") && !cause.equals("player_explosion")) return "cancel";
                TntEvents.current.set(explosion.getDirectEntity().getBukkitEntity());
                try {
                    return apply(player, explosion, amount, prior, blocked, hitModifiers);
                } finally {
                    TntEvents.current.remove();
                }
            }
            if (explosion == null || !cause.equals(id == -1 ? "explosion" : "player_explosion")) return "cancel";
            if (id == -2) {
                MobSnapshot.current.set((org.bukkit.entity.Creeper) explosion.getDirectEntity().getBukkitEntity());
                try {
                    return apply(player, explosion, amount, prior, blocked, hitModifiers);
                } finally {
                    MobSnapshot.current.remove();
                }
            }
            CrystalEvents.current.set((org.bukkit.craftbukkit.entity.CraftEnderCrystal)
                explosion.getDirectEntity().getBukkitEntity());
            try {
                return apply(player, explosion, amount, prior, blocked, hitModifiers);
            } finally {
                CrystalEvents.current.remove();
            }
        }
        if (attack == 16 || cause.equals("falling_stalactite")) {
            if (falling == null || id != -1 || !cause.equals("falling_stalactite")) return "cancel";
            FallingEvents.current.set((org.bukkit.entity.FallingBlock) falling.getEntity().getBukkitEntity());
            try {
                return apply(player, falling, amount, prior, blocked, hitModifiers);
            } finally {
                FallingEvents.current.remove();
            }
        }
        if (attack == 8 || cause.equals("bad_respawn_point")) {
            if (anchor == null || id != -1 || !cause.equals("bad_respawn_point") || !host.ownsEntity(player)) return "cancel";
            return apply(player, anchor, amount, prior, blocked, hitModifiers);
        }
        if (uuid != null) {
            if (!cause.equals("ender_pearl") || id <= 0 || id == player.getEntityId()
                || blocked != 0 || LaunchEvents.current.get() != null) return "cancel";
            var projectile = pearl(player, id, uuid);
            LaunchEvents.current.set(projectile);
            try {
                return apply(player, source(cause).eventEntityDamager(projectile.getHandle()), amount, prior, blocked, hitModifiers);
            } finally {
                LaunchEvents.current.remove();
            }
        }
        if (attack > 2 || cause.equals("ender_pearl")
            || (attacker == null && (id != -1 || attack != 0 || cause.equals("player_attack")))) {
            return "cancel";
        }
        var source = source(cause, attacker);
        if (attack == 1) source = source.critical();
        if (attack == 2) source = source.knownCause(DamageCause.ENTITY_SWEEP_ATTACK);
        return apply(player, source, amount, prior, blocked, hitModifiers);
    }

    // The signed deltas come from Rust. The remaining fields let Bukkit
    // recalculate each stage when setDamage(double) changes the base.
    record Mitigation(float hat, float armor, float resistance, float magic, float absorption,
            float points, float toughness, float breach, float resistanceLevel,
            float magicFactor, float hearts, boolean helmet, float[] blockReductions) {
        static Mitigation read(RegistryFriendlyByteBuf input) {
            float hat = input.readFloat(), armor = input.readFloat(), resistance = input.readFloat();
            float magic = input.readFloat(), absorption = input.readFloat();
            float points = input.readFloat(), toughness = input.readFloat(), breach = input.readFloat();
            float resistanceLevel = input.readFloat(), magicFactor = input.readFloat(), hearts = input.readFloat();
            boolean helmet = input.readBoolean();
            int size = input.readInt();
            if (size < 0 || size > input.readableBytes() / (2 * Float.BYTES)) {
                throw new IllegalArgumentException("Invalid block damage functions");
            }
            float[] reductions = new float[size * 2];
            for (int i = 0; i < reductions.length; i++) reductions[i] = input.readFloat();
            return new Mitigation(hat, armor, resistance, magic, absorption,
                points, toughness, breach, resistanceLevel, magicFactor, hearts, helmet, reductions);
        }

        double blockingDelta(double cost) {
            float dealt = Math.max((float) cost, 0F);
            if (dealt == 0F) return 0.0;
            float blocked = 0F;
            for (int i = 0; i < blockReductions.length; i += 2) {
                blocked += Math.clamp(blockReductions[i] + blockReductions[i + 1] * dealt, 0F, dealt);
            }
            return -Math.clamp(blocked, 0F, dealt);
        }

        double magicDelta(double value) {
            return (float) value * magicFactor - value;
        }

        double absorptionDelta(double value) {
            return -Math.clamp(value, 0.0, (double) hearts);
        }

        double armorDelta(double value) {
            float incoming = (float) value;
            float effective = Math.clamp(points - incoming / (2F + toughness / 4F), points * 0.2F, 20F);
            float physical = incoming * (1F - effective / 25F);
            if (breach > 0) {
                physical = incoming - (incoming - physical) * Math.clamp(1F - 0.15F * breach, 0F, 1F);
            }
            return physical - value;
        }

        double resistanceDelta(double value) {
            return resistanceLevel == 0 ? 0 : Math.max((float) value * (25F - resistanceLevel * 5F) / 25F, 0F) - value;
        }
    }

    private static String apply(CraftPlayer player, DamageSource source, float amount, float prior,
            float blocked, Mitigation hit) {
        Function<Double, Double> reduction = value ->
            prior == 0 || value.floatValue() < prior ? 0.0 : (double) -prior;
        var event = CraftEventFactory.handleLivingEntityDamageEvent(player.getHandle(), source, amount,
            0, hit.hat, blocked, hit.armor, hit.resistance, hit.magic, hit.absorption,
            ignored -> 0.0,
            value -> hit.helmet ? -value * 0.25 : 0.0,
            hit::blockingDelta,
            hit::armorDelta, hit::resistanceDelta, hit::magicDelta, hit::absorptionDelta,
            (values, functions) -> {
                values.put(DamageModifier.INVULNERABILITY_REDUCTION, reduction.apply((double) amount));
                functions.put(DamageModifier.INVULNERABILITY_REDUCTION, reduction);
            });
        return damageReply(event);
    }

    static String damageReply(EntityDamageEvent event) {
        if (event.isCancelled()) return "cancel";
        float base = (float) event.getDamage(DamageModifier.BASE);
        float blocking = (float) event.getDamage(DamageModifier.BLOCKING);
        float freezing = (float) event.getDamage(DamageModifier.FREEZING);
        float hat = (float) event.getDamage(DamageModifier.HARD_HAT);
        float last = base + blocking + freezing + hat;
        float helmetWear = base + (float) event.getDamage(DamageModifier.INVULNERABILITY_REDUCTION)
            + blocking + freezing;
        float absorbed = (float) -event.getDamage(DamageModifier.ABSORPTION);
        return "damage " + last + " " + Math.max(0F, (float) event.getFinalDamage()) + " " + blocking
            + " " + Math.max(0F, absorbed) + " " + Math.max(0F, helmetWear) + " " + Math.max(0F, helmetWear + hat);
    }

    private static org.bukkit.NamespacedKey readCooldownKey(RegistryFriendlyByteBuf input) {
        int size = input.readUnsignedShort();
        if (size == 0 || size > 32767 || size > input.readableBytes()) return null;
        var key = Identifier.tryParse(input.readCharSequence(size, StandardCharsets.US_ASCII).toString());
        return key == null ? null : org.bukkit.craftbukkit.util.CraftNamespacedKey.fromMinecraft(key);
    }

    static String dispatch(LiveHost host, CraftPlayer player,
            int action, byte[] payload, int length) {
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(payload, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            String result = switch (action) {
                case 16 -> damage(host, player, input);
                case 53, 227 -> {
                    int id = input.readInt(), ticks = input.readInt();
                    var item = org.bukkit.Material.SHIELD;
                    var group = org.bukkit.NamespacedKey.minecraft("shield");
                    if (action == 227) {
                        var itemKey = readCooldownKey(input);
                        if (itemKey == null) yield "cancel";
                        item = org.bukkit.Material.matchMaterial(itemKey.toString());
                        group = readCooldownKey(input);
                        if (item == null || group == null) yield "cancel";
                    }
                    var warden = input.isReadable()
                        ? MobSnapshot.read(host, id, input, 0, null, null, player.getWorld()) : null;
                    if (warden != null && (!(warden instanceof org.bukkit.entity.Warden) || warden.isDead())) yield "cancel";
                    org.bukkit.entity.Entity actor = warden == null ? attacker(host, player, "player_attack", id) : warden;
                    if (input.isReadable() || actor == null || ticks <= 0) yield "cancel";
                    var disable = new io.papermc.paper.event.player.PlayerShieldDisableEvent(player, actor, ticks);
                    if (warden != null) MobSnapshot.current.set(warden);
                    try {
                        host.manager.callEvent(disable);
                    } finally {
                        if (warden != null) MobSnapshot.current.remove();
                    }
                    if (disable.isCancelled()) yield "cancel";
                    var cooldown = new io.papermc.paper.event.player.PlayerItemCooldownEvent(
                        player, item, group, disable.getCooldown());
                    host.manager.callEvent(cooldown);
                    yield "shield " + (cooldown.isCancelled() ? 0 : cooldown.getCooldown());
                }
                case 66 -> {
                    int slot = input.readUnsignedByte();
                    var held = ItemStack.STREAM_CODEC.decode(input);
                    var previous = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
                    var gear = held.get(DataComponents.EQUIPPABLE);
                    if (input.isReadable() || !host.ownsEntity(player) || gear == null || !gear.swappable()
                        || gear.slot().getType() != net.minecraft.world.entity.EquipmentSlot.Type.HUMANOID_ARMOR
                        || gear.slot().getIndex(36) != slot || ItemStack.isSameItemSameComponents(held, previous)) yield "cancel";
                    var event = new PlayerSwapWithEquipmentSlotEvent(player, CraftItemStack.asBukkitCopy(held),
                        CraftEquipmentSlot.getSlot(gear.slot()), CraftItemStack.asBukkitCopy(previous));
                    host.manager.callEvent(event);
                    yield event.isCancelled() ? "cancel" : "allow";
                }
                case 51 -> {
                    int damage = input.readInt(), original = input.readInt();
                    var item = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
                    if (input.isReadable() || damage <= 0 || original <= 0 || !item.isDamageableItem()) yield "cancel";
                    var before = item.copy();
                    var event = new PlayerItemDamageEvent(player, CraftItemStack.asBukkitMirror(item), damage, original);
                    host.manager.callEvent(event);
                    // Rust accepts a new wear amount, never a replacement stack.
                    if (event.isCancelled() || !ItemStack.matches(before, CraftItemStack.asNMSCopy(event.getItem()))) {
                        yield "cancel";
                    }
                    yield "wear " + event.getDamage();
                }
                case 52 -> {
                    var broken = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
                    if (input.isReadable() || broken.getCount() != 1 || !broken.isBroken()) yield "cancel";
                    CraftEventFactory.callPlayerItemBreakEvent(player.getHandle(), broken);
                    yield "allow";
                }
                case 17 -> {
                    float amount = input.readFloat();
                    boolean fast = input.readBoolean();
                    var reason = EntityRegainHealthEvent.RegainReason.valueOf(
                        input.readCharSequence(input.readableBytes(), StandardCharsets.US_ASCII).toString());
                    var event = new EntityRegainHealthEvent(player, amount, reason, fast);
                    host.manager.callEvent(event);
                    yield event.isCancelled() ? "cancel" : "heal " + event.getAmount();
                }
                case 18 -> {
                    int level = input.readInt();
                    var item = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
                    var event = CraftEventFactory.callFoodLevelChangeEvent(player.getHandle(),
                        level, item.isEmpty() ? null : item);
                    yield event.isCancelled() ? "cancel" : "food " + event.getFoodLevel();
                }
                case 19 -> {
                    var hand = input.readBoolean() ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND;
                    var item = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
                    var event = new PlayerItemConsumeEvent(player, CraftItemStack.asBukkitCopy(item), hand);
                    host.manager.callEvent(event);
                    if (event.isCancelled()) yield "cancel";
                    String consumed = ItemChanges.consume(item, event.getItem());
                    var replacement = event.getReplacement();
                    String output = replacement == null ? "0"
                        : ItemChanges.consume(ItemStack.EMPTY, replacement);
                    if (consumed == null || output == null) yield "cancel";
                    if (replacement != null && output.equals("0")) output = "1"; // explicit air
                    if (consumed.equals("0") && output.equals("0")) yield "allow";
                    yield "consume " + consumed + " " + output;
                }
                case 20 -> {
                    float amount = input.readFloat();
                    var reason = ExhaustionReason.valueOf(input.readCharSequence(input.readableBytes(),
                        StandardCharsets.US_ASCII).toString());
                    var event = CraftEventFactory.callPlayerExhaustionEvent(player.getHandle(), reason, amount);
                    yield event.isCancelled() ? "cancel" : "exhaust " + event.getExhaustion();
                }
                default -> throw new IllegalArgumentException("Unknown life event " + action);
            };
            if (input.isReadable()) throw new IllegalStateException("Extra life event bytes");
            return result;
        } finally {
            input.release();
        }
    }
}
