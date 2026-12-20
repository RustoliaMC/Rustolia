import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicInteger;
import net.minecraft.server.level.ServerPlayer;
import org.bukkit.Location;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.EntityDamageByEntityEvent;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.PlayerDeathEvent;
import static org.mockito.Mockito.*;

final class CombatProbe {
    private static CraftPlayer actor(LiveHost host, int id) {
        var player = mock(CraftPlayer.class, EntityAdapterDefaults.mockSettings());
        var handle = mock(ServerPlayer.class, withSettings().stubOnly());
        when(handle.getBukkitEntity()).thenReturn(player);
        when(player.getHandle()).thenReturn(handle);
        when(player.getEntityId()).thenReturn(id);
        when(player.getUniqueId()).thenReturn(new UUID(5, id));
        when(player.getWorld()).thenReturn(host.blocks.world);
        when(player.getLocation()).thenReturn(new Location(host.blocks.world, id, 64, 3));
        when(player.getMaxHealth()).thenReturn(20.0);
        var maximum = mock(org.bukkit.attribute.AttributeInstance.class);
        when(maximum.getValue()).thenReturn(20.0);
        when(player.getAttribute(org.bukkit.attribute.Attribute.MAX_HEALTH)).thenReturn(maximum);
        doReturn(true).when(host).ownsEntity(player);
        LifeEvents.attach(player);
        return player;
    }

    private static void anchor(LiveHost host, CraftPlayer player) {
        var owner = host.manager.getPlugin("Foundation");
        var seen = new AtomicInteger();
        host.manager.registerEvent(org.bukkit.event.entity.EntityDamageByBlockEvent.class, new Listener() {},
            EventPriority.NORMAL, (listener, raw) -> {
                if (!(raw instanceof org.bukkit.event.entity.EntityDamageByBlockEvent event)
                    || event.getEntity() != player || event.getCause() != EntityDamageEvent.DamageCause.BLOCK_EXPLOSION
                    || event.getDamager() != null || event.getDamageSource().getDamageLocation().getX() != 4.5
                    || event.getFinalDamage() != 18) return;
                var state = event.getDamagerBlockState();
                if (state == null || state.getX() != 4 || state.getY() != 64 || state.getZ() != 3
                    || !(state.getBlockData() instanceof org.bukkit.block.data.type.RespawnAnchor anchor)
                    || anchor.getCharges() != 3) return;
                if (seen.incrementAndGet() == 1) event.setCancelled(true);
                else event.setDamage(12);
            }, owner);
        host.manager.registerEvent(PlayerDeathEvent.class, new Listener() {}, EventPriority.NORMAL, (listener, raw) -> {
            var event = (PlayerDeathEvent) raw;
            if (event.getEntity() != player || event.getDamageSource().getDamageLocation().getY() != 64.5
                || event.getDamageSource().getCausingEntity() != null || player.getKiller() != null) return;
            event.setReviveHealth(7);
            event.setCancelled(true);
        }, owner);
        var cause = "bad_respawn_point".getBytes(StandardCharsets.US_ASCII);
        var anchor = net.minecraft.world.level.block.Blocks.RESPAWN_ANCHOR.defaultBlockState();
        int id = net.minecraft.world.level.block.Block.getId(
            anchor.setValue(net.minecraft.world.level.block.RespawnAnchorBlock.CHARGE, 3));
        var hit = ByteBuffer.allocate(33 + cause.length).putFloat(18).putFloat(0).putInt(-1).put((byte) 8)
            .putFloat(0).putInt(4).putInt(64).putInt(3).putInt(id).put(cause);
        if (!"cancel".equals(LifeEvents.dispatch(host, player, 16, hit.array(), hit.position()))
            || !"damage 12.0 12.0 0.0".equals(LifeEvents.dispatch(host, player, 16, hit.array(), hit.position()))) {
            throw new AssertionError("Anchor damage");
        }
        var death = ByteBuffer.allocate(64).put((byte) cause.length).put(cause).putInt(-1)
            .put(hit.array(), 17, 16).putInt(0).put((byte) 0).put((byte) 0).put((byte) 1).putShort((short) 0).putShort((short) 0);
        hit.putInt(29, net.minecraft.world.level.block.Block.getId(anchor));
        if (!DeathEvents.dispatch(host, player, death.array(), death.position()).equals(List.of("cancel 7.0"))
            || !"cancel".equals(LifeEvents.dispatch(host, player, 16, hit.array(), hit.position()))
            || seen.get() != 2) throw new AssertionError("Anchor death or uncharged snapshot");
        System.out.println("ANCHOR DAMAGE PROBE snapshot veto edit and death");
    }

