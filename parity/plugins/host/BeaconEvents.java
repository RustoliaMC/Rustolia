import com.destroystokyo.paper.event.block.BeaconEffectEvent;
import io.papermc.paper.event.block.BeaconActivatedEvent;
import io.papermc.paper.event.block.BeaconDeactivatedEvent;
import io.papermc.paper.event.player.PlayerChangeBeaconEffectEvent;
import java.nio.ByteBuffer;
import net.minecraft.core.registries.BuiltInRegistries;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.craftbukkit.potion.CraftPotionEffectType;
import org.bukkit.entity.Player;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;

/** The listener sees the old selected powers until a change commits. */
final class BeaconEvents {
    private static final ThreadLocal<Snapshot> active = new ThreadLocal<>();

    record Snapshot(Block block, int levels, PotionEffectType primary, PotionEffectType secondary, double range) {
        Object property(String method) {
            int duration = (9 + levels * 2) * 20;
            return switch (method) {
                case "getTier" -> levels;
                case "getEffectRange" -> range < 0 ? levels * 10.0 + 10 : range;
                case "getPrimaryEffect" -> primary == null ? null : new PotionEffect(primary, duration,
                    levels >= 4 && primary.equals(secondary) ? 1 : 0, true, true);
                case "getSecondaryEffect" -> levels >= 4 && secondary != null && !secondary.equals(primary)
                    ? new PotionEffect(secondary, duration, 0, true, true) : null;
                default -> throw new UnsupportedOperationException(method);
            };
        }
    }

    static Snapshot snapshot(Block block) {
        var data = active.get();
        if (data == null) return InteractEvents.beacon(block);
        var at = data.block();
        return at.getWorld() == block.getWorld() && at.getX() == block.getX() && at.getY() == block.getY()
            && at.getZ() == block.getZ() ? data : null;
    }

    private static PotionEffectType type(ByteBuffer input) {
        int id = input.getInt();
        if (id == -1) return null;
        return CraftPotionEffectType.minecraftHolderToBukkit(BuiltInRegistries.MOB_EFFECT.get(id).orElseThrow());
    }

    static Snapshot read(Block block, ByteBuffer input) {
        return new Snapshot(block, input.getInt(), type(input), type(input), input.getDouble());
    }

    private static String key(PotionEffectType type) {
        return type == null ? "-" : type.getKey().toString();
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (active.get() != null) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        int x = input.getInt(), y = input.getInt(), z = input.getInt();
        var world = LiveHost.captured(host).world;
        if (!host.owns(world, x >> 4, z >> 4) || player != null && player.getWorld() != world)
            return "cancel";
        var block = world.getBlockAt(x, y, z);
        var snapshot = read(block, input);
        int action = input.get() & 255;
        if (action != 0 && block.getType() != Material.BEACON) return "cancel";
        active.set(snapshot);
        try {
            if (action <= 1 && !input.hasRemaining() && player == null) {
                if (action == 1) host.manager.callEvent(new BeaconActivatedEvent(block));
                else host.manager.callEvent(new BeaconDeactivatedEvent(block));
                return "allow";
            }
            if (player == null) return "cancel";
            if (action == 2 && input.remaining() == 9) {
                var event = new PlayerChangeBeaconEffectEvent(player, type(input), type(input), block);
                event.setConsumeItem(input.get() != 0);
                host.manager.callEvent(event);
                if (event.isCancelled()) return "cancel";
                return key(event.getPrimary()) + " " + key(event.getSecondary()) + " " + event.willConsumeItem();
            }
            if (action != 3 || input.remaining() != 11) return "cancel";
            boolean primary = input.get() != 0;
            var type = type(input);
            int duration = input.getInt(), amplifier = input.get() & 255, flags = input.get() & 255;
            if (type == null || flags > 7) return "cancel";
            var event = new BeaconEffectEvent(block, new PotionEffect(type, duration, amplifier,
                (flags & 1) != 0, (flags & 2) != 0, (flags & 4) != 0), player, primary);
            host.manager.callEvent(event);
            if (event.isCancelled() || event.getEffect() == null) return "cancel";
            var effect = event.getEffect();
            flags = (effect.isAmbient() ? 1 : 0) | (effect.hasParticles() ? 2 : 0) | (effect.hasIcon() ? 4 : 0);
            return key(effect.getType()) + " " + effect.getDuration() + " " + effect.getAmplifier() + " " + flags;
        } finally {
            active.remove();
        }
    }
}
