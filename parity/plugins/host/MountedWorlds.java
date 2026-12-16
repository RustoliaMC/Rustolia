import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.util.ArrayList;
import java.util.List;
import org.bukkit.World;
import static java.lang.foreign.ValueLayout.JAVA_INT;

/** One stable Bukkit identity per mounted dimension for this host session. */
final class MountedWorlds {
    private final RustWorld[] levels;
    final ViewDistances distances;
    final WorldMetadata metadata;
    private final MethodHandle mask, player, owns;

    MountedWorlds(SymbolLookup symbols, RustApiBridge api, RustWorld primary) {
        levels = new RustWorld[]{primary, RustWorld.live(symbols, api, 1), RustWorld.live(symbols, api, 2)};
        distances = new ViewDistances(symbols);
        metadata = new WorldMetadata(symbols);
        for (int i = 0; i < levels.length; i++) {
            var level = levels[i];
            level.border = new LiveWorldBorder(symbols, level.world, i);
            level.distances = distances;
            level.mounted = this;
        }
        var linker = Linker.nativeLinker();
        mask = linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_mask"), FunctionDescriptor.of(JAVA_INT));
        player = linker.downcallHandle(symbols.findOrThrow("rustolia_live_player_dimension"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT));
        owns = linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_owns"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
    }

    void bindLimits(ServerLimits limits) {
        for (var level : levels) level.limits = limits;
    }

    void bindRegions(CanvasRegions regions) {
        for (int i = 0; i < levels.length; i++) {
            levels[i].regionizer = regions.world(levels[i].world, i);
        }
    }

    void bindRules(RuleBridge rules) {
        for (var level : levels) level.rules = rules;
    }

    int mounted() {
        try {
            int result = (int) mask.invokeExact();
            return result < 0 ? 0 : result;
        } catch (Throwable error) {
            throw new IllegalStateException(error);
        }
    }

    RustWorld level(int index) {
        return index < 0 || index >= levels.length || (mounted() & (1 << index)) == 0 ? null : levels[index];
    }

    World world(int index) {
        var level = level(index);
        if (level == null) throw new IllegalStateException("Unloaded world");
        return level.world;
    }

    boolean contains(int dimension, org.bukkit.entity.Player subject) {
        try {
            return (int) player.invokeExact(subject.getEntityId()) == dimension;
        } catch (Throwable error) {
            throw new IllegalStateException(error);
        }
    }

    World player(int id) {
        try {
            return world((int) player.invokeExact(id));
        } catch (Throwable error) {
            throw new IllegalStateException("No world for player " + id, error);
        }
    }

    List<World> list() {
        int enabled = mounted();
        var worlds = new ArrayList<World>(3);
        for (int i = 0; i < levels.length; i++) if ((enabled & (1 << i)) != 0) worlds.add(levels[i].world);
        return List.copyOf(worlds);
    }

    int index(World world) {
        for (int i = 0; i < levels.length; i++) {
            if (levels[i].world == world && level(i) != null) return i;
        }
        throw new IllegalArgumentException("World is not mounted");
    }

    boolean owns(World world, int x, int z) {
        for (int i = 0; i < levels.length; i++) {
            if (levels[i].world != world) continue;
            try {
                return (int) owns.invokeExact(i, x, z) == 1;
            } catch (Throwable error) {
                throw new IllegalStateException(error);
            }
        }
        return false;
    }
}
