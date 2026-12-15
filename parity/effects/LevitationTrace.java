import io.papermc.paper.event.entity.EntityEffectTickEvent;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.damagesource.DamageSources;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.effect.MobEffects;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.phys.Vec3;
import org.bukkit.craftbukkit.potion.CraftPotionEffectType;
import org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason;
import static org.mockito.Mockito.*;

/** Supply unobstructed motion and observe health callbacks before damage mitigation. */
public final class LevitationTrace {
    private final ServerLevel level = mock(ServerLevel.class);
    private final DamageSources sources = mock(DamageSources.class);
    private final DamageSource magic = mock(DamageSource.class);
    private MobEffectInstance lift;
    private Vec3 motion;
    private boolean inverted;
    private String dose;

    private void accept(String kind, float amount) {
        if (dose != null) throw new AssertionError("multiple effects per tick");
        dose = kind + " " + (int) amount;
    }

    private final LivingEntity entity = mock(LivingEntity.class, call -> switch (call.getMethod().getName()) {
        case "getAttributeValue" -> 1.0D; // AIR_DRAG_MODIFIER
        case "getDeltaMovement" -> motion;
        case "setDeltaMovement" -> {
            motion = call.getArguments().length == 1 ? call.getArgument(0)
                : new Vec3((double) call.getArgument(0), (double) call.getArgument(1), (double) call.getArgument(2));
            yield null;
        }
        case "getEffect" -> call.getArgument(0) == MobEffects.LEVITATION ? lift : null;
        case "isInvertedHealAndHarm" -> inverted;
        case "damageSources" -> sources;
        case "heal" -> {
            if (call.getArgument(1) != RegainReason.MAGIC) throw new AssertionError("healing reason");
            accept("heal", call.getArgument(0));
            yield null;
        }
        case "hurtServer" -> {
            if (call.getArgument(1) != magic) throw new AssertionError("damage source");
            accept("magic", call.getArgument(2));
            yield true;
        }
        default -> RETURNS_DEFAULTS.answer(call);
    });

    private void trace(Path path) throws Exception {
        when(sources.magic()).thenReturn(magic);
        var travel = LivingEntity.class.getDeclaredMethod("travelInAir", Vec3.class);
        travel.setAccessible(true);
        try (var out = Files.newBufferedWriter(path);
             var types = mockStatic(CraftPotionEffectType.class);
             var events = mockConstruction(EntityEffectTickEvent.class,
                 (event, context) -> when(event.callEvent()).thenReturn(true))) {
            for (int amp = 0; amp <= 255; amp++) {
                lift = new MobEffectInstance(MobEffects.LEVITATION, 200, amp);
                for (double y : new double[]{-3.25, -0.25, 0, 0.02, 0.42, 1, 12.5}) {
                    motion = new Vec3(0, y, 0);
                    travel.invoke(entity, Vec3.ZERO);
                    out.write("air " + amp + " " + y + " " + motion.y + "\n");
                }
                for (boolean undead : new boolean[]{false, true}) {
                    inverted = undead;
                    for (boolean harm : new boolean[]{false, true}) {
                        var holder = harm ? MobEffects.INSTANT_DAMAGE : MobEffects.INSTANT_HEALTH;
                        for (int duration : new int[]{2, -1}) {
                            var effect = new MobEffectInstance(holder, duration, amp);
                            for (int age = 0; age < 2; age++) {
                                dose = null;
                                entity.tickCount = age;
                                boolean keep = effect.tickServer(level, entity, () -> { throw new AssertionError("downgrade"); });
                                out.write("tick " + amp + " " + inverted + " " + harm + " " + duration + " " + age
                                    + " " + (dose == null ? "none 0" : dose) + " " + keep + " " + effect.getDuration() + "\n");
                            }
                        }
                    }
                }
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        new LevitationTrace().trace(Path.of(args[0]));
    }
}
