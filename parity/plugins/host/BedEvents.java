import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import io.netty.handler.codec.EncoderException;
import io.papermc.paper.adventure.PaperAdventure;
import io.papermc.paper.block.bed.BedEnterActionImpl;
import io.papermc.paper.block.bed.BedEnterProblem;
import io.papermc.paper.block.bed.BedRuleResult;
import io.papermc.paper.event.player.PlayerBedFailEnterEvent;
import java.nio.ByteBuffer;
import java.util.Objects;
import net.kyori.adventure.text.Component;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import org.bukkit.block.data.type.Bed;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerBedEnterEvent;
import org.bukkit.event.player.PlayerBedEnterEvent.BedEnterResult;
import org.bukkit.event.player.PlayerBedLeaveEvent;

/** The sleep and spawn rules differ for straw beds and destructive dimensions. */
final class BedEvents {
    static final int LENGTH = 3 * Integer.BYTES + 2;

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (length != LENGTH || data.length < length || !host.ownsEntity(player)) return "cancel";
        var world = player.getWorld();
        var input = ByteBuffer.wrap(data, 0, length);
        int x = input.getInt(), y = input.getInt(), z = input.getInt();
        int code = input.get(), dark = input.get();
        if (code < 0 || code > 12) return "cancel";
        boolean explosion = code >= 11;
        boolean failed = explosion ? code == 12 : code >= 6;
        if (explosion) code = 6;
        else if (failed) code -= 6;
        if (y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4)
            || dark < 0 || dark > 1 || (((code == 0 && !failed) || code == 4) && dark == 0)
            || ((code == 3 || code == 5) && dark == 1)) return "cancel";
        var block = world.getBlockAt(x, y, z);
        if (block == null || block.getWorld() != world || block.getX() != x
            || block.getY() != y || block.getZ() != z) return "cancel";
        if (code == 5) {
            // The bed may have been broken while this player was asleep.
            var event = new PlayerBedLeaveEvent(player, block, true);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        }
        if (!(block.getBlockData() instanceof Bed bed) || bed.getPart() != Bed.Part.HEAD
            || bed.isOccupied()) return "cancel";
        var result = switch (code) {
            case 0 -> failed ? BedEnterResult.OTHER_PROBLEM : BedEnterResult.OK;
            case 1 -> BedEnterResult.TOO_FAR_AWAY;
            case 2 -> BedEnterResult.OBSTRUCTED;
            case 3 -> BedEnterResult.NOT_POSSIBLE_NOW;
            case 4 -> BedEnterResult.NOT_SAFE;
            case 6 -> BedEnterResult.EXPLOSION;
            default -> throw new AssertionError(code);
        };
        var problem = switch (result) {
            case TOO_FAR_AWAY -> BedEnterProblem.TOO_FAR_AWAY;
            case OBSTRUCTED -> BedEnterProblem.OBSTRUCTED;
            case NOT_SAFE -> BedEnterProblem.NOT_SAFE;
            case OTHER_PROBLEM -> BedEnterProblem.OTHER;
            case EXPLOSION -> BedEnterProblem.EXPLOSION;
            default -> null;
        };
        var message = explosion ? null : problem != null ? problem.errorMessage()
            : result == BedEnterResult.NOT_POSSIBLE_NOW ? Component.translatable("block.minecraft.bed.no_sleep") : null;
        boolean destructive = world.getEnvironment() != org.bukkit.World.Environment.NORMAL;
        boolean straw = block.getType() == org.bukkit.Material.STRAW_BED;
        var sleep = destructive ? BedRuleResult.NEVER
            : dark == 1 ? BedRuleResult.ALLOWED : BedRuleResult.TOO_MUCH_LIGHT;
        var spawn = destructive || straw ? BedRuleResult.NEVER : BedRuleResult.ALLOWED;
        var action = new BedEnterActionImpl(sleep, spawn, problem, message);
        if (failed) {
            var failure = new PlayerBedFailEnterEvent(player, PlayerBedFailEnterEvent.FailReason.valueOf(result.name()),
                block, explosion, message, action);
            host.manager.callEvent(failure);
            if (failure.isCancelled()) return "cancel";
            String flag = failure.getWillExplode() ? "1 " : "0 ";
            if (Objects.equals(failure.getMessage(), message)) return flag + "default";
            return flag + (failure.getMessage() == null ? "none" : overlay(failure.getMessage()));
        }
        var event = new PlayerBedEnterEvent(player, block, result, action);
        host.manager.callEvent(event);
        // Even an untouched daylight event reports isCancelled(). DEFAULT
        // preserves the native reason. DENY produces OTHER_PROBLEM.
        return switch (event.useBed()) {
            case DEFAULT -> "default";
            case DENY -> "cancel";
            case ALLOW -> "allow";
        };
    }

    private static String overlay(Component message) {
        // One decision line, including prefix and two hex digits per byte.
        var bytes = new RegistryFriendlyByteBuf(Unpooled.buffer(128, 4090), CraftRegistry.getMinecraftRegistry());
        try {
            ComponentSerialization.TRUSTED_STREAM_CODEC.encode(bytes, PaperAdventure.asVanilla(message));
            return "overlay " + ByteBufUtil.hexDump(bytes);
        } catch (IndexOutOfBoundsException | EncoderException unsupported) {
            return "cancel";
        } finally {
            bytes.release();
        }
    }
}
