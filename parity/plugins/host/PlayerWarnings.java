import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import org.bukkit.entity.Player;
import static java.lang.foreign.ValueLayout.JAVA_INT;
import static java.lang.foreign.ValueLayout.JAVA_LONG;
import static org.mockito.Mockito.*;

/** The seven CraftPlayer warning methods use the same login tracker as shriekers. */
final class PlayerWarnings {
    private final LiveHost host;
    private final MethodHandle access;

    PlayerWarnings(LiveHost host, SymbolLookup symbols) {
        this.host = host;
        access = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_player_warden"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_INT));
    }

    private int warning(Player player, int id, int op, int value) throws Throwable {
        if (op >= 3 && !host.ownsEntity(player))
            throw new IllegalStateException("Player warning edit outside its region");
        long result = (long) access.invokeExact(id, op, value);
        if (result == Long.MIN_VALUE) throw new IllegalStateException("Player warning tracker unavailable");
        return Math.toIntExact(result);
    }

    void attach(Player player, int id) {
        when(player.getWardenWarningCooldown()).thenAnswer(c -> warning(player, id, 0, 0));
        when(player.getWardenTimeSinceLastWarning()).thenAnswer(c -> warning(player, id, 1, 0));
        when(player.getWardenWarningLevel()).thenAnswer(c -> warning(player, id, 2, 0));
        doAnswer(c -> warning(player, id, 3, c.getArgument(0))).when(player).setWardenWarningCooldown(anyInt());
        doAnswer(c -> warning(player, id, 4, c.getArgument(0))).when(player).setWardenTimeSinceLastWarning(anyInt());
        doAnswer(c -> warning(player, id, 5, c.getArgument(0))).when(player).setWardenWarningLevel(anyInt());
        doAnswer(c -> warning(player, id, 6, 0)).when(player).increaseWardenWarningLevel();
    }
}
