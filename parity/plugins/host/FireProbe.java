import java.nio.ByteBuffer;
import java.util.List;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import org.bukkit.Material;
import org.bukkit.entity.Player;
import org.bukkit.event.Cancellable;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockBurnEvent;
import org.bukkit.event.block.BlockEvent;
import org.bukkit.event.block.BlockFadeEvent;
import org.bukkit.event.block.BlockIgniteEvent;
import org.bukkit.event.block.BlockSpreadEvent;
import static org.mockito.Mockito.*;

/** A spreading fire crosses a chunk boundary. A shape fade affects the fire itself. */
final class FireProbe implements Listener {
    private final LiveHost host;
    private final org.bukkit.block.Block source, target;
    private Player actor;
    private int kind, calls;
    private boolean veto;

    private FireProbe(LiveHost host) {
        this.host = host;
        source = block(15);
        target = block(16);
        var owner = host.manager.getPlugin("Foundation");
        for (var type : List.of(BlockBurnEvent.class, BlockIgniteEvent.class, BlockSpreadEvent.class, BlockFadeEvent.class)) {
            host.manager.registerEvent(type, this, EventPriority.NORMAL,
                (listener, event) -> inspect((BlockEvent) event), owner);
        }
    }

    private org.bukkit.block.Block block(int z) {
        var world = host.blocks.world;
        var block = mock(org.bukkit.block.Block.class);
        when(block.getWorld()).thenReturn(world);
        when(block.getX()).thenReturn(2);
        when(block.getY()).thenReturn(64);
        when(block.getZ()).thenReturn(z);
        when(world.getBlockAt(2, 64, z)).thenReturn(block);
        return block;
    }

    private void inspect(BlockEvent event) {
        var decision = (Cancellable) event;
        if (!host.isPrimaryThread() || event.isAsynchronous() || decision.isCancelled()
            || event.getBlock() != (kind == 3 ? source : target) || !FireEvents.captures(2, 64, 15)
            || FireEvents.captures(2, 64, 16) != (kind != 3) || FireEvents.captures(2, 64, 14)) {
            throw new AssertionError("Fire context");
        }
        var snapshot = switch (event) {
            case BlockBurnEvent burn when kind == 0 && burn.getIgnitingBlock() == source -> null;
            case BlockIgniteEvent ignite when kind == 1 && ignite.getCause() == BlockIgniteEvent.IgniteCause.SPREAD
                && ignite.getIgnitingBlock() == source && ignite.getIgnitingEntity() == null && ignite.getPlayer() == null -> null;
            case BlockIgniteEvent ignite when kind == 6 && ignite.getCause() == BlockIgniteEvent.IgniteCause.LAVA
                && ignite.getIgnitingBlock() == source && source.getType() == Material.LAVA
                && ignite.getIgnitingEntity() == null && ignite.getPlayer() == null -> null;
            case BlockIgniteEvent ignite when actor != null && ignite.getIgnitingBlock() == null
                && ignite.getPlayer() == actor && ignite.getIgnitingEntity() == actor
                && ignite.getCause() == (kind == 4 ? BlockIgniteEvent.IgniteCause.FLINT_AND_STEEL
                    : BlockIgniteEvent.IgniteCause.FIREBALL) -> null;
            case BlockSpreadEvent spread when kind == 2 && spread.getSource() == source -> spread.getNewState();
            case BlockFadeEvent fade when kind == 3 -> fade.getNewState();
            default -> throw new AssertionError("Unexpected fire event " + event);
        };
        if (snapshot != null) {
            if (!snapshot.isPlaced() || snapshot.getBlock() != event.getBlock()
                || snapshot.getType() != (kind == 2 ? Material.FIRE : Material.AIR)) {
                throw new AssertionError("Fire proposal");
            }
            snapshot.setBlockData(Blocks.STONE.defaultBlockState().asBlockData());
        }
        decision.setCancelled(veto);
        calls++;
    }

    private void check(Player player, int kind, int proposal, boolean veto, int expectedCalls, String expected) {
        actor = player;
        this.kind = kind;
        this.veto = veto;
        calls = 0;
        when(target.getType()).thenReturn(kind == 0 ? Material.OAK_PLANKS : Material.AIR);
        var packet = ByteBuffer.allocate(32).putInt(kind).putInt(2).putInt(64).putInt(15)
            .putInt(2).putInt(64).putInt(kind == 3 ? 15 : 16).putInt(proposal);
        var reply = player == null ? host.environment(35, packet.array(), packet.position())
            : FireEvents.dispatch(host, player, packet.array(), packet.position());
        if (!expected.equals(reply) || calls != expectedCalls || FireEvents.captures(2, 64, 15)
            || FireEvents.captures(2, 64, 16)) {
            throw new AssertionError("Fire " + kind + " calls " + calls + " reply " + reply);
        }
    }

    static void run(LiveHost host) {
        var probe = new FireProbe(host);
        var fire = Block.getId(Blocks.FIRE.defaultBlockState());
        var air = Block.getId(Blocks.AIR.defaultBlockState());
        var edited = "state " + Block.getId(Blocks.STONE.defaultBlockState());
        var player = mock(Player.class);
        when(player.getWorld()).thenReturn(host.blocks.world);
        try {
            when(host.owns(0, 1)).thenReturn(true);
            doReturn(true).when(host).ownsEntity(player);
            for (int kind = 0; kind < 7; kind++) {
                var actor = kind == 4 || kind == 5 ? player : null;
                when(probe.source.getType()).thenReturn(kind == 6 ? Material.LAVA : actor == null ? Material.FIRE : Material.STONE);
                int proposal = kind == 2 ? fire : kind == 3 ? air : -1;
                probe.check(actor, kind, proposal, false, 1, proposal == -1 ? "allow" : edited);
                probe.check(actor, kind, proposal, true, 1, "cancel");
                probe.check(actor, kind, proposal == -1 ? fire : -1, false, 0, "cancel");
                probe.check(actor == null ? player : null, kind, proposal, false, 0, "cancel");
            }
            when(probe.source.getType()).thenReturn(Material.FIRE);
            probe.check(null, 6, -1, false, 0, "cancel");
            doReturn(false).when(host).ownsEntity(player);
            probe.check(player, 4, -1, false, 0, "cancel");
            when(host.owns(0, 1)).thenReturn(false);
            probe.check(null, 2, fire, false, 0, "cancel");
        } finally {
            HandlerList.unregisterAll(probe);
        }
        Bootstrap.realStdoutPrintln("FIRE PROBE verified burn, ignite, spread and shape fade");
    }
}
