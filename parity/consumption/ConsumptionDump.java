import com.google.gson.JsonArray;
import io.netty.buffer.Unpooled;
import java.util.HexFormat;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.ClientboundRemoveMobEffectPacket;
import net.minecraft.network.protocol.game.ClientboundSoundPacket;
import net.minecraft.network.protocol.game.ClientboundUpdateMobEffectPacket;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.sounds.SoundSource;
import net.minecraft.world.effect.MobEffects;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.gameevent.GameEvent;
import net.minecraft.network.syncher.EntityDataAccessor;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import com.google.gson.JsonObject;
import com.mojang.serialization.JsonOps;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.entity.player.Abilities;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.food.FoodData;
import net.minecraft.world.food.FoodProperties;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.component.ConsumableListener;
import net.minecraft.world.item.consume_effects.*;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import org.bukkit.event.entity.EntityPotionEffectEvent.Cause;
import net.minecraft.world.item.component.SuspiciousStewEffects;
import static org.mockito.Mockito.*;

/** Export the actual default components after vanilla tag and pack loading. */
public class ConsumptionDump {
    private static boolean supportedListener(ConsumableListener listener) {
        return listener instanceof FoodProperties || PotionContents.EMPTY.equals(listener)
            || SuspiciousStewEffects.EMPTY.equals(listener);
    }

    static JsonObject action(ConsumeEffect operation) {
        var row = new JsonObject();
        if (operation instanceof ApplyStatusEffectsConsumeEffect add) {
            row.addProperty("action", "apply");
            row.addProperty("probability", add.probability());
            var effects = new JsonArray();
            for (var effect : add.effects()) {
                if (effect.hiddenEffect != null || effect.getEffect().value().isInstantaneous()) return null;
                var rec = new JsonObject();
                rec.addProperty("effect", effect.getEffect().getRegisteredName());
                rec.addProperty("duration", effect.getDuration());
                rec.addProperty("amplifier", effect.getAmplifier());
                rec.addProperty("ambient", effect.isAmbient());
                rec.addProperty("visible", effect.isVisible());
                rec.addProperty("icon", effect.showIcon());
                rec.addProperty("instant", false);
                effects.add(rec);
            }
            row.add("effects",effects);
        } else if (operation instanceof RemoveStatusEffectsConsumeEffect remove) {
            row.addProperty("action", "remove");
            var ids = new JsonArray();
            for (var effect : remove.effects()) ids.add(effect.getRegisteredName());
            row.add("effects",ids);
        } else if (operation instanceof ClearAllStatusEffectsConsumeEffect) {
            row.addProperty("action", "clear");
        } else {
            return null;
        }
        return row;
    }

