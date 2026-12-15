import io.netty.buffer.Unpooled;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.NbtOps;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.Difficulty;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.damagesource.DamageSources;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.effect.MobEffects;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.ai.attributes.AttributeMap;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.entity.monster.Silverfish;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.entity.projectile.throwableitemprojectile.ThrownSplashPotion;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.alchemy.Potions;
import net.minecraft.world.level.levelgen.XoroshiroRandomSource;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.craftbukkit.potion.CraftPotionEffectType;
import org.bukkit.event.entity.EntityPotionEffectEvent;
import org.bukkit.event.entity.PotionSplashEvent;
import static org.mockito.Mockito.*;

public final class EffectsTrace {
    final RegistryFriendlyByteBuf buf;
    final ProtocolInfo<ClientGamePacketListener> client;
    final DataOutputStream out;
    final RegistryAccess.Frozen access;
    final ServerLevel level = mock(ServerLevel.class);
    final Player player = mock(Player.class);
    static final int ENTITY = 16400;

    EffectsTrace(RegistryAccess.Frozen access, DataOutputStream out) {
        this.access = access;
        this.out = out;
        this.buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
    }
    void flush() throws Exception {
        out.writeInt(buf.readableBytes());
        buf.readBytes(out, buf.readableBytes());
        buf.clear();
    }
    void packet(Packet<? super ClientGamePacketListener> packet) throws Exception {
        client.codec().encode(buf, packet);
        flush();
    }
    void state(MobEffectInstance effect, boolean blend) throws Exception {
        var tag = MobEffectInstance.CODEC.encodeStart(access.createSerializationContext(NbtOps.INSTANCE), effect).getOrThrow();
        buf.writeNbt(tag);
        flush();
        packet(new ClientboundUpdateMobEffectPacket(ENTITY, effect, blend));
    }
    void chain(boolean infinite) throws Exception {
        var effect = new MobEffectInstance(MobEffects.SPEED, infinite ? -1 : 1280, 0);
        state(effect, true);
        for (int tick = 0; tick < 1700; tick++) {
            var incoming = switch (tick) {
                case 10 -> new MobEffectInstance(MobEffects.SPEED, 64, 2, true, false, true);
                case 13 -> new MobEffectInstance(MobEffects.SPEED, 380, 1);
                case 14 -> new MobEffectInstance(MobEffects.SPEED, 120, 0);
                case 16 -> new MobEffectInstance(MobEffects.SPEED, 1500, 0);
                case 20 -> new MobEffectInstance(MobEffects.SPEED, 36, 3, true, false, false);
                case 21 -> new MobEffectInstance(MobEffects.SPEED, 50, 3);
                case 22 -> new MobEffectInstance(MobEffects.SPEED, 2, 255);
                case 180 -> new MobEffectInstance(MobEffects.SPEED, 60, 4);
                default -> null;
            };
            if (incoming != null) {
                out.writeBoolean(effect.update(incoming));
                state(effect, false);
            }
            int[] updates = {0};
            boolean keep = effect.tickServer(level, player, () -> updates[0]++);
            if (keep && effect.getDuration() % 600 == 0) updates[0]++;
            out.writeBoolean(keep);
            out.writeByte(updates[0]);
            if (!keep) break;
            if (tick % 8 == 0 || updates[0] > 0) state(effect, false);
        }
        packet(new ClientboundRemoveMobEffectPacket(ENTITY, effect.getEffect()));
    }
    void attributes() throws Exception {
        for (var holder : List.of(MobEffects.SPEED, MobEffects.SLOWNESS, MobEffects.LUCK, MobEffects.UNLUCK,
                MobEffects.HASTE, MobEffects.MINING_FATIGUE, MobEffects.JUMP_BOOST, MobEffects.ABSORPTION)) {
            for (int amp = 0; amp <= 5; amp++) {
                var map = new AttributeMap(Player.createAttributes().build());
                var attribute = holder == MobEffects.JUMP_BOOST ? Attributes.SAFE_FALL_DISTANCE
                    : holder == MobEffects.ABSORPTION ? Attributes.MAX_ABSORPTION
                    : holder == MobEffects.HASTE || holder == MobEffects.MINING_FATIGUE ? Attributes.ATTACK_SPEED
                    : holder == MobEffects.LUCK || holder == MobEffects.UNLUCK ? Attributes.LUCK : Attributes.MOVEMENT_SPEED;
                holder.value().addAttributeModifiers(map, amp);
                packet(new ClientboundUpdateAttributesPacket(ENTITY, List.of(map.getInstance(attribute))));
                holder.value().removeAttributeModifiers(map);
                packet(new ClientboundUpdateAttributesPacket(ENTITY, List.of(map.getInstance(attribute))));
            }
        }
    }
    void luck() throws Exception {
        var mob = new AttributeMap(LivingEntity.createLivingAttributes().build());
        MobEffects.UNLUCK.value().addAttributeModifiers(mob, 2);
        if (mob.getInstance(Attributes.LUCK) != null) throw new AssertionError("unexpected mob Luck");
        for (var first : List.of(MobEffects.LUCK, MobEffects.UNLUCK)) {
            var second = first == MobEffects.LUCK ? MobEffects.UNLUCK : MobEffects.LUCK;
            var map = new AttributeMap(Player.createAttributes().build());
            var entries = List.of(map.getInstance(Attributes.LUCK));
            first.value().addAttributeModifiers(map, 1);
            second.value().addAttributeModifiers(map, 1);
            state(new MobEffectInstance(second, 30, 1), true);
            packet(new ClientboundUpdateAttributesPacket(ENTITY, entries));
            first.value().addAttributeModifiers(map, 255);
            packet(new ClientboundUpdateAttributesPacket(ENTITY, entries));
            first.value().addAttributeModifiers(map, 1);
            packet(new ClientboundUpdateAttributesPacket(ENTITY, entries));
            second.value().removeAttributeModifiers(map);
            packet(new ClientboundUpdateAttributesPacket(ENTITY, entries));
            first.value().removeAttributeModifiers(map);
            packet(new ClientboundUpdateAttributesPacket(ENTITY, entries));
        }
    }
    void attackBonuses() throws Exception {
        for (int amp : new int[]{0, 1, 255}) {
            state(new MobEffectInstance(MobEffects.STRENGTH, 1800, amp), true);
        }
        for (int strength : new int[]{-1, 0, 1, 255}) {
            for (int weakness : new int[]{-1, 0, 1, 255}) {
                var map = new AttributeMap(Player.createAttributes().build());
                if (strength >= 0) MobEffects.STRENGTH.value().addAttributeModifiers(map, strength);
                if (weakness >= 0) MobEffects.WEAKNESS.value().addAttributeModifiers(map, weakness);
                var damage = map.getInstance(Attributes.ATTACK_DAMAGE);
                for (double base : new double[]{1, 6, 10}) {
                    damage.setBaseValue(base);
                    out.writeDouble(damage.getValue());
                }
                if (!map.getAttributesToSync().isEmpty()) throw new AssertionError("unexpected attack damage sync");
            }
        }
    }
    void pulses() throws Exception {
        var sources = mock(DamageSources.class);
        var magic = mock(DamageSource.class, RETURNS_SELF);
        when(player.damageSources()).thenReturn(sources);
        when(sources.magic()).thenReturn(magic);
        when(player.getMaxHealth()).thenReturn(20f);
        int[] delta = {0};
        doAnswer(call -> { delta[0] += Math.round((float)call.getArgument(0)); return null; })
            .when(player).heal(anyFloat(), any(org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason.class));
        doAnswer(call -> { delta[0] -= Math.round((float)call.getArgument(2)); return true; })
            .when(player).hurtServer(eq(level), any(), anyFloat());
        for (var holder : List.of(MobEffects.REGENERATION, MobEffects.POISON)) {
            for (int amp : new int[]{0, 1, 2, 3, 5, 6, 31, 32, 255}) {
                for (int duration=257;duration>0;duration--) {
                    var health = (float)(duration % 21);
                    when(player.getHealth()).thenReturn(health);
                    delta[0] = 0;
                    if (holder.value().shouldApplyEffectTickThisTick(duration, amp)) {
                        holder.value().applyEffectTick(level, player, amp);
                    }
                    out.writeInt(delta[0]);
                }
            }
        }
        for (var holder : List.of(MobEffects.INSTANT_HEALTH, MobEffects.INSTANT_DAMAGE)) {
            for (int amp = 0; amp < 2; amp++) {
                delta[0] = 0;
                holder.value().applyEffectTick(level, player, amp);
                out.writeInt(delta[0]);
            }
        }
    }
    @SuppressWarnings("unchecked")
    void foodEffects() throws Exception {
        float[] hearts = {0};
        float[] exhausted = {0};
        when(player.getAbsorptionAmount()).thenAnswer(call -> hearts[0]);
        doAnswer(call -> { hearts[0] = call.getArgument(0); return null; })
            .when(player).setAbsorptionAmount(anyFloat());
        doAnswer(call -> { exhausted[0] = call.getArgument(0); return null; })
            .when(player).causeFoodExhaustion(anyFloat(),
                eq(org.bukkit.event.entity.EntityExhaustionEvent.ExhaustionReason.HUNGER_EFFECT));
        var field = Player.class.getDeclaredField("DATA_PLAYER_ABSORPTION_ID");
        field.setAccessible(true);
        var key = (net.minecraft.network.syncher.EntityDataAccessor<Float>)field.get(null);
        for (int amp : new int[]{0,1,2,3,6,127,255}) {
            exhausted[0]=0;
            MobEffects.HUNGER.value().applyEffectTick(level,player,amp);
            out.writeFloat(exhausted[0]);
            for (float amount : new float[]{0,1.25F,4,12.5F}) {
                hearts[0]=amount;
                MobEffects.ABSORPTION.value().onEffectStarted(player,amp);
                net.minecraft.network.syncher.SynchedEntityData.DataValue.create(key,hearts[0]).write(buf);
                flush();
                hearts[0]=amount;
                out.writeBoolean(MobEffects.ABSORPTION.value().applyEffectTick(level,player,amp));
            }
        }
    }

