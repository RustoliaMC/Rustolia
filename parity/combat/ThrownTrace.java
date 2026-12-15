import ca.spottedleaf.moonrise.common.util.TickThread;
import io.papermc.paper.configuration.WorldConfiguration;
import java.io.BufferedWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.function.Predicate;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.projectile.ThrowableProjectile;
import net.minecraft.world.entity.projectile.throwableitemprojectile.AbstractThrownPotion;
import net.minecraft.world.entity.projectile.throwableitemprojectile.Snowball;
import net.minecraft.world.entity.projectile.throwableitemprojectile.ThrownEgg;
import net.minecraft.world.entity.projectile.throwableitemprojectile.ThrownExperienceBottle;
import net.minecraft.world.entity.projectile.throwableitemprojectile.ThrownLingeringPotion;
import net.minecraft.world.entity.projectile.throwableitemprojectile.ThrownSplashPotion;
import net.minecraft.world.entity.projectile.throwableitemprojectile.ThrownEnderpearl;
import net.minecraft.world.item.EnderpearlItem;
import net.minecraft.world.item.EggItem;
import net.minecraft.world.item.SnowballItem;
import net.minecraft.world.item.ThrowablePotionItem;
import net.minecraft.world.level.BlockGetter;
import net.minecraft.world.level.ClipContext;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import net.minecraft.world.phys.*;
import static org.mockito.Mockito.*;

/** Real shootFromRotation, ThrowableProjectile.tick, ProjectileUtil and
 * BlockGetter.clip. Supply loaded blocks, non-riding entities, initial eye
 * position, water contact and an owned region. Stop before impact effects. */
public final class ThrownTrace {
    private Vec3 pos;
    private HitResult hit;
    private int wall;
    private List<Entity> entities = List.of();
    private final BlockGetter blocks = mock(BlockGetter.class, call -> switch (call.getMethod().getName()) {
        case "getBlockStateIfLoaded", "getBlockState" -> {
            BlockPos p = call.getArgument(0);
            yield (p.getZ() == wall ? Blocks.STONE : Blocks.AIR).defaultBlockState();
        }
        default -> call.callRealMethod();
    });
    private final ServerLevel level = mock(ServerLevel.class, call -> switch (call.getMethod().getName()) {
        case "clipIncludingBorder" -> blocks.clip((ClipContext) call.getArgument(0));
        case "getEntities" -> {
            AABB area = call.getArgument(1);
            Predicate<Entity> matches = call.getArgument(2);
            yield entities.stream().filter(e -> e.getBoundingBox().intersects(area)).filter(matches).toList();
        }
        default -> RETURNS_DEFAULTS.answer(call);
    });

    private static void field(Entity entity, String name, Object value) throws Exception {
        var field = Entity.class.getDeclaredField(name);
        field.setAccessible(true);
        field.set(entity, value);
    }

    private static String xyz(Vec3 v) {
        return v.x + " " + v.y + " " + v.z;
    }

