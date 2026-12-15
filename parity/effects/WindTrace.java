import io.papermc.paper.configuration.GlobalConfiguration;
import io.papermc.paper.configuration.WorldConfiguration;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.projectile.hurtingprojectile.windcharge.AbstractWindCharge;
import net.minecraft.world.level.Explosion;
import net.minecraft.world.level.ServerExplosion;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;
import static org.mockito.Mockito.*;

/** Run ServerExplosion's real ray cast, collision exposure and impulse.
 * KEEP skips Bukkit's block-list event and subsequent block edits. */
public final class WindTrace {
    private static final Vec3 CENTER = new Vec3(0.5, 64.5, 0.5);
    private int wall;
    private Vec3 velocity;

    private void trace(Path path) throws Exception {
        var chunk = mock(LevelChunk.class, withSettings().stubOnly());
        when(chunk.moonrise$getBlock(anyInt(), anyInt(), anyInt())).thenAnswer(call -> {
            int x = call.getArgument(0), y = call.getArgument(1), z = call.getArgument(2);
            if (y < 64) return Blocks.STONE.defaultBlockState();
            if (x != 1 || y >= 64 + wall || wall == 1 && z != 0) return Blocks.AIR.defaultBlockState();
            return (wall == 3 ? Blocks.BEDROCK : Blocks.STONE).defaultBlockState();
        });
        var random = RandomSource.create(0);
        var level = mock(ServerLevel.class, withSettings().stubOnly());
        var paper = mock(WorldConfiguration.class);
        paper.environment = paper.new Environment();
        paper.environment.optimizeExplosions = false;
        when(level.paperConfig()).thenReturn(paper);
        when(level.canvasConfig()).thenReturn(new io.canvasmc.canvas.WorldConfig());
        when(level.getChunk(anyInt(), anyInt())).thenReturn(chunk);
        when(level.isInWorldBounds(any())).thenReturn(true);
        when(level.getRandom()).thenReturn(random);

        // Nonliving target with no equipment or plugin knockback callback.
        var target = mock(Entity.class);
        when(level.getEntities((Entity) isNull(), any(), any())).thenReturn(List.of(target));
        when(target.level()).thenReturn(level);
        when(target.distanceToSqr(CENTER)).thenReturn(new Vec3(2.5, 64, 2.05).distanceToSqr(CENTER));
        when(target.getEyePosition()).thenReturn(new Vec3(2.5, 65.62, 2.05));
        when(target.getBoundingBox()).thenReturn(new AABB(2.2, 64.0, 1.75, 2.8, 65.8, 2.35));
        doAnswer(call -> {
            if (velocity != null) throw new AssertionError("duplicate impulse");
            velocity = call.getArgument(0);
            return null;
        }).when(target).pushFromExplosion(any());

        var source = mock(DamageSource.class);
        var config = new GlobalConfiguration();
        config.unsupportedSettings = config.new UnsupportedSettings();
        try (var globals = mockStatic(GlobalConfiguration.class);
             var out = Files.newBufferedWriter(path)) {
            globals.when(GlobalConfiguration::get).thenReturn(config);
            for (wall = 0; wall <= 3; wall++) {
                for (int seed : new int[]{-31, 13, 77}) {
                    float radius = seed == 13 ? 4.0F : 3.0F + RandomSource.create(seed).nextFloat() * 2.0F;
                    random.setSeed(seed);
                    velocity = null;
                    var explosion = new ServerExplosion(level, null, source,
                        AbstractWindCharge.EXPLOSION_DAMAGE_CALCULATOR, CENTER, radius, false, Explosion.BlockInteraction.KEEP);
                    int count = explosion.explode();
                    out.write(wall + " " + seed + " " + radius + " " + count + " "
                        + velocity.x + " " + velocity.y + " " + velocity.z + "\n");
                }
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        new WindTrace().trace(Path.of(args[0]));
    }
}