    // Run the real splash selection and application. Replace the world query
    // with a single live target, and pass the event's original map through.
    void splashes() throws Exception {
        var target = mock(ServerPlayer.class);
        var view = mock(CraftPlayer.class);
        when(view.getHandle()).thenReturn(target);
        when(target.getBukkitEntity()).thenReturn(view);
        when(target.isAffectedByPotions()).thenReturn(true);
        when(target.damageSources()).thenReturn(mock(DamageSources.class));
        var shot = mock(ThrownSplashPotion.class);
        when(shot.level()).thenReturn(level);
        when(shot.getBoundingBox()).thenReturn(new AABB(-.125, 0, -.125, .125, .25, .125));
        when(shot.onHitAsPotion(any(), any(), any())).thenCallRealMethod();
        when(level.getEntitiesOfClass(eq(LivingEntity.class), any(AABB.class))).thenAnswer(call ->
            ((AABB) call.getArgument(1)).intersects(target.getBoundingBox()) ? List.of(target) : List.of());
        var timed = new ArrayList<MobEffectInstance>();
        doAnswer(call -> { timed.add(call.getArgument(0)); return true; })
            .when(target).addEffect(any(), any(), eq(EntityPotionEffectEvent.Cause.POTION_SPLASH));
        int[] delta = {0};
        doAnswer(call -> { delta[0] = Math.round((float) call.getArgument(0)); return null; })
            .when(target).heal(anyFloat(), any(org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason.class));
        doAnswer(call -> { delta[0] = -Math.round((float) call.getArgument(2)); return true; })
            .when(target).hurtServer(eq(level), any(), anyFloat());
        var event = mock(PotionSplashEvent.class);
        double[] intensity = {-1};
        when(event.getAffectedEntities()).thenAnswer(call -> intensity[0] < 0 ? List.of() : List.of(view));
        when(event.getIntensity(view)).thenAnswer(call -> intensity[0]);
        double[][] samples = {
            {0, 0, 0, 0}, {2, 2.125, 0, 0}, {3, 2.125, 0, 0}, {8, 2.125, 0, 0},
            {5, 1, 1.5, 1.25}, {2, 4.08, 0, 0}, {2, 4.079, 0, 0}, {7, 4.125, 0, 0},
            {7, 0, 2.25, 0}, {2, 3.25, 0, 3.25}, {9, -2, -3, -.25},
        };
        out.writeInt(samples.length);
        for (var row : samples) for (double n : row) out.writeDouble(n);
        try (var types = mockStatic(CraftPotionEffectType.class);
             var instant = mockConstruction(io.papermc.paper.event.entity.EntityEffectTickEvent.class,
                 (tick, context) -> when(tick.callEvent()).thenReturn(true));
             var events = mockStatic(CraftEventFactory.class)) {
            events.when(() -> CraftEventFactory.callPotionSplashEvent(eq(shot), isNull(), anyMap()))
                .thenAnswer(call -> {
                    Map<org.bukkit.entity.LivingEntity, Double> affected = call.getArgument(2);
                    intensity[0] = affected.getOrDefault(view, -1.);
                    return event;
                });
            for (var holder : BuiltInRegistries.POTION.listElements().toList()) {
                var stack = PotionContents.createItemStack(Items.SPLASH_POTION, holder);
                var cloud = PotionContents.createItemStack(Items.LINGERING_POTION, holder);
                var contents = stack.get(DataComponents.POTION_CONTENTS);
                out.writeInt(BuiltInRegistries.POTION.getId(holder.value()));
                out.writeInt(contents.getColor());
                for (int i = 0; i <= samples.length; i++) {
                    timed.clear();
                    delta[0] = Integer.MIN_VALUE;
                    if (i == samples.length) {
                        // Isolate a single application from cloud ticking.
                        contents.forEachEffect(effect -> {
                            var type = effect.getEffect().value();
                            if (type.isInstantaneous()) {
                                type.applyInstantaneousEffect(level, shot, null, target, effect.getAmplifier(), 0.5);
                            } else timed.add(effect);
                        }, cloud.get(DataComponents.POTION_DURATION_SCALE));
                    } else {
                        var row = samples[i];
                        shot.tickCount = (int) row[0];
                        double x = row[1], y = row[2], z = row[3];
                        when(target.getBoundingBox()).thenReturn(new AABB(x, y, z, x+.625, y+1.75, z+.625));
                        if (!shot.onHitAsPotion(level, stack, null)) throw new AssertionError();
                        out.writeDouble(intensity[0]);
                    }
                    out.writeInt(delta[0]);
                    out.writeByte(timed.size());
                    for (var effect : timed) {
                        out.writeInt(BuiltInRegistries.MOB_EFFECT.getId(effect.getEffect().value()));
                        out.writeInt(effect.getDuration());
                    }
                }
            }
        }
    }

