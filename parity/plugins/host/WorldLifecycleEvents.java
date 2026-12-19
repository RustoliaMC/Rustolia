import io.papermc.paper.event.packet.PlayerChunkLoadEvent;
import io.papermc.paper.event.packet.PlayerChunkUnloadEvent;
import java.nio.ByteBuffer;
import java.util.List;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.entity.Player;
import org.bukkit.event.world.ChunkLoadEvent;
import org.bukkit.event.world.ChunkPopulateEvent;
import org.bukkit.event.world.ChunkUnloadEvent;
import org.bukkit.event.world.EntitiesLoadEvent;
import org.bukkit.event.world.EntitiesUnloadEvent;
import org.bukkit.event.world.SpawnChangeEvent;
import org.bukkit.event.world.WorldSaveEvent;
import org.bukkit.plugin.PluginManager;

final class WorldLifecycleEvents {
    private WorldLifecycleEvents() {}

    static String dispatch(PluginManager manager, World world, byte[] data, int length) {
        var input = ByteBuffer.wrap(data, 0, length);
        switch (data[0]) {
            case 0 -> {
                var chunk = world.getChunkAt(input.getInt(2), input.getInt(6));
                manager.callEvent(new ChunkLoadEvent(chunk, data[10] != 0));
                manager.callEvent(new EntitiesLoadEvent(chunk, List.of(chunk.getEntities())));
            }
            case 1 -> {
                var chunk = world.getChunkAt(input.getInt(2), input.getInt(6));
                manager.callEvent(new ChunkUnloadEvent(chunk, data[10] != 0));
                manager.callEvent(new EntitiesUnloadEvent(chunk, List.of(chunk.getEntities())));
            }
            case 2 -> manager.callEvent(new ChunkPopulateEvent(world.getChunkAt(input.getInt(2), input.getInt(6))));
            case 3 -> manager.callEvent(new WorldSaveEvent(world));
            case 4 -> {
                if (length >= 23) {
                    manager.callEvent(new SpawnChangeEvent(world,
                        new Location(world, input.getInt(11), input.getInt(15), input.getInt(19))));
                }
            }
            default -> {}
        }
        return "allow";
    }

    static String dispatchPlayer(PluginManager manager, World world, Player player, byte[] data) {
        var input = ByteBuffer.wrap(data);
        switch (data[0]) {
            case 0 -> manager.callEvent(new PlayerChunkLoadEvent(world.getChunkAt(input.getInt(2), input.getInt(6)), player));
            case 1 -> manager.callEvent(new PlayerChunkUnloadEvent(world.getChunkAt(input.getInt(2), input.getInt(6)), player));
            default -> {}
        }
        return "allow";
    }
}
