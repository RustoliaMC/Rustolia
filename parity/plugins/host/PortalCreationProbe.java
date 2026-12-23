import java.nio.ByteBuffer;
import java.util.concurrent.atomic.AtomicInteger;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import org.bukkit.Material;
import org.bukkit.entity.Player;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.world.PortalCreateEvent;
import static org.mockito.Mockito.*;

/** A complete 2x3 capture on both sides of a chunk boundary. */
final class PortalCreationProbe {
    static void run(LiveHost host) throws Exception {
        var player = mock(Player.class);
        var world = host.blocks.world;
        var nether = host.worlds.world(1);
        var child = mock(RustWorld.class, CALLS_REAL_METHODS);
        PluginProbe.field(child, "world", nether);
        when(host.worlds.level(0)).thenReturn(host.blocks);
        when(host.worlds.level(1)).thenReturn(child);
        when(host.worlds.owns(nether, 0, 0)).thenReturn(true);
        when(player.getWorld()).thenReturn(world);
        doReturn(true).when(host).ownsEntity(player);
        boolean previous = host.owns(1, 0);
        when(host.owns(1, 0)).thenReturn(true);
        var events = new AtomicInteger();
        host.manager.registerEvent(PortalCreateEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PortalCreateEvent) raw;
                boolean fire = event.getReason() == PortalCreateEvent.CreateReason.FIRE;
                var expected = events.get() == 3 ? nether : world;
                if (event.getWorld() != expected || event.getEntity() != (fire ? player : null)
                    || event.getBlocks().getFirst().getWorld() != expected
                    || !host.isPrimaryThread() || !PortalCreation.captures(expected, 16, 64, 5)
                    || PortalCreation.captures(expected == nether ? world : nether, 16, 64, 5)
                    || event.getBlocks().size() != (fire ? 16 : 20)
                    || event.getBlocks().getFirst().getType() != Material.OBSIDIAN
                    || event.getBlocks().getLast().getType() != Material.NETHER_PORTAL)
                    throw new AssertionError("Portal capture");
                switch (events.incrementAndGet()) {
                    case 1 -> event.setCancelled(true);
                    case 2, 3 -> event.getBlocks().clear();
                    case 4 -> {
                        var first = event.getBlocks().removeFirst();
                        var last = event.getBlocks().removeLast();
                        event.getBlocks().clear();
                        var replacement = RustWorld.anchoredSnapshot(first.getBlock(), Blocks.STONE.defaultBlockState(), true);
                        last.setType(Material.DIRT);
                        event.getBlocks().add(last);
                        event.getBlocks().add(replacement);
                    }
                }
            }, host.manager.getPlugin("Foundation"));
        for (int i = 0; i < 4; i++) {
            boolean fire = i < 2;
            var data = ByteBuffer.allocate(8 + 16 * (fire ? 16 : 20)).putInt(fire ? 0 : 1).putInt(fire ? 16 : 20);
            for (int interior = 0; interior <= 1; ++interior) {
                for (int x = 14; x <= 17; x++) for (int y = 63; y <= 67; y++) {
                    boolean side = x == 14 || x == 17, edge = y == 63 || y == 67;
                    if ((fire && side && edge) || ((side || edge) != (interior == 0))) continue;
                    var block = mock(org.bukkit.block.Block.class);
                    when(block.getX()).thenReturn(x);
                    when(block.getY()).thenReturn(y);
                    when(block.getZ()).thenReturn(5);
                    var blockWorld = i == 3 ? nether : world;
                    when(block.getWorld()).thenReturn(blockWorld);
                    when(blockWorld.getBlockAt(x, y, 5)).thenReturn(block);
                    var state = (interior == 0 ? Blocks.OBSIDIAN : Blocks.NETHER_PORTAL).defaultBlockState();
                    data.putInt(x).putInt(y).putInt(5).putInt(Block.getId(state));
                }
            }
            if (i == 3) {
                data.putInt(0, (1 << 8) | 1);
                // Overworld ownership of the second chunk cannot approve this pair.
                if (!"cancel".equals(host.environment(78, data.array(), data.position())) || events.get() != 3)
                    throw new AssertionError("Foreign owner approved a Nether portal");
                when(host.worlds.owns(nether, 1, 0)).thenReturn(true);
            }
            String result = fire ? PortalCreation.dispatch(host, player, data.array(), data.position())
                : host.environment(78, data.array(), data.position());
            String expected = switch (i) {
                case 0 -> "cancel";
                case 1 -> "allow";
                case 2 -> "blocks ";
                default -> "blocks 00000010004200000005%08x0000000e003f00000005%08x".formatted(
                    Block.getId(Blocks.DIRT.defaultBlockState()), Block.getId(Blocks.STONE.defaultBlockState()));
            };
            if (events.get() != i + 1 || !expected.equals(result) || PortalCreation.active())
                throw new AssertionError("Portal creation " + i + " " + result);
        }
        when(host.owns(1, 0)).thenReturn(previous);
        Bootstrap.realStdoutPrintln("PORTAL CREATION " + events.get());
    }
}
