import java.nio.ByteBuffer;
import java.util.ArrayList;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import org.bukkit.Material;
import org.bukkit.entity.FallingBlock;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.EntityChangeBlockEvent;
import static org.mockito.Mockito.*;

final class FallingProbe {
    static void run(LiveHost host) {
        var world = host.worlds.world(1);
        var seen = new ArrayList<FallingBlock>();
        host.manager.registerEvent(EntityChangeBlockEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (EntityChangeBlockEvent) raw;
                if (!(event.getEntity() instanceof FallingBlock actor) || actor.getEntityId() != 711) return;
                boolean start = seen.size() < 2;
                if (actor.getWorld() != world || !host.ownsEntity(actor) || actor.isValid() == start
                    || actor.getBlockData().getMaterial() != Material.SAND || event.isCancelled()
                    || event.getBlock().getType() != (start ? Material.SAND : Material.AIR)
                    || event.getTo() != (start ? Material.AIR : Material.SAND)
                    || actor.getLocation().getY() != (start ? 68 : 64)) return;
                seen.add(actor);
                event.setCancelled(seen.size() % 2 == 1);
            }, host.manager.getPlugin("Foundation"));
        int sand = Block.getId(Blocks.SAND.defaultBlockState());
        for (boolean start : new boolean[] {true, false}) {
            int y = start ? 68 : 64;
            var block = mock(org.bukkit.block.Block.class);
            when(world.getBlockAt(4, y, 5)).thenReturn(block);
            when(block.getType()).thenReturn(start ? Material.SAND : Material.AIR);
            var data = ByteBuffer.allocate(FallingEvents.LENGTH).putInt(4).putInt(y).putInt(5)
                .putInt(start ? Block.getId(Blocks.AIR.defaultBlockState()) : sand).put((byte) 0).put((byte) 1)
                .putInt(4).putInt(68).putInt(5).putInt(711).putLong(17).putLong(29)
                .putDouble(4.5).putDouble(y).putDouble(5.5).put(new byte[32]).put((byte) (start ? 0 : 1))
                .putInt(sand).putInt(start ? 0 : 12);
            if (!"cancel".equals(host.environment(64, data.array(), data.position()))
                || !"allow".equals(host.environment(64, data.array(), data.position()))
                || !"cancel".equals(host.environment(64, data.putInt(0, 256).array(), data.position())))
                throw new AssertionError("Falling block cancellation " + start);
        }
        if (seen.size() != 4 || seen.stream().anyMatch(host::ownsEntity) || FallingEvents.current.get() != null)
            throw new AssertionError("Falling scope " + seen.size());
        System.out.println("FALLING BLOCK PROBE veto and allow source and landing in the Nether");
    }
}