    void infested() throws Exception {
        var effect = Potions.INFESTED.value().getEffects().getFirst();
        state(effect, true);
        var source = mock(DamageSource.class);
        var victim = mock(ServerPlayer.class);
        when(victim.getLookAngle()).thenReturn(new Vec3(0, 0, 1));
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        when(level.getRandom()).thenReturn(new XoroshiroRandomSource(27));
        var velocities = new ArrayList<Vec3>();
        // Keep the real InfestedMobEffect and EntityType.create difficulty
        // check. Capture motion before the world would add the new entity.
        try (var spawned = mockConstruction(Silverfish.class, (fish, context) ->
            doAnswer(call -> { velocities.add(call.getArgument(0)); return null; })
                .when(fish).setDeltaMovement(any(Vec3.class)))) {
            for (var difficulty : List.of(Difficulty.NORMAL, Difficulty.PEACEFUL)) {
                var random = new XoroshiroRandomSource(777);
                when(victim.getRandom()).thenReturn(random);
                when(level.getDifficulty()).thenReturn(difficulty);
                for (int i = 0; i < 128; ++i) {
                    velocities.clear();
                    effect.onMobHurt(level, victim, source, 1);
                    out.writeByte(velocities.size());
                    for (var v : velocities) out.writeDouble(v.x);
                    out.writeInt(random.nextInt());
                }
            }
        }
    }