    static void run(LiveHost host) {
        var victim = actor(host, 4);
        var attacker = actor(host, 5);
        doReturn(List.of(victim, attacker)).when(host).onlinePlayers();
        WearProbe.run(host, victim);
        var owner = host.manager.getPlugin("Foundation");
        var hits = new AtomicInteger();
        host.manager.registerEvent(EntityDamageByEntityEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                if (!(raw instanceof EntityDamageByEntityEvent hit) || hit.getEntity() != victim) return;
                var source = hit.getDamageSource();
                var cause = hits.get() == 1 ? EntityDamageEvent.DamageCause.ENTITY_SWEEP_ATTACK
                    : EntityDamageEvent.DamageCause.ENTITY_ATTACK;
                if (hit.getDamager() != attacker || hit.getCause() != cause
                    || hit.isCritical() != (hits.get() == 2)
                    || ((org.bukkit.craftbukkit.damage.CraftDamageSource) source).getHandle().isCritical() != hit.isCritical()
                    || source.getCausingEntity() != attacker || source.getDirectEntity() != attacker
                    || source.isIndirect() || source.getSourceLocation().getX() != 5 || hit.getFinalDamage() != 4) return;
                if (hits.incrementAndGet() < 3) hit.setCancelled(true);
                else hit.setDamage(7);
            }, owner);
        var cause = "player_attack".getBytes(StandardCharsets.US_ASCII);
        var hit = ByteBuffer.allocate(17 + cause.length).putFloat(6).putFloat(2).putInt(5).put((byte) 0)
            .putFloat(0).put(cause).array();
        if (!"cancel".equals(LifeEvents.dispatch(host, victim, 16, hit, hit.length))
            || victim.getLastDamageCause() != null || hits.get() != 1) throw new AssertionError("Normal attack");
        hit[12] = 3;
        if (!"cancel".equals(LifeEvents.dispatch(host, victim, 16, hit, hit.length))
            || hits.get() != 1) throw new AssertionError("Critical sweep");
        hit[12] = 2;
        if (!"cancel".equals(LifeEvents.dispatch(host, victim, 16, hit, hit.length))
            || victim.getLastDamageCause() != null || hits.get() != 2) throw new AssertionError("Sweep attack");
        hit[12] = 1;
        if (!"damage 7.0 5.0 0.0".equals(LifeEvents.dispatch(host, victim, 16, hit, hit.length))
            || hits.get() != 3) throw new AssertionError("Player damage");
        host.manager.registerEvent(PlayerDeathEvent.class, new Listener() {}, EventPriority.NORMAL, (listener, raw) -> {
            var death = (PlayerDeathEvent) raw;
            if (death.getEntity() == victim && victim.getKiller() == attacker && attacker.getKiller() == null
                && death.getDamageSource().getDirectEntity() == attacker
                && victim.getLastDamageCause() instanceof EntityDamageByEntityEvent event
                && event.getDamager() == attacker && event.isCritical() && event.getFinalDamage() == 5) {
                death.setReviveHealth(9);
                death.setCancelled(true);
            }
        }, owner);
        var data = ByteBuffer.allocate(32).put((byte) cause.length).put(cause).putInt(5)
            .putInt(0).put((byte) 0).put((byte) 0).put((byte) 1).putShort((short) 0).putShort((short) 0);
        if (!DeathEvents.dispatch(host, victim, data.array(), data.position()).equals(List.of("cancel 9.0"))
            || victim.getKiller() != null) throw new AssertionError("Player death attribution");
        doReturn(false).when(host).ownsEntity(attacker);
        if (!"cancel".equals(LifeEvents.dispatch(host, victim, 16, hit, hit.length))
            || hits.get() != 3) throw new AssertionError("Player ownership");
        System.out.println("MELEE PROBE veto, edit, actor and death");
        anchor(host, actor(host, 13));
        ShieldProbe.run(host, actor(host, 6), actor(host, 7));
        var pearlHits = new AtomicInteger();
        host.manager.registerEvent(EntityDamageByEntityEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                if (!(raw instanceof EntityDamageByEntityEvent event) || event.getEntity() != victim || !(event.getDamager() instanceof org.bukkit.entity.EnderPearl pearl)
                    || event.getCause() != EntityDamageEvent.DamageCause.PROJECTILE || event.getFinalDamage() != 5
                    || pearl.getEntityId() != 8 || !new UUID(9, 8).equals(pearl.getUniqueId())
                    || pearl.getShooter() != victim || LaunchEvents.current.get() != pearl
                    || event.getDamageSource().getDirectEntity() != null
                    || event.getDamageSource().getCausingEntity() != null) return;
                if (pearlHits.incrementAndGet() == 1) event.setCancelled(true);
                else event.setDamage(2);
            }, owner);
        var pearl = ByteBuffer.allocate(44).putFloat(5).putFloat(0).putInt(8).put((byte) 4).putFloat(0)
            .putLong(9).putLong(8).put("ender_pearl".getBytes(StandardCharsets.US_ASCII)).array();
        if (!"cancel".equals(LifeEvents.dispatch(host, victim, 16, pearl, pearl.length))
            || !"damage 2.0 2.0 0.0".equals(LifeEvents.dispatch(host, victim, 16, pearl, pearl.length))
            || pearlHits.get() != 2 || LaunchEvents.current.get() != null) throw new AssertionError("Pearl damage");
    }
}
