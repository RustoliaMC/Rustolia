import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import io.netty.buffer.Unpooled;
import it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap;
import java.util.ArrayList;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponentPatch;
import net.minecraft.core.component.DataComponents;
import net.minecraft.nbt.NbtOps;
import net.minecraft.network.HashedStack;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.HashOps;
import net.minecraft.world.damagesource.DamageSources;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.effect.MobEffects;
import net.minecraft.world.entity.ai.attributes.AttributeModifier;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.food.FoodData;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.component.ConsumableListener;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.entity.FoodLevelChangeEvent;
import org.mockito.MockedStatic;
import static org.mockito.Mockito.*;

/** Java stack encodings, prediction and stew listener behavior on the actual recipe output. */
final class CraftingComponents implements AutoCloseable {
    private final RegistryAccess.Frozen access;
    private final RegistryFriendlyByteBuf buf;
    private final MockedStatic<MinecraftServer> server;

    CraftingComponents(RegistryAccess.Frozen access) {
        this.access = access;
        this.buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        var instance = mock(MinecraftServer.class);
        when(instance.registryAccess()).thenReturn(access);
        server = mockStatic(MinecraftServer.class);
        server.when(MinecraftServer::getServer).thenReturn(instance);
    }

    private JsonArray bytes() {
        var data = new JsonArray();
        while (buf.isReadable()) data.add(buf.readUnsignedByte());
        buf.clear();
        return data;
    }

    JsonArray saved(ItemStack stack) {
        buf.writeNbt(ItemStack.CODEC.encodeStart(access.createSerializationContext(NbtOps.INSTANCE), stack).getOrThrow());
        return bytes();
    }

    JsonArray preview(int id, int state, ItemStack stack) {
        ClientboundContainerSetSlotPacket.STREAM_CODEC.encode(buf, new ClientboundContainerSetSlotPacket(id, state, 0, stack));
        return bytes();
    }

    void record(JsonObject row, ItemStack stack) {
        ItemStack.OPTIONAL_STREAM_CODEC.encode(buf, stack);
        row.add("wire", bytes());
        DataComponentPatch.DELIMITED_STREAM_CODEC.encode(buf, stack.getComponentsPatch());
        row.add("creative", bytes());
        var changes = new Int2ObjectOpenHashMap<HashedStack>();
        changes.put(36, HashedStack.EMPTY);
        var hashes = access.createSerializationContext(HashOps.CRC32C_INSTANCE);
        var carried = HashedStack.create(stack, component -> component.encodeValue(hashes).getOrThrow().asInt());
        ServerboundContainerClickPacket.STREAM_CODEC.encode(buf,
            new ServerboundContainerClickPacket(0, 0, (short)36, (byte)0, ContainerInput.PICKUP, changes, carried));
        row.add("click", bytes());
        if (stack.is(Items.SUSPICIOUS_STEW)) stew(row, stack.copy());
    }

    private void stew(JsonObject row, ItemStack stack) {
        var player = mock(ServerPlayer.class);
        var level = mock(ServerLevel.class);
        var bukkit = mock(CraftPlayer.class);
        var food = new FoodData();
        food.setFoodLevel(10);
        food.setSaturation(0);
        when(player.getId()).thenReturn(16777);
        when(player.getRandom()).thenReturn(new LegacyRandomSource(777));
        when(player.getFoodData()).thenReturn(food);
        when(player.getBukkitEntity()).thenReturn(bukkit);
        when(player.damageSources()).thenReturn(mock(DamageSources.class));
        var added = new ArrayList<MobEffectInstance>();
        when(player.addEffect(any(MobEffectInstance.class))).thenAnswer(call -> {
            added.add(call.getArgument(0));
            row.addProperty("food_at_effect", food.getFoodLevel());
            return true;
        });
        var packets = new ArrayList<Packet<? super ClientGamePacketListener>>();
        stack.getAllOfType(ConsumableListener.class).forEach(listener -> listener.cancelUsingItem(player, stack, packets));
        if (packets.size() != 1 || !(packets.getFirst() instanceof ClientboundRemoveMobEffectPacket remove)) {
            throw new AssertionError("unexpected stew cancellation");
        }
        ClientboundRemoveMobEffectPacket.STREAM_CODEC.encode(buf, remove);
        row.add("remove", bytes());

        // Keep the real listeners and uncancelled FoodLevelChangeEvent. The
        // isolated player has no live connection, advancement tracker or stats.
        try (var events = mockStatic(CraftEventFactory.class)) {
            events.when(() -> CraftEventFactory.callFoodLevelChangeEvent(eq(player), anyInt(), eq(stack)))
                .thenAnswer(call -> new FoodLevelChangeEvent(bukkit, (int)call.getArgument(1)));
            events.when(() -> CraftEventFactory.callFoodLevelChangeEvent(eq(player), anyInt()))
                .thenAnswer(call -> new FoodLevelChangeEvent(bukkit, (int)call.getArgument(1)));
            var use = stack.get(DataComponents.CONSUMABLE);
            stack.getAllOfType(ConsumableListener.class).forEach(listener -> listener.onConsume(level, player, stack, use));
            if (added.size() != 1) throw new AssertionError("unexpected stew effects");
            var effect = added.getFirst();
            ClientboundUpdateMobEffectPacket.STREAM_CODEC.encode(buf, new ClientboundUpdateMobEffectPacket(16777, effect, true));
            row.add("update", bytes());
            buf.writeNbt(MobEffectInstance.CODEC.encodeStart(access.createSerializationContext(NbtOps.INSTANCE), effect).getOrThrow());
            row.add("active", bytes());

            var pulses = new JsonArray();
            var type = effect.getEffect().value();
            when(player.hasEffect(MobEffects.BLINDNESS)).thenReturn(effect.getEffect() == MobEffects.BLINDNESS);
            doCallRealMethod().when(player).isMobilityRestricted();
            row.addProperty("mobility_restricted", player.isMobilityRestricted());
            row.addProperty("attack_damage", 0.0);
            type.createModifiers(effect.getAmplifier(), (attribute, modifier) -> {
                if (attribute == Attributes.ATTACK_DAMAGE) {
                    if (attribute.value().isClientSyncable() || modifier.operation() != AttributeModifier.Operation.ADD_VALUE) {
                        throw new AssertionError("unexpected attack modifier");
                    }
                    row.addProperty("attack_damage", modifier.amount());
                }
            });
            for (int duration = effect.getDuration(); duration > 0; --duration) {
                if (type.shouldApplyEffectTickThisTick(duration, effect.getAmplifier())) {
                    pulses.add(duration);
                    if (effect.getEffect() == MobEffects.SATURATION || effect.getEffect() == MobEffects.WITHER) {
                        type.applyEffectTick(level, player, effect.getAmplifier());
                    }
                }
            }
            if (effect.getEffect() == MobEffects.WITHER) {
                verify(player, times(pulses.size())).hurtServer(eq(level), any(), eq(1.0F));
            }
            row.add("pulses", pulses);
            row.addProperty("food", food.getFoodLevel());
            row.addProperty("saturation", food.getSaturationLevel());
            var remainder = stack.get(DataComponents.USE_REMAINDER);
            stack.consume(1, player);
            var held = remainder.convertIntoRemainder(stack, 1, false, extra -> { throw new AssertionError(); });
            row.add("held", saved(held));
        }
    }

    @Override public void close() {
        server.close();
        buf.release();
    }
}
