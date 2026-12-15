import java.io.PrintWriter;
import java.lang.reflect.Field;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.world.Difficulty;
import net.minecraft.world.damagesource.DamageSources;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.food.FoodData;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.gamerules.GameRules;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.entity.FoodLevelChangeEvent;
import org.mockito.Answers;
import org.spigotmc.SpigotWorldConfig;
import static org.mockito.Mockito.*;

/** Execute the patched food clock. Supply an unarmored player with
 * no event listeners, health capped at 20 and default Spigot settings. */
public class VitalsTrace {
    private static class State {
        float health;
        boolean damaged;
        FoodData food;
    }

    private static void food(PrintWriter out) throws Exception {
        var state = new State();
        var player = mock(ServerPlayer.class, call -> {
            switch (call.getMethod().getName()) {
                case "getHealth": return state.health;
                case "isHurt": return state.health < 20;
                case "heal":
                    state.health = Math.min(20f, state.health + (float)call.getArgument(0));
                    return null;
                case "causeFoodExhaustion":
                    state.food.addExhaustion(call.getArgument(0));
                    return null;
                case "hurtServer":
                    state.health = Math.max(0, state.health - (float)call.getArgument(2));
                    state.damaged = true;
                    return true;
                default: return Answers.RETURNS_DEFAULTS.answer(call);
            }
        });
        var level = mock(ServerLevel.class);
        var config = mock(SpigotWorldConfig.class);
        config.regenExhaustion = 6f;
        Field spigot = Level.class.getDeclaredField("spigotConfig");
        spigot.setAccessible(true);
        spigot.set(level, config);
        var rules = mock(GameRules.class);
        when(level.getGameRules()).thenReturn(rules);
        when(player.level()).thenReturn(level);
        when(player.damageSources()).thenReturn(mock(DamageSources.class));
        var bukkit = mock(CraftPlayer.class);
        when(player.getBukkitEntity()).thenReturn(bukkit);
        player.connection = mock(ServerGamePacketListenerImpl.class);
        Field timer = FoodData.class.getDeclaredField("tickTimer");
        timer.setAccessible(true);
        try (var events = mockStatic(CraftEventFactory.class)) {
            events.when(() -> CraftEventFactory.callFoodLevelChangeEvent(eq(player), anyInt()))
                .thenAnswer(call -> new FoodLevelChangeEvent(bukkit, (int)call.getArgument(1)));
            for (Difficulty difficulty : Difficulty.values()) {
                when(level.getDifficulty()).thenReturn(difficulty);
                for (boolean regen : new boolean[]{true, false}) {
                    when(rules.get(GameRules.NATURAL_HEALTH_REGENERATION)).thenReturn(regen);
                    for (float[] start : new float[][] {
                        {15,20,5,0}, {19.875f,20,12,4}, {9,20,0.125f,4.00001f}, {19,19,0,0},
                        {14,18,0,0}, {8,17,0,40}, {11,0,0,0}, {1,0,0,0}, {2,1,0,8}
                    }) {
                        state.health = start[0];
                        state.food = new FoodData();
                        state.food.setFoodLevel((int)start[1]);
                        state.food.setSaturation(start[2]);
                        state.food.addExhaustion(start[3]);
                        out.println("initial " + difficulty.ordinal() + " " + regen + " " + state.health
                            + " " + state.food.getFoodLevel() + " " + start[2] + " " + start[3]);
                        for (int t = 0; t < 161 && state.health > 0; ++t) {
                            state.damaged = false;
                            state.food.tick(player);
                            out.println("tick " + state.health + " " + state.food.getFoodLevel() + " "
                                + state.food.getSaturationLevel() + " " + state.food.exhaustionLevel + " "
                                + timer.getInt(state.food) + " " + state.damaged);
                        }
                    }
                }
            }
        }
    }

    private static void fall(PrintWriter out) throws Exception {
        var actor = mock(LivingEntity.class, call -> call.getMethod().getName().equals("calculateFallDamage")
            ? call.callRealMethod() : Answers.RETURNS_DEFAULTS.answer(call));
        when(actor.getAttributeValue(Attributes.SAFE_FALL_DISTANCE)).thenReturn(3.0);
        when(actor.getAttributeValue(Attributes.FALL_DAMAGE_MULTIPLIER)).thenReturn(1.0);
        var method = LivingEntity.class.getDeclaredMethod("calculateFallDamage", double.class, float.class);
        method.setAccessible(true);
        for (float scale : new float[]{0, 0.2f, 0.5f, 1}) {
            for (double distance : new double[]{0, 2, 3, 3.5, 3.999998, 3.9999994, 4, 5, 8, 8.9, 23, 36, 128}) {
                int damage = (int)method.invoke(actor, (double)(float)distance, scale);
                out.println("fall " + distance + " " + scale + " " + Math.max(0, damage));
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var out = new PrintWriter(args[0])) {
            food(out);
            fall(out);
        }
    }
}
