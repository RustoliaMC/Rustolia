import com.google.common.base.Function;
import java.nio.file.Path;
import java.util.UUID;
import net.minecraft.SharedConstants;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.Registries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.Difficulty;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.damagesource.DamageTypes;
import net.minecraft.world.entity.player.Abilities;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.food.FoodData;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.gamerules.GameRules;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.event.entity.EntityExhaustionEvent.ExhaustionReason;
import org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason;
import org.bukkit.event.player.PlayerItemConsumeEvent;
import org.bukkit.inventory.EquipmentSlot;
import static org.mockito.Mockito.*;

/** In-process Java reference for the live fixture. Use the real FoodData
 * clock, LivingEntity.heal and Player.causeFoodExhaustion with a minimal
 * server player handle. There is no Rust server or network connection. */
public final class LifeReference {
    private static void set(ServerPlayer handle, String key, Object value) throws Exception {
        var field = Player.class.getDeclaredField(key);
        field.setAccessible(true);
        field.set(handle, value);
    }

    static void run(CraftServer server, ServerLevel level) throws Exception {
        var rules = mock(GameRules.class);
        when(rules.get(GameRules.NATURAL_HEALTH_REGENERATION)).thenReturn(true);
        when(level.getGameRules()).thenReturn(rules);
        when(level.getDifficulty()).thenReturn(Difficulty.NORMAL);
        when(level.getCraftServer()).thenReturn(server);
        var player = mock(CraftPlayer.class, EntityAdapterDefaults::mockDefault);
        when(server.isOwnedByCurrentRegion(player)).thenReturn(true);
        when(player.getServer()).thenReturn(server);
        when(player.getUniqueId()).thenReturn(new UUID(0, 1));
        var handle = mock(ServerPlayer.class);
        when(handle.level()).thenReturn(level);
        when(handle.getBukkitEntity()).thenReturn(player);
        var food = new FoodData();
        set(handle, "foodData", food);
        set(handle, "abilities", new Abilities());
        handle.valid = true;
        float[] health = {20};
        when(handle.getHealth()).thenAnswer(call -> health[0]);
        when(handle.isHurt()).thenAnswer(call -> health[0] < 20);
        doAnswer(call -> {
            float amount = call.getArgument(0);
            health[0] = Math.clamp(amount, 0, 20);
            return null;
        }).when(handle).setHealth(anyFloat());
        when(player.getHealth()).thenAnswer(call -> (double) health[0]);
        when(player.getMaxHealth()).thenReturn(20.0);
        when(player.getFoodLevel()).thenAnswer(call -> food.getFoodLevel());
        when(player.getSaturation()).thenAnswer(call -> food.getSaturationLevel());
        when(player.getExhaustion()).thenAnswer(call -> food.exhaustionLevel);
        doCallRealMethod().when(handle).heal(anyFloat(), any(RegainReason.class), anyBoolean());
        doCallRealMethod().when(handle).causeFoodExhaustion(anyFloat(), any(ExhaustionReason.class));
        doAnswer(call -> {
            Bootstrap.realStdoutPrintln("LIFE EVENT " + call.getArgument(0));
            return null;
        }).when(player).sendMessage(anyString());

        var holder = CraftRegistry.getMinecraftRegistry().lookupOrThrow(Registries.DAMAGE_TYPE).getOrThrow(DamageTypes.FALL);
        Function<Double, Double> zero = ignored -> 0.0;
        for (int i = 0; i < 2; i++) {
            var hit = CraftEventFactory.handleLivingEntityDamageEvent(handle, new DamageSource(holder),
                5, 0, 0, 0, 0, 0, 0, 0, zero, zero, zero, zero, zero, zero, zero);
            if (!hit.isCancelled()) handle.setHealth(handle.getHealth() - (float) hit.getFinalDamage());
        }
        for (int i = 0; i < 21; i++) food.tick(handle);
        for (int i = 0; i < 4; i++) {
            var item = i == 2 ? new ItemStack(Items.APPLE) : new ItemStack(Items.BREAD, 2);
            var hand = i == 2 ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND;
            var use = new PlayerItemConsumeEvent(player, CraftItemStack.asBukkitCopy(item), hand);
            server.getPluginManager().callEvent(use);
            if (!use.isCancelled()) food.eat(item.get(DataComponents.FOOD), item, handle);
        }
        Bootstrap.realStdoutPrintln("LIFE RESULT " + health[0] + " " + food.getFoodLevel()
            + " " + food.getSaturationLevel() + " " + food.exhaustionLevel);
        AwardReference.run(level, player, handle);
        EnvironmentProbe.run(server.getPluginManager(), player);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        CraftRegistry.setMinecraftRegistry(RegistryDump.load().compositeAccess());
        PluginProbe.foodReference(Path.of(args[0]), Path.of(args[1]));
    }
}