    void playerDeathEffects() throws Exception {
        for (var potion : List.of(Potions.OOZING, Potions.WEAVING, Potions.WIND_CHARGED)) {
            state(potion.value().getEffects().getFirst(), true);
        }
        // Folia keeps the player alive as an entity for its respawn scheduler.
        // Mob-only KILLED callbacks must not run at the end of the death animation.
        var target = mock(ServerPlayer.class, call -> switch (call.getMethod().getName()) {
            case "tickDeath" -> call.callRealMethod();
            case "remove", "triggerOnDeathMobEffects" -> throw new AssertionError(call.getMethod());
            default -> RETURNS_DEFAULTS.answer(call);
        });
        when(target.level()).thenReturn(level);
        when(level.canvasConfig()).thenReturn(new io.canvasmc.canvas.WorldConfig());
        target.deathTime = 19;
        var tick = LivingEntity.class.getDeclaredMethod("tickDeath");
        tick.setAccessible(true);
        tick.invoke(target);
        if (!target.broadcastedDeath) throw new AssertionError("missing death animation");
    }
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        try (var out = new DataOutputStream(Files.newOutputStream(Path.of(args[0])))) {
            var trace = new EffectsTrace(access, out);
            try {
                trace.chain(false);
                trace.chain(true);
                // Canvas reads the current region's legacy combat policy
                // when encoding ATTACK_SPEED, even for an empty hand.
                var region = mock(RegionizedWorldData.class);
                var world = RegionizedWorldData.class.getField("world");
                world.setAccessible(true);
                world.set(region, trace.level);
                when(trace.level.canvasConfig()).thenReturn(new io.canvasmc.canvas.WorldConfig());
                try (var scheduler = mockStatic(TickRegionScheduler.class)) {
                    scheduler.when(TickRegionScheduler::getCurrentRegionizedWorldData).thenReturn(region);
                    trace.attributes();
                }
                trace.luck();
                trace.pulses();
                trace.foodEffects();
                trace.splashes();
                trace.attackBonuses();
                trace.playerDeathEffects();
                trace.infested();
            } finally { trace.buf.release(); }
        }
    }
}
