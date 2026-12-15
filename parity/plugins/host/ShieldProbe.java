import io.papermc.paper.event.player.PlayerItemCooldownEvent;
import io.papermc.paper.event.player.PlayerShieldDisableEvent;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.EntityDamageByEntityEvent;
import org.bukkit.event.entity.EntityDamageEvent.DamageModifier;
import static org.mockito.Mockito.*;

final class ShieldProbe {
    static void run(LiveHost host, CraftPlayer victim, CraftPlayer attacker) {
        doReturn(List.of(victim, attacker)).when(host).onlinePlayers();
        var plugin = host.manager.getPlugin("Foundation");
        var hits = new AtomicInteger();
        host.manager.registerEvent(EntityDamageByEntityEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var hit = (EntityDamageByEntityEvent) raw;
                if (hit.getEntity() != victim) return;
                boolean sword = hits.get() == 1;
                if (hit.getDamage(DamageModifier.BLOCKING) != (sword ? -2 : -4)) return;
                hit.setDamage(8);
                if (hit.getDamage(DamageModifier.BLOCKING) != (sword ? -3 : -6)) return;
                if (!sword) hit.setDamage(DamageModifier.BLOCKING, -1);
                hits.incrementAndGet();
            }, plugin);
        var strike = ByteBuffer.allocate(30).putFloat(6).putFloat(2).putInt(attacker.getEntityId()).put((byte) 0)
            .putFloat(-4).put("player_attack".getBytes(StandardCharsets.US_ASCII));
        if (!"damage 7.0 5.0 -1.0".equals(LifeEvents.dispatch(host, victim, 16, strike.array(), strike.position()))) {
            throw new AssertionError("Blocking override");
        }
        strike.putFloat(13, -2);
        if (!"damage 5.0 3.0 -3.0".equals(LifeEvents.dispatch(host, victim, 16, strike.array(), strike.position()))
            || hits.get() != 2) throw new AssertionError("Half blocking after immunity");

        var disables = new AtomicInteger();
        var cooldowns = new AtomicInteger();
        host.manager.registerEvent(PlayerShieldDisableEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerShieldDisableEvent) raw;
                if (event.getPlayer() != victim || event.getDamager() != attacker || event.getCooldown() != 100) return;
                if (disables.incrementAndGet() == 1) event.setCancelled(true);
                else event.setCooldown(37);
            }, plugin);
        host.manager.registerEvent(PlayerItemCooldownEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerItemCooldownEvent) raw;
                if (event.getPlayer() != victim || event.getType() != Material.SHIELD || event.getCooldown() != 37
                    || !event.getCooldownGroup().equals(NamespacedKey.minecraft("shield"))) return;
                if (cooldowns.incrementAndGet() == 1) event.setCooldown(11);
                else event.setCancelled(true);
            }, plugin);
        var request = ByteBuffer.allocate(8).putInt(attacker.getEntityId()).putInt(100).array();
        for (String expected : List.of("cancel", "shield 11", "shield 0")) {
            if (!expected.equals(LifeEvents.dispatch(host, victim, 53, request, request.length))) {
                throw new AssertionError("Expected " + expected);
            }
        }
        if (disables.get() != 3 || cooldowns.get() != 2) throw new AssertionError("Disable ordering");
        System.out.println("SHIELD PROBE blocking, disable and cooldown");
    }
}
