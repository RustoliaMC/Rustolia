import io.papermc.paper.event.entity.EntityEffectTickEvent;
import java.nio.ByteBuffer;
import java.util.List;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.effect.MobEffects;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.item.alchemy.Potions;
import org.bukkit.entity.AreaEffectCloud;
import org.bukkit.entity.Player;
import org.bukkit.entity.SplashPotion;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.EntityPotionEffectEvent;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.potion.PotionType;
import static org.mockito.Mockito.*;

final class EffectProbe {
    static void run(LiveHost host) {
        var target = mock(Player.class);
        var source = mock(Player.class);
        when(target.getEntityId()).thenReturn(11);
        when(source.getEntityId()).thenReturn(12);
        when(target.getWorld()).thenReturn(host.blocks.world);
        when(source.getWorld()).thenReturn(host.blocks.world);
        doReturn(true).when(host).ownsEntity(target);
        doReturn(false).when(host).ownsEntity(source);
        var previous = host.onlinePlayers();
        doReturn(List.of(source, target)).when(host).onlinePlayers();
        var seen = new StringBuilder();
        host.manager.registerEvent(EntityPotionEffectEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (EntityPotionEffectEvent) raw;
                if (event.getCause() != EntityPotionEffectEvent.Cause.COMMAND || event.getModifiedType() != PotionEffectType.SPEED
                    || event.getEntity() != target || event.isCancelled()) return;
                var old = event.getOldEffect();
                var next = event.getNewEffect();
                if (next != null && (next.getDuration() != -1 || next.getAmplifier() != 255
                    || next.isAmbient() || next.hasParticles() || !next.hasIcon())) return;
                if (old != null && (old.getDuration() != 40 || old.getAmplifier() != 2 || !old.isAmbient()
                    || !old.hasParticles() || old.hasIcon() || old.getHiddenPotionEffect() == null
                    || old.getHiddenPotionEffect().getDuration() != 100)) return;
                switch (event.getAction()) {
                    case ADDED -> {
                        if (old == null && next != null && event.getSource() == target && !event.isOverride()) seen.append('A');
                    }
                    case CHANGED -> {
                        if (old != null && next != null && event.getSource() == source) {
                            seen.append(event.isOverride() ? 'Y' : 'N');
                            event.setOverride(!event.isOverride());
                        }
                    }
                    case REMOVED, CLEARED -> {
                        if (old == null || next != null || event.getSource() != null || !event.isOverride()) return;
                        if (event.getAction() == EntityPotionEffectEvent.Action.REMOVED) {
                            event.setCancelled(true);
                            seen.append('R');
                        } else seen.append('C');
                    }
                }
            }, host.manager.getPlugin("Foundation"));
        try {
            var buf = ByteBuffer.allocate(27).putInt(BuiltInRegistries.MOB_EFFECT.getId(MobEffects.SPEED.value()));
            buf.putInt(11).put((byte) 0).putInt(-1).put((byte) 255).put((byte) 4);
            check(host, target, buf, "override false");
            buf.putInt(4, 12).put(8, (byte) 5);
            buf.putInt(100).put((byte) 1).put((byte) 6).putInt(40).put((byte) 2).put((byte) 3);
            check(host, target, buf, "override false");
            buf.put(8, (byte) 1);
            check(host, target, buf, "override true");
            buf.position(4).putInt(-1).put((byte) 2).put(buf.array(), 15, 12);
            check(host, target, buf, "cancel");
            buf.put(8, (byte) 3);
            check(host, target, buf, "override true");
            check(host, source, buf, "cancel");
            buf.put(13, (byte) 2); // Equal amplifiers are not a hidden chain.
            check(host, target, buf, "cancel");
            if (!"AYNRC".contentEquals(seen)) throw new AssertionError("Effect command order " + seen);
            doses(host, target);
            husk(host, target);
            tick(host, target, source);
        } finally {
            doReturn(previous).when(host).onlinePlayers();
        }
        System.out.println("EFFECT COMMAND PROBE add override hidden remove and clear veto");
    }

    private static void tick(LiveHost host, Player target, Player remote) {
        var seen = new java.util.concurrent.atomic.AtomicInteger();
        host.manager.registerEvent(EntityEffectTickEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var tick = (EntityEffectTickEvent) raw;
                if (tick.getEntity() == target && tick.getType() == PotionEffectType.POISON
                    && tick.getAmplifier() == 255 && !tick.isCancelled()) tick.setCancelled(seen.incrementAndGet() == 1);
            }, host.manager.getPlugin("Foundation"));
        var bytes = ByteBuffer.allocate(5).putInt(BuiltInRegistries.MOB_EFFECT.getId(MobEffects.POISON.value()))
            .put((byte) 255).array();
        if (!"cancel".equals(EffectEvents.tick(host, target, bytes, bytes.length))
            || !"allow".equals(EffectEvents.tick(host, target, bytes, bytes.length))
            || !"cancel".equals(EffectEvents.tick(host, remote, bytes, bytes.length))
            || !"cancel".equals(EffectEvents.tick(host, target, bytes, bytes.length - 1))
            || seen.get() != 2) throw new AssertionError("Effect tick veto");
        System.out.println("EFFECT TICK PROBE independent periodic veto on owner");
    }

    private static void husk(LiveHost host, Player target) {
        var seen = new java.util.ArrayList<org.bukkit.entity.Husk>();
        host.manager.registerEvent(EntityPotionEffectEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (EntityPotionEffectEvent) raw;
                if (event.getCause() != EntityPotionEffectEvent.Cause.ATTACK || event.getEntity() != target
                    || event.getModifiedType() != PotionEffectType.HUNGER
                    || !(event.getSource() instanceof org.bukkit.entity.Husk source)
                    || !source.isValid() || !host.ownsEntity(source) || source.getEntityId() != 77
                    || !source.getUniqueId().equals(new java.util.UUID(5, 6)) || source.getHealth() != 15) return;
                seen.add(source);
                if (event.getNewEffect().getDuration() == 0) event.setCancelled(true);
                else if (event.getNewEffect().getDuration() == 280) event.setOverride(true);
            }, host.manager.getPlugin("Foundation"));
        var buf = ByteBuffer.allocate(9 + MobSnapshot.LENGTH + 6)
            .putInt(BuiltInRegistries.MOB_EFFECT.getId(MobEffects.HUNGER.value())).putInt(77).put((byte) (8 << 3))
            .putLong(5).putLong(6).putInt(BuiltInRegistries.ENTITY_TYPE.getId(EntityTypes.HUSK))
            .putDouble(0.5).putDouble(65).putDouble(0.5).put(new byte[32]).putFloat(15)
            .putInt(0).put((byte) 0).put((byte) 6);
        check(host, target, buf, "cancel");
        buf.putInt(buf.position() - 6, 280);
        check(host, target, buf, "override true");
        buf.putDouble(29, 4096);
        check(host, target, buf, "cancel");
        if (seen.size() != 2 || seen.stream().anyMatch(e -> e.isValid() || e.isInWorld())) {
            throw new AssertionError("Husk attack source or event lifetime");
        }
        System.out.println("HUSK PROBE attack source zero duration veto and override");
    }

    private static void doses(LiveHost host, Player target) {
        var seen = new StringBuilder();
        var sources = new java.util.ArrayList<org.bukkit.entity.Entity>();
        host.manager.registerEvent(EntityPotionEffectEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (EntityPotionEffectEvent) raw;
                if (event.getEntity() != target || event.getModifiedType() != PotionEffectType.SPEED) return;
                var source = event.getSource();
                if (source != null && !host.ownsEntity(source)) return;
                switch (event.getCause()) {
                    case POTION_DRINK, FOOD, UNKNOWN -> {
                        if (source == null) seen.append(event.getCause().name().charAt(0));
                    }
                    case MILK -> {
                        if (source == null && event.getAction() == EntityPotionEffectEvent.Action.CLEARED
                            && event.getNewEffect() == null && event.getOldEffect().getDuration() == 400) seen.append('M');
                        event.setCancelled(true);
                    }
                    case EXPIRATION -> {
                        if (source == null && event.isOverride() && event.getNewEffect() == null
                            && event.getAction() == EntityPotionEffectEvent.Action.REMOVED
                            && event.getOldEffect().getDuration() == 0) {
                            event.setCancelled(seen.indexOf("E") == -1);
                            seen.append('E');
                        }
                    }
                    case POTION_SPLASH -> {
                        if (source == target) seen.append('S');
                        if (source instanceof SplashPotion shot && shot.isValid() && shot.getShooter() == null
                            && shot.getEntityId() == 77 && shot.getTicksLived() == 9) {
                            seen.append('B');
                            sources.add(shot);
                        }
                    }
                    case AREA_EFFECT_CLOUD -> {
                        if (source instanceof AreaEffectCloud area && area.isValid() && area.getRadius() == 2.5F
                            && area.getBasePotionType() == PotionType.SWIFTNESS && area.getTicksLived() == 15) {
                            seen.append('C');
                            sources.add(area);
                            event.setCancelled(true);
                        }
                    }
                    default -> {}
                }
            }, host.manager.getPlugin("Foundation"));
        var buf = ByteBuffer.allocate(95).putInt(BuiltInRegistries.MOB_EFFECT.getId(MobEffects.SPEED.value()));
        for (int cause = 1; cause <= 6; cause++) {
            buf.position(4).putInt(cause == 5 ? 11 : -1).put((byte) ((cause << 3) | (cause == 2 ? 3 : 0)));
            if (cause >= 5) {
                buf.putInt(77).putLong(5).putLong(6).putDouble(0.5).putDouble(65).putDouble(0.5);
                if (cause == 5) buf.put(new byte[32]).putInt(9);
                else buf.putInt(15).putFloat(2.5F).putInt(BuiltInRegistries.POTION.getId(Potions.SWIFTNESS.value())).put((byte) 0);
            }
            buf.putInt(400).put((byte) 0).put((byte) 6);
            check(host, target, buf, cause == 2 || cause == 6 ? "cancel" : "override false");
            if (cause == 5) {
                buf.putInt(4, -1);
                check(host, target, buf, "override false");
            }
        }
        buf.position(4).putInt(-1).put((byte) ((7 << 3) | 2)).putInt(0).put((byte) 0).put((byte) 6);
        check(host, target, buf, "cancel");
        check(host, target, buf, "override true");
        if (!"PMFUSBCEE".contentEquals(seen) || sources.stream().anyMatch(e -> e.isValid() || host.ownsEntity(e))) {
            throw new AssertionError("Effect sources " + seen);
        }
        System.out.println("EFFECT DOSE PROBE drink milk food splash and cloud sources");
    }

    private static void check(LiveHost host, Player actor, ByteBuffer data, String expected) {
        String reply = EffectEvents.dispatch(host, actor, data.array(), data.position());
        if (!reply.equals(expected)) throw new AssertionError("Effect reply " + reply);
    }
}