    private void shot(BufferedWriter out, String item, long seed, float yaw, float pitch, boolean ground,
                      Vec3 inherited, boolean water, int wall, AABB... targets) throws Exception {
        var paper = mock(WorldConfiguration.class);
        paper.misc = paper.new Misc();
        when(level.paperConfig()).thenReturn(paper);
        var shooter = mock(Entity.class);
        when(shooter.level()).thenReturn(level);
        when(shooter.onGround()).thenReturn(ground);
        when(shooter.getKnownMovement()).thenReturn(inherited);
        this.pos = new Vec3(40.5, 64.0 + 1.62F - 0.1F, 40.5);
        this.wall = wall;
        this.hit = null;
        entities = new java.util.ArrayList<>();
        out.write("shot " + item + " " + seed + " " + yaw + " " + pitch + " " + ground + " "
            + xyz(inherited) + " " + water + " " + wall + "\n");
        for (var box : targets) {
            var target = mock(Entity.class);
            when(target.getId()).thenReturn(10 + entities.size());
            when(target.getBoundingBox()).thenReturn(box);
            when(target.canBeHitByProjectile()).thenReturn(true);
            entities.add(target);
            out.write("box " + target.getId() + " " + box.minX + " " + box.minY + " " + box.minZ
                + " " + box.maxX + " " + box.maxY + " " + box.maxZ + "\n");
        }
        Class<? extends ThrowableProjectile> type = switch (item) {
            case "experience_bottle" -> ThrownExperienceBottle.class;
            case "splash_potion" -> ThrownSplashPotion.class;
            case "lingering_potion" -> ThrownLingeringPotion.class;
            case "ender_pearl" -> ThrownEnderpearl.class;
            case "snowball" -> Snowball.class;
            default -> ThrownEgg.class;
        };
        var projectile = mock(type, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "getOwner" -> null;
            case "level" -> level;
            case "setPos" -> { pos = call.getArgument(0); yield null; }
            case "position" -> pos;
            case "getY" -> pos.y;
            case "getBoundingBox" -> AABB.ofSize(pos.add(0, 0.125, 0), 0.25, 0.25, 0.25);
            case "isInWater" -> water && ((Entity) call.getMock()).tickCount > 1;
            case "isNoGravity", "isDescending" -> false;
            case "applyEffectsFromBlocks", "baseTick", "gameEvent" -> null;
            case "preHitTargetOrDeflectSelf" -> { hit = call.getArgument(0); yield null; }
            default -> call.callRealMethod();
        }));
        field(projectile, "random", new LegacyRandomSource(seed));
        field(projectile, "despawnTime", -1);
        // Launch parameters from each item use method.
        if (projectile instanceof AbstractThrownPotion) {
            projectile.shootFromRotation(shooter, pitch, yaw, -20, ThrowablePotionItem.PROJECTILE_SHOOT_POWER, 1);
        } else if (projectile instanceof ThrownExperienceBottle) {
            projectile.shootFromRotation(shooter, pitch, yaw, -20, 0.7F, 1);
        } else if (item.equals("ender_pearl")) {
            projectile.shootFromRotation(shooter, pitch, yaw, 0, EnderpearlItem.PROJECTILE_SHOOT_POWER, 1);
        } else {
            projectile.shootFromRotation(shooter, pitch, yaw, 0,
                item.equals("snowball") ? SnowballItem.PROJECTILE_SHOOT_POWER : EggItem.PROJECTILE_SHOOT_POWER, 1);
        }
        for (int tick = 0; tick <= 12; tick++) {
            if (tick != 0) {
                field(projectile, "position", pos);
                projectile.commonTick();
                projectile.tick();
            }
            String result = switch (hit) {
                case BlockHitResult b -> "block " + b.getBlockPos().getX() + " " + b.getBlockPos().getY()
                    + " " + b.getBlockPos().getZ() + " " + b.getDirection().get3DDataValue();
                case EntityHitResult e -> "entity " + e.getEntity().getId();
                case null -> "miss";
                default -> throw new AssertionError(hit);
            };
            out.write("pose " + projectile.tickCount + " " + xyz(pos) + " " + xyz(projectile.getDeltaMovement())
                + " " + projectile.getYRot() + " " + projectile.getXRot() + " " + result + "\n");
            if (hit != null) {
                if (projectile instanceof ThrownEnderpearl) {
                    out.write("old " + xyz(projectile.oldPosition()) + "\n");
                }
                break;
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        var trace = new ThrownTrace();
        try (var out = Files.newBufferedWriter(Path.of(args[0]));
             var owner = mockStatic(TickThread.class, call -> call.getMethod().getName().equals("isTickThreadFor")
                 ? true : RETURNS_DEFAULTS.answer(call))) {
            var run = new Vec3(0.18, 0.25, -0.4);
            trace.shot(out, "snowball", 0, 157.3F, 42.8F, true, run, false, -99);
            trace.shot(out, "egg", 13, -38F, -74F, false, run, false, -99);
            trace.shot(out, "blue_egg", 54, 89.05F, -2F, false, Vec3.ZERO, true, -99);
            var near = new AABB(40, 65, 42.4, 41, 66, 42.8);
            var far = new AABB(40, 65, 43.1, 41, 66, 44);
            trace.shot(out, "brown_egg", 92, 0, 0, true, Vec3.ZERO, false, 43, far);
            trace.shot(out, "egg", 10, 0, 0, true, Vec3.ZERO, false, 43, near);
            trace.shot(out, "snowball", 33, 0, 0, true, Vec3.ZERO, false, -99, far, near);
            trace.shot(out, "snowball", 4, 0, 0, true, Vec3.ZERO, false, -99,
                new AABB(40, 64, 40, 41, 66, 41), new AABB(40.6, 63, 50, 41, 66, 51));
            for (String bottle : List.of("splash_potion", "lingering_potion", "experience_bottle")) {
                trace.shot(out, bottle, 92, 0, 0, true, Vec3.ZERO, false, 43, far);
                trace.shot(out, bottle, 0, 0, 0, true, Vec3.ZERO, false, 43);
                trace.shot(out, bottle, 50, 0, 13, true, Vec3.ZERO, false, 43, near);
                trace.shot(out, bottle, 8, -124.6F, -57.3F, false, run, false, -99);
                trace.shot(out, bottle, 10, 5, 90, true, Vec3.ZERO, true, -99);
            }
            trace.shot(out, "ender_pearl", 42, 0, 0, true, Vec3.ZERO, false, 43, far);
            trace.shot(out, "ender_pearl", 10, 0, 0, true, Vec3.ZERO, false, 43, near);
            trace.shot(out, "ender_pearl", 77, 26.1F, -42.3F, false, run, false, -99);
            trace.shot(out, "ender_pearl", 3, -95, -45, true, Vec3.ZERO, true, -99);
        }
    }
}
