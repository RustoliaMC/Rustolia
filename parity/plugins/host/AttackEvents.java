import io.papermc.paper.event.player.PrePlayerAttackEntityEvent;
import java.nio.ByteBuffer;
import org.bukkit.entity.Player;

/** Direct player targets have passed the owner and reach checks. The PvP
 * and team damage gates are evaluated separately on the recipient. */
final class AttackEvents {
    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (length != 8 || data.length < length || !host.ownsEntity(player)) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        int id = input.getInt();
        float strength = input.getFloat();
        if (id < 0 || id == player.getEntityId() || !Float.isFinite(strength)
            || strength < 0 || strength > 1) return "cancel";
        var target = host.onlinePlayers().stream().filter(p -> p.getEntityId() == id).findFirst().orElse(null);
        if (target == null || target.getWorld() != player.getWorld() || !host.ownsEntity(target)) return "cancel";
        return attack(host, player, target, strength);
    }

    static String combust(LiveHost host, Player victim, byte[] data) {
        var input = ByteBuffer.wrap(data);
        int id = input.getInt();
        float seconds = input.getFloat();
        if (id == victim.getEntityId() || !Float.isFinite(seconds) || seconds <= 0) return "cancel";
        var attacker = host.onlinePlayers().stream().filter(p -> p.getEntityId() == id
            && p.getWorld() == victim.getWorld() && host.ownsEntity(p)).findFirst().orElse(null);
        if (attacker == null) return "cancel";
        var event = new org.bukkit.event.entity.EntityCombustByEntityEvent(attacker, victim, seconds);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "combust " + event.getDuration();
    }

    @SuppressWarnings("removal")
    static String attack(LiveHost host, Player player, org.bukkit.entity.Entity target, float strength) {
        var pre = new PrePlayerAttackEntityEvent(player, target, true);
        host.manager.callEvent(pre);
        if (pre.isCancelled()) return "cancel";
        var reset = new com.destroystokyo.paper.event.player.PlayerAttackEntityCooldownResetEvent(
            player, target, strength);
        host.manager.callEvent(reset);
        return reset.isCancelled() ? "keep" : "allow";
    }
}
