import io.papermc.paper.event.packet.UncheckedSignChangeEvent;
import io.papermc.paper.math.Position;
import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.TextComponent;
import org.bukkit.block.data.type.HangingSign;
import org.bukkit.block.data.type.Sign;
import org.bukkit.block.data.type.WallHangingSign;
import org.bukkit.block.data.type.WallSign;
import org.bukkit.block.sign.Side;
import org.bukkit.entity.Player;
import org.bukkit.event.block.SignChangeEvent;

/** Packet-level veto and the later SignBlockEntity.updateMessages event. */
final class SignEvents {
    private static final int MAX_LINE = 384;
    private static final int HEADER = 3 * Integer.BYTES + 1 + 4 * Short.BYTES;

    static String command(LiveHost host, Player player, int x, int y, int z, boolean front, String command) {
        if (!PaperExtraEvents.listening(io.papermc.paper.event.player.PlayerSignCommandPreprocessEvent.getHandlerList())) {
            return command;
        }
        var world = player.getWorld();
        if (y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4)) return null;
        var block = world.getBlockAt(x, y, z);
        if (block == null || !(block.getState() instanceof org.bukkit.block.Sign sign)) return null;
        var event = PaperExtraEvents.playerSignCommandPreprocess(host.manager, player, command,
            new java.util.LinkedHashSet<>(host.onlinePlayers()), sign, front ? Side.FRONT : Side.BACK);
        if (event == null) return command;
        return event.isCancelled() ? null : event.getMessage();
    }

    static boolean validLength(int length) {
        return length >= HEADER && length <= HEADER + 4 * MAX_LINE * 3;
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        return dispatch(host, player, data, length, false);
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length, boolean unchecked) {
        if (!validLength(length) || data.length < length || !host.ownsEntity(player)) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        int x = input.getInt(), y = input.getInt(), z = input.getInt(), side = input.get();
        if (side < 0 || side > 1) return "cancel";
        var lines = new ArrayList<Component>(4);
        var decoder = StandardCharsets.UTF_8.newDecoder();
        try {
            for (int i = 0; i < 4; i++) {
                if (input.remaining() < 2) return "cancel";
                int size = Short.toUnsignedInt(input.getShort());
                if (size > input.remaining() || size > MAX_LINE * 3) return "cancel";
                var text = decoder.decode(input.slice(input.position(), size));
                if (text.length() > MAX_LINE) return "cancel";
                input.position(input.position() + size);
                lines.add(Component.text(text.toString()));
            }
        } catch (CharacterCodingException malformed) {
            return "cancel";
        }
        if (input.hasRemaining()) return "cancel";
        var face = side == 1 ? Side.FRONT : Side.BACK;
        if (unchecked) {
            // The resident location may refer to a virtual sign. Canvas
            // checks the block and target region only after this event.
            var event = new UncheckedSignChangeEvent(player, Position.block(x, y, z), face, lines);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        }
        var world = player.getWorld();
        if (y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4)) return "cancel";
        var block = world.getBlockAt(x, y, z);
        if (block == null || block.getWorld() != world || block.getX() != x
            || block.getY() != y || block.getZ() != z) return "cancel";
        var state = block.getBlockData();
        if (!(state instanceof Sign || state instanceof WallSign
            || state instanceof HangingSign || state instanceof WallHangingSign)) return "cancel";
        var event = new SignChangeEvent(block, player, new ArrayList<>(lines), face);
        host.manager.callEvent(event);
        if (event.isCancelled() || event.lines().size() != 4) return "cancel";
        if (lines.equals(event.lines())) return "allow";

        var reply = new StringBuilder("edit ");
        var encoder = StandardCharsets.UTF_8.newEncoder();
        for (var line : event.lines()) {
            // CraftSign.sanitizeLines maps null to an empty literal. Reject
            // unsupported components to preserve the original formatting.
            if (line == null) line = Component.empty();
            if (!(line instanceof TextComponent literal) || !line.style().isEmpty()
                || !line.children().isEmpty()) return "cancel";
            var text = literal.content();
            if (text.length() > MAX_LINE || !encoder.canEncode(text)) return "cancel";
            reply.append(text.getBytes(StandardCharsets.UTF_8).length).append(':').append(text);
        }
        return reply.toString();
    }
}
