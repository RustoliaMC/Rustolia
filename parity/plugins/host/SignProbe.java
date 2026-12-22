import io.papermc.paper.event.packet.UncheckedSignChangeEvent;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.HexFormat;
import java.util.concurrent.atomic.AtomicInteger;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.block.Blocks;
import org.bukkit.block.Block;
import org.bukkit.block.sign.Side;
import org.bukkit.entity.Player;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.block.SignChangeEvent;
import static org.mockito.Mockito.*;

final class SignProbe {
    static void run(LiveHost host) {
        var world = host.blocks.world;
        var player = mock(Player.class);
        when(player.getWorld()).thenReturn(world);
        doReturn(true).when(host).ownsEntity(player);
        var block = mock(Block.class);
        when(world.getBlockAt(3, 64, 2)).thenReturn(block);
        when(block.getWorld()).thenReturn(world);
        when(block.getX()).thenReturn(3);
        when(block.getY()).thenReturn(64);
        when(block.getZ()).thenReturn(2);
        var calls = new AtomicInteger();
        var styled = Component.translatable("block.minecraft.oak_sign", NamedTextColor.GREEN)
            .append(Component.text("!").decorate(net.kyori.adventure.text.format.TextDecoration.BOLD));
        host.manager.registerEvent(SignChangeEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (SignChangeEvent) raw;
                if (event.getPlayer() != player || event.getBlock() != block || event.isCancelled()
                    || event.getSide() != (calls.get() % 2 == 0 ? Side.FRONT : Side.BACK)
                    || !event.line(0).equals(Component.text("🍏"))) return;
                switch (calls.incrementAndGet() % 4) {
                    case 1 -> event.setCancelled(true);
                    case 2 -> {
                        event.line(1, null);
                        event.lines().set(2, Component.text("a:b"));
                    }
                    case 3 -> event.line(0, styled);
                }
            }, host.manager.getPlugin("Foundation"));

        var data = ByteBuffer.allocate(80).putInt(3).putInt(64).putInt(2).put((byte) 1);
        for (String text : new String[] {"🍏", "erase", "", " "}) {
            var utf = text.getBytes(StandardCharsets.UTF_8);
            data.putShort((short) utf.length).put(utf);
        }
        var signs = List.of(Blocks.OAK_SIGN, Blocks.OAK_WALL_SIGN, Blocks.OAK_HANGING_SIGN, Blocks.OAK_WALL_HANGING_SIGN);
        var expectedReplies = List.of("cancel", "edit", "edit", "allow");
        for (var sign : signs) {
            when(block.getBlockData()).thenReturn(sign.defaultBlockState().asBlockData());
            for (int i = 0; i < expectedReplies.size(); i++) {
                data.put(12, (byte) (1 - i % 2));
                var actual = SignEvents.dispatch(host, player, data.array(), data.position());
                var fields = actual.split(" ");
                if (!expectedReplies.get(i).equals(fields[0])) throw new AssertionError(sign + " decision " + actual);
                if (i == 1) {
                    checkLines(fields, null, Component.empty(), Component.text("a:b"), null);
                } else if (i == 2) {
                    checkLines(fields, styled, null, null, null);
                }
            }
        }
        when(block.getBlockData()).thenReturn(Blocks.STONE.defaultBlockState().asBlockData());
        if (!"cancel".equals(SignEvents.dispatch(host, player, data.array(), data.position()))) {
            throw new AssertionError("Expected a sign");
        }
        data.putInt(0, 16);
        if (!"cancel".equals(SignEvents.dispatch(host, player, data.array(), data.position()))) {
            throw new AssertionError("Unowned sign");
        }
        // No real block or target owner here. Only the actor is owned.
        var unchecked = new AtomicInteger();
        host.manager.registerEvent(UncheckedSignChangeEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (UncheckedSignChangeEvent) raw;
                var pos = event.getEditedBlockPosition();
                if (event.getPlayer() != player || pos.blockX() != 16 || pos.blockY() != 64 || pos.blockZ() != 2
                    || event.getSide() != Side.BACK || event.isCancelled()
                    || !event.lines().getFirst().equals(Component.text("🍏"))) return;
                event.setCancelled(unchecked.incrementAndGet() == 1);
            }, host.manager.getPlugin("Foundation"));
        for (var expected : new String[] {"cancel", "allow"}) {
            var actual = SignEvents.dispatch(host, player, data.array(), data.position(), true);
            if (!expected.equals(actual)) throw new AssertionError("Unchecked sign decision " + actual);
        }
        verify(world, never()).getBlockAt(16, 64, 2);
        if (unchecked.get() != 2) throw new AssertionError("Missing virtual sign event");
        data.putInt(0, 3);
        doReturn(false).when(host).ownsEntity(player);
        if (!"cancel".equals(SignEvents.dispatch(host, player, data.array(), data.position()))
            || calls.get() != signs.size() * expectedReplies.size()) {
            throw new AssertionError("Wrong sign actor or side");
        }
        Bootstrap.realStdoutPrintln("SIGN PROBE both sides, owner, veto and component edits");
    }

    private static void checkLines(String[] fields, Component... expected) {
        if (fields.length != 5) throw new AssertionError("Expected four edit decisions");
        for (int i = 0; i < expected.length; i++) {
            var actual = fields[i + 1].equals("-") ? null
                : AdventureComponents.read(HexFormat.of().parseHex(fields[i + 1]));
            if (!java.util.Objects.equals(actual, expected[i])) {
                throw new AssertionError("Sign line " + i + ": " + actual);
            }
        }
    }
}
