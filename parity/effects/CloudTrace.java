import ca.spottedleaf.moonrise.patches.chunk_system.level.entity.EntityLookup;
import io.papermc.paper.configuration.WorldConfiguration;
import io.papermc.paper.entity.activation.ActivationRange;
import it.unimi.dsi.fastutil.objects.Reference2ObjectOpenHashMap;
import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.PrintWriter;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HexFormat;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.nbt.NbtIo;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.ProblemReporter;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.entity.AreaEffectCloud;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.projectile.throwableitemprojectile.ThrownLingeringPotion;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.alchemy.Potions;
import net.minecraft.world.level.storage.*;
import net.minecraft.world.phys.AABB;
import org.bukkit.craftbukkit.entity.CraftLivingEntity;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.entity.AreaEffectCloudApplyEvent;
import org.bukkit.event.entity.EntityPotionEffectEvent;
import org.bukkit.event.entity.LingeringPotionSplashEvent;

import static org.mockito.Mockito.*;

/** Actual item impact, common, active and inactive ticks and cloud NBT.
 * The level supplies an ordered entity slice, listener-free events, and a
 * loaded dry location. A target records attempts even when addEffect fails. */
public final class CloudTrace {
    final ServerLevel level = mock(ServerLevel.class);
    AreaEffectCloud spawned;
    final List<LivingEntity> targets = new ArrayList<>();
    int hits, duration;
    boolean scanned;
    final PrintWriter out;
    CloudTrace(PrintWriter out) {
        this.out = out;
        when(level.getEntitiesOfClass(eq(LivingEntity.class), any(AABB.class))).thenAnswer(c -> {
            scanned = true;
            AABB bounds = c.getArgument(1);
            return targets.stream().filter(t -> bounds.intersects(t.getBoundingBox())).toList();
        });
        var config = mock(WorldConfiguration.class);
        config.entities = config.new Entities();
        config.entities.spawning = mock(WorldConfiguration.Entities.Spawning.class);
        config.entities.spawning.despawnTime = new Reference2ObjectOpenHashMap<>();
        when(level.paperConfig()).thenReturn(config);
        when(level.canvasConfig()).thenReturn(new io.canvasmc.canvas.WorldConfig());
        doReturn(mock(org.bukkit.craftbukkit.CraftWorld.class)).when(level).getWorld();
        when(level.getFluidState(any(net.minecraft.core.BlockPos.class))).thenReturn(net.minecraft.world.level.material.Fluids.EMPTY.defaultFluidState());
        var lookup = mock(EntityLookup.class);
        when(level.moonrise$getEntityLookup()).thenReturn(lookup);
        when(lookup.canRemoveEntity(any())).thenReturn(true);
        when(level.addFreshEntity(any())).thenAnswer(c -> { spawned = c.getArgument(0); return true; });
    }

    void launch(String name, ItemStack item) {
        spawned = null;
        var shot = mock(ThrownLingeringPotion.class);
        when(shot.level()).thenReturn(level);
        when(shot.getItem()).thenReturn(item);
        doCallRealMethod().when(shot).onHitAsPotion(level, item, null);
        boolean shown = shot.onHitAsPotion(level, item, null);
        if (spawned != null && (spawned.getRadius() != 3 || spawned.isWaiting())) throw new AssertionError(name);
        out.println("launch " + name + " " + shown + " " + (spawned != null));
    }

    void target(double x, double y) {
        out.println("target " + x + " " + y);
        int bit = 1 << targets.size();
        var target = mock(LivingEntity.class);
        var wrapper = mock(CraftLivingEntity.class);
        when(target.getBukkitEntity()).thenReturn(wrapper);
        when(wrapper.getHandle()).thenReturn(target);
        when(target.getX()).thenReturn(x);
        when(target.getY()).thenReturn(y);
        when(target.getBoundingBox()).thenReturn(new AABB(x - .3, y, -.3, x + .3, y + 1.8, .3));
        when(target.isAffectedByPotions()).thenReturn(true);
        when(target.canBeAffected(any())).thenReturn(true);
        when(target.addEffect(any(), any(Entity.class), eq(EntityPotionEffectEvent.Cause.AREA_EFFECT_CLOUD)))
            .thenAnswer(c -> {
                MobEffectInstance effect = c.getArgument(0);
                if (duration != 0 && effect.getDuration() != duration) throw new AssertionError(effect);
                duration = effect.getDuration();
                hits |= bit;
                return false;
            });
        targets.add(target);
    }

    void reload(RegistryAccess access) throws Exception {
        var save = AreaEffectCloud.class.getDeclaredMethod("addAdditionalSaveData", ValueOutput.class);
        save.setAccessible(true);
        var output = TagValueOutput.createWithContext(ProblemReporter.DISCARDING, access);
        save.invoke(spawned, output);
        var tag = output.buildResult();
        var bytes = new ByteArrayOutputStream();
        NbtIo.write(tag, new DataOutputStream(bytes));
        spawned = new AreaEffectCloud(level, 0, 0, 0);
        var load = AreaEffectCloud.class.getDeclaredMethod("readAdditionalSaveData", ValueInput.class);
        load.setAccessible(true);
        load.invoke(spawned, TagValueInput.create(ProblemReporter.DISCARDING, access, tag));
        out.println("reload " + spawned.isWaiting() + " " + HexFormat.of().formatHex(bytes.toByteArray()));
    }

    void run(String name, RegistryAccess access) throws Exception {
        launch(name, PotionContents.createItemStack(Items.LINGERING_POTION, Potions.SWIFTNESS));
        targets.clear();
        if (name.equals("repeat") || name.equals("reload")) target(0, 0);
        if (name.equals("cluster")) {
            target(0, .5);
            target(3, 0);
            for (int i = 0; i < 6; ++i) target(2.9, 0);
        }
        while (!spawned.isRemoved()) {
            hits = 0;
            scanned = false;
            spawned.commonTick();
            if (name.equals("inactive")) spawned.inactiveTick();
            else spawned.tick();
            out.println("tick " + spawned.tickCount + " " + Float.floatToIntBits(spawned.getRadius())
                + " " + spawned.isWaiting() + " " + scanned + " " + spawned.isRemoved() + " " + hits);
            if (name.equals("reload") && (spawned.tickCount == 3 || spawned.tickCount == 12)) reload(access);
            if (spawned.tickCount > 610) throw new AssertionError(name);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        try (var activation = mockStatic(ActivationRange.class);
             var events = mockStatic(CraftEventFactory.class);
             var out = new PrintWriter(Path.of(args[0]).toFile())) {
            var wrapper = mock(org.bukkit.entity.AreaEffectCloud.class);
            var splash = new LingeringPotionSplashEvent(mock(org.bukkit.entity.ThrownPotion.class), null, null, null, wrapper);
            events.when(() -> CraftEventFactory.callLingeringPotionSplashEvent(any(), any(), any())).thenReturn(splash);
            events.when(() -> CraftEventFactory.callAreaEffectCloudApplyEvent(any(), anyList()))
                .thenAnswer(c -> new AreaEffectCloudApplyEvent(wrapper, c.getArgument(1)));
            var trace = new CloudTrace(out);
            for (String name : List.of("repeat", "cluster", "reload", "unoccupied", "inactive")) trace.run(name, access);
            out.println("swiftness " + Potions.SWIFTNESS.value().getEffects().getFirst().getDuration() + " " + trace.duration);
            trace.launch("water", PotionContents.createItemStack(Items.LINGERING_POTION, Potions.WATER));
            trace.launch("empty", new ItemStack(Items.LINGERING_POTION));
        }
    }
}
