import io.papermc.paper.event.world.StructuresLocateEvent;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import org.bukkit.Location;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.generator.structure.CraftStructure;
import org.bukkit.generator.structure.Structure;

final class StructureEvents {
    private static Structure structure(String name) {
        var key = ResourceKey.create(Registries.STRUCTURE, Identifier.parse(name));
        var holder = CraftRegistry.getMinecraftRegistry().lookupOrThrow(Registries.STRUCTURE).getOrThrow(key);
        return CraftStructure.minecraftHolderToBukkit(holder);
    }

    private static String name(Structure structure) {
        return CraftStructure.bukkitToMinecraftHolder(structure).unwrapKey().orElseThrow().identifier().toString();
    }

    static String locate(LiveHost host, byte[] data, int length) {
        var input = ByteBuffer.wrap(data, 0, length);
        var world = LiveHost.captured(host).world;
        var origin = new Location(world, input.getInt(), input.getInt(), input.getInt());
        int encodedRadius = input.getInt();
        boolean unexplored = encodedRadius < 0;
        int radius = unexplored ? ~encodedRadius : encodedRadius;
        var names = new String(data, input.position(), input.remaining(), StandardCharsets.US_ASCII);
        var structures = Arrays.stream(names.split(" ")).map(StructureEvents::structure).toList();
        var event = new StructuresLocateEvent(world, origin, structures, radius, unexplored);
        host.manager.callEvent(event);
        if (event.isCancelled()) return "cancel";
        var result = event.getResult();
        if (result != null) {
            var pos = result.pos();
            return "result " + name(result.structure()) + " " + pos.blockX() + " " + pos.blockY() + " " + pos.blockZ();
        }
        // The search was prepared with a fixed discovery policy.
        if (event.shouldFindUnexplored() != unexplored || event.getRadius() < 0 || event.getRadius() > radius
            || event.getStructures().isEmpty()) return "cancel";
        var reply = new StringBuilder("search ").append(event.getRadius());
        for (var entry : event.getStructures()) {
            reply.append(' ').append(name(entry));
            if (reply.length() > 8192) return "cancel";
        }
        return reply.toString();
    }
}