    static void dump(RegistryAccess.Frozen access, Path path) throws IOException {
        var root = new JsonObject();
        var version = SharedConstants.getCurrentVersion();
        root.addProperty("format", 2);
        root.addProperty("protocol", version.protocolVersion());
        root.addProperty("data_version", version.dataVersion().version());
        var ops = access.createSerializationContext(JsonOps.INSTANCE);
        var entries = new JsonArray();
        for (var item : BuiltInRegistries.ITEM) {
            var stack = new ItemStack(item);
            var use = stack.get(DataComponents.CONSUMABLE);
            if (use == null) continue;
            var food = stack.get(DataComponents.FOOD);
            var remainder = stack.get(DataComponents.USE_REMAINDER);
            var entry = new JsonObject();
            entry.addProperty("id", BuiltInRegistries.ITEM.getKey(item).toString());
            entry.addProperty("ticks", use.consumeTicks());
            entry.addProperty("animation", use.animation().getSerializedName());
            entry.addProperty("sound", use.sound().getRegisteredName());
            entry.addProperty("particles", use.hasConsumeParticles());
            if (food != null) {
                entry.addProperty("nutrition", food.nutrition());
                entry.addProperty("saturation", food.saturation());
                entry.addProperty("can_always_eat", food.canAlwaysEat());
            }
            if (remainder != null) {
                entry.add("remainder", ItemStack.CODEC.encodeStart(ops, remainder.convertInto().create()).getOrThrow());
            }
            var actions = use.onConsumeEffects();
            JsonObject operation = actions.size() == 1 ? action(actions.getFirst()) : null;
            if (operation != null) entry.add("operation", operation);
            boolean unsupported = (!actions.isEmpty() && operation == null) || stack.has(DataComponents.USE_COOLDOWN)
                || stack.getAllOfType(ConsumableListener.class).anyMatch(listener -> !supportedListener(listener));
            entry.addProperty("unsupported", unsupported);
            entries.add(entry);
        }
        root.add("entries", entries);
        Files.createDirectories(path.getParent());
        var temp = Files.createTempFile(path.getParent(), "consumption-", ".tmp");
        try {
            Files.writeString(temp, root.toString());
            Files.move(temp, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(temp);
        }
        Bootstrap.realStdoutPrintln("TRACE consumables " + entries.size());
    }

    @SuppressWarnings("unchecked")
    private static void flags(RegistryAccess.Frozen access, Path path) throws Exception {
        var field = LivingEntity.class.getDeclaredField("DATA_LIVING_ENTITY_FLAGS");
        field.setAccessible(true);
        var key = (EntityDataAccessor<Byte>)field.get(null);
        var entity = mock(Player.class);
        var synced = mock(SynchedEntityData.class);
        var data = Entity.class.getDeclaredField("entityData");
        data.setAccessible(true);
        data.set(entity, synced);
        byte[] current = {4};
        when(synced.get(key)).thenAnswer(call -> current[0]);
        doAnswer(call -> { current[0] = (Byte)call.getArgument(1); return null; })
            .when(synced).set(eq(key), anyByte());
        doCallRealMethod().when(entity).setLivingEntityFlag(anyInt(),anyBoolean());
        var packets = new ArrayList<String>();
        for (boolean off : new boolean[]{true,false}) {
            for (boolean active : new boolean[]{true,false}) {
                entity.setLivingEntityFlag(1,active);
                if (active) entity.setLivingEntityFlag(2,off);
                var buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
                try {
                    buf.writeVarInt(16777);
                    SynchedEntityData.DataValue.create(key, current[0]).write(buf);
                    buf.writeByte(255);
                    byte[] bytes = new byte[buf.readableBytes()];
                    buf.readBytes(bytes);
                    packets.add(HexFormat.of().formatHex(bytes));
                } finally { buf.release(); }
            }
        }
        Files.write(path, packets);
    }

    private static void trace(Path path) throws Exception {
        var player = mock(Player.class);
        var abilities = new Abilities();
        var hunger = new FoodData();
        var foodField = Player.class.getDeclaredField("foodData");
        foodField.setAccessible(true);
        foodField.set(player, hunger);
        var abilitiesField = Player.class.getDeclaredField("abilities");
        abilitiesField.setAccessible(true);
        abilitiesField.set(player, abilities);
        doCallRealMethod().when(player).canEat(anyBoolean());
        var rows = new JsonArray();
        for (var item : BuiltInRegistries.ITEM) {
            var initial = new ItemStack(item);
            var use = initial.get(DataComponents.CONSUMABLE);
            if (use == null) continue;
            var food = initial.get(DataComponents.FOOD);
            var remainder = initial.get(DataComponents.USE_REMAINDER);
            for (int n : new int[]{1, Math.min(3, initial.getMaxStackSize())}) {
                for (int state : new int[]{0, 1, 2}) {
                    boolean creative = state == 2;
                    int foodLevel = state == 0 ? 9 : 20;
                    hunger.setFoodLevel(foodLevel);
                    abilities.invulnerable = creative;
                    when(player.hasInfiniteMaterials()).thenReturn(creative);
                    var hand = n == 1 ? InteractionHand.MAIN_HAND : InteractionHand.OFF_HAND;
                    var stack = new ItemStack(item, n);
                    boolean accepted = use.startConsuming(player, stack, hand) == InteractionResult.CONSUME;
                    var row = new JsonObject();
                    row.addProperty("item", BuiltInRegistries.ITEM.getKey(item).toString());
                    row.addProperty("count", n);
                    row.addProperty("creative", creative);
                    row.addProperty("food", foodLevel);
                    row.addProperty("accepted", accepted);
                    if (accepted) {
                        var emissions = new JsonArray();
                        int duration = stack.getUseDuration(player);
                        for (int tick = duration; tick > 0; --tick) {
                            emissions.add(use.shouldEmitParticlesAndSounds(tick));
                        }
                        row.add("emissions", emissions);
                        var newFood = new FoodData();
                        newFood.setFoodLevel(foodLevel);
                        newFood.setSaturation(0);
                        if (food != null) newFood.eat(food);
                        row.addProperty("after", newFood.getFoodLevel());
                        row.addProperty("saturation", newFood.getSaturationLevel());
                        List<ItemStack> extras = new ArrayList<>();
                        stack.consume(1, player);
                        if (remainder != null) {
                            stack = remainder.convertIntoRemainder(stack, n, creative, extras::add);
                        }
                        if (!stack.isEmpty()) {
                            row.addProperty("held", BuiltInRegistries.ITEM.getKey(stack.getItem()).toString());
                            row.addProperty("held_count", stack.getCount());
                        }
                        if (!extras.isEmpty()) row.addProperty("extra", BuiltInRegistries.ITEM.getKey(extras.getFirst().getItem()).toString());
                    }
                    rows.add(row);
                }
            }
        }
        Files.writeString(path, rows.toString());
    }

    static void effects(Path path) throws Exception {
        var player = mock(Player.class);
        var random = new LegacyRandomSource(0);
        when(player.getRandom()).thenReturn(random);
        List<String> applied = new ArrayList<>();
        when(player.addEffect(any(MobEffectInstance.class),any(Cause.class))).thenAnswer(call -> {
            var effect = call.<MobEffectInstance>getArgument(0);
            applied.add(effect.getEffect().getRegisteredName() + " " + effect.getAmplifier() + " " + effect.getDuration());
            return true;
        });
        when(player.removeEffect(any(),any(Cause.class))).thenAnswer(call -> {
            net.minecraft.core.Holder<net.minecraft.world.effect.MobEffect> holder = call.getArgument(0);
            applied.add("remove " + holder.getRegisteredName());
            return true;
        });
        when(player.removeAllEffects(any(Cause.class))).thenAnswer(call -> {
            applied.add("clear");
            return true;
        });
        var rows = new JsonArray();
        for (var item : BuiltInRegistries.ITEM) {
            var stack = new ItemStack(item);
            var use = stack.get(DataComponents.CONSUMABLE);
            if (use == null || use.onConsumeEffects().size() != 1) continue;
            var operation = use.onConsumeEffects().getFirst();
            if (action(operation) == null) continue;
            for (int i = 0; i < 64; i++) {
                int seed = 777 + i * 4711;
                random.setSeed(seed);
                applied.clear();
                operation.apply(null, stack, player, Cause.FOOD);
                var row = new JsonObject();
                row.addProperty("item",BuiltInRegistries.ITEM.getKey(item).toString());
                row.addProperty("seed",seed);
                row.addProperty("next",random.nextInt());
                var entries = new JsonArray();
                for (String change : applied) entries.add(change);
                row.add("events",entries);
                rows.add(row);
            }
        }
        Files.writeString(path, rows.toString());
    }

    private static <T> String encode(RegistryAccess.Frozen access, StreamCodec<RegistryFriendlyByteBuf, T> codec, T packet) {
        var buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        try {
            codec.encode(buf, packet);
            byte[] bytes = new byte[buf.readableBytes()];
            buf.readBytes(bytes);
            return HexFormat.of().formatHex(bytes);
        } finally { buf.release(); }
    }

    // OminousBottleAmplifier is a stack listener, not an ApplyStatusEffectsConsumeEffect.
    // Run the whole consumer, retaining the real listener and PlaySoundConsumeEffect.
    static void ominous(RegistryAccess.Frozen access, Path path) throws Exception {
        var stack = new ItemStack(Items.OMINOUS_BOTTLE, 2);
        var use = stack.get(DataComponents.CONSUMABLE);
        var player = mock(Player.class);
        var level = mock(Level.class);
        when(player.getRandom()).thenReturn(new LegacyRandomSource(777));
        when(player.blockPosition()).thenReturn(new BlockPos(-4, 80, 6));
        doCallRealMethod().when(player).getSoundSource();
        var row = new JsonObject();
        var order = new JsonArray();
        var incoming = new ArrayList<MobEffectInstance>();
        doAnswer(call -> {
            order.add(call.<SoundEvent>getArgument(0).location().toString());
            return null;
        }).when(player).playSound(any(SoundEvent.class), anyFloat(), anyFloat());
        when(player.addEffect(any(MobEffectInstance.class))).thenAnswer(call -> {
            var effect = call.<MobEffectInstance>getArgument(0);
            order.add(effect.getEffect().getRegisteredName());
            incoming.add(effect);
            return true;
        });
        doCallRealMethod().when(level).playSound(isNull(), any(BlockPos.class), any(SoundEvent.class),
            any(SoundSource.class), anyFloat(), anyFloat());
        doAnswer(call -> {
            var sound = call.<SoundEvent>getArgument(4);
            var source = call.<SoundSource>getArgument(5);
            order.add(sound.location().toString());
            var packet = new ClientboundSoundPacket(BuiltInRegistries.SOUND_EVENT.wrapAsHolder(sound), source,
                call.getArgument(1), call.getArgument(2), call.getArgument(3), call.getArgument(6), call.getArgument(7), 777L);
            row.addProperty("dispose", encode(access, ClientboundSoundPacket.STREAM_CODEC, packet));
            return null;
        }).when(level).playSound(isNull(), anyDouble(), anyDouble(), anyDouble(), any(SoundEvent.class),
            any(SoundSource.class), anyFloat(), anyFloat());
        doAnswer(call -> {
            order.add("drink " + stack.getCount());
            return null;
        }).when(player).gameEvent(eq(GameEvent.DRINK));
        use.onConsume(level, player, stack);
        order.add("held " + stack.getCount());
        row.add("order", order);
        verify(player, never()).removeEffect(any());
        if (incoming.size() != 1) throw new AssertionError("unexpected listener count");
        var add = incoming.getFirst();
        row.addProperty("update", encode(access, ClientboundUpdateMobEffectPacket.STREAM_CODEC,
            new ClientboundUpdateMobEffectPacket(16777, add, true)));
        var stronger = new MobEffectInstance(MobEffects.BAD_OMEN, 30, 4, false, false, true);
        row.addProperty("changed", stronger.update(add));
        row.addProperty("stronger", encode(access, ClientboundUpdateMobEffectPacket.STREAM_CODEC,
            new ClientboundUpdateMobEffectPacket(16777, stronger, false)));
        row.addProperty("hidden", encode(access, ClientboundUpdateMobEffectPacket.STREAM_CODEC,
            new ClientboundUpdateMobEffectPacket(16777, stronger.hiddenEffect, false)));

        // On a PlayerItemConsumeEvent veto Paper first undoes client prediction.
        var serverPlayer = mock(ServerPlayer.class);
        when(serverPlayer.getId()).thenReturn(16777);
        var packets = new ArrayList<Packet<? super ClientGamePacketListener>>();
        stack.getAllOfType(ConsumableListener.class).forEach(listener -> listener.cancelUsingItem(serverPlayer, stack, packets));
        if (packets.size() != 1 || !(packets.getFirst() instanceof ClientboundRemoveMobEffectPacket remove)) {
            throw new AssertionError("unexpected listener cancellation");
        }
        row.addProperty("remove", encode(access, ClientboundRemoveMobEffectPacket.STREAM_CODEC, remove));
        Files.writeString(path, row.toString());
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        dump(access, Path.of(args[0]));
        if (args.length > 1) {
            var tracePath = Path.of(args[1]);
            trace(tracePath);
            flags(access,tracePath.resolveSibling("flags.hex"));
            effects(tracePath.resolveSibling("effects.json"));
            ominous(access, tracePath.resolveSibling("ominous.json"));
        }
    }
}
