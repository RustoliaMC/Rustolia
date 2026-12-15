import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.AbstractSet;
import java.util.Collection;
import java.util.Iterator;
import java.util.LinkedHashSet;
import java.util.Set;
import java.util.function.Predicate;
import org.bukkit.entity.Player;
import static java.lang.foreign.ValueLayout.*;
import static org.mockito.Mockito.*;

/** A live, login-scoped set with immutable iterators like Canvas's
 * CopyOnWriteArraySet. Mutations return to the owning Rust region. */
final class PlayerTags {
    private final LiveHost host;
    private final MethodHandle read, write;

    PlayerTags(LiveHost host, SymbolLookup symbols) {
        this.host = host;
        var linker = Linker.nativeLinker();
        read = linker.downcallHandle(symbols.findOrThrow("rustolia_live_player_tags"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT));
        write = linker.downcallHandle(symbols.findOrThrow("rustolia_live_player_tag"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_INT));
    }

    void attach(Player player, int id) {
        var tags = new io.papermc.paper.util.SizeLimitedSet<>(new View(player, id), 1024);
        when(player.getScoreboardTags()).thenReturn(tags);
        when(player.addScoreboardTag(anyString())).thenAnswer(call -> tags.add(call.getArgument(0)));
        when(player.removeScoreboardTag(anyString())).thenAnswer(call -> tags.remove((String) call.getArgument(0)));
    }

    private Set<String> snapshot(int id) {
        try {
            int length = Math.toIntExact((long) read.invokeExact(id, -1));
            if (length < 0 || length > 1024 * (65535 + 2)) throw new IllegalStateException("Unavailable scoreboard tags");
            var bytes = ByteBuffer.allocate((length + 7) & ~7);
            for (int i = 0; i < length; i += 8) bytes.putLong((long) read.invokeExact(id, i));
            bytes.flip().limit(length);
            var result = new LinkedHashSet<String>();
            while (bytes.hasRemaining()) {
                int n = Short.toUnsignedInt(bytes.getShort());
                result.add(StandardCharsets.UTF_8.decode(bytes.slice(bytes.position(), n)).toString());
                bytes.position(bytes.position() + n);
            }
            return java.util.Collections.unmodifiableSet(result);
        } catch (RuntimeException | Error failure) {
            throw failure;
        } catch (Throwable failure) {
            throw new IllegalStateException(failure);
        }
    }

    private final class View extends AbstractSet<String> {
        final Player player;
        final int id;

        View(Player player, int id) {
            this.player = player;
            this.id = id;
        }

        @Override public Iterator<String> iterator() { return snapshot(id).iterator(); }
        @Override public int size() { return snapshot(id).size(); }
        @Override public boolean add(String name) { return change(name, 1); }
        @Override public boolean remove(Object value) { return value instanceof String name && change(name, 0); }
        @Override public boolean retainAll(Collection<?> keep) { return removeIf(tag -> !keep.contains(tag)); }
        @Override public boolean removeAll(Collection<?> discard) { return removeIf(discard::contains); }
        @Override public void clear() { removeIf(tag -> true); }

        @Override public boolean removeIf(Predicate<? super String> filter) {
            boolean changed = false;
            for (var tag : snapshot(id)) if (filter.test(tag)) changed |= remove(tag);
            return changed;
        }

        private boolean change(String name, int add) {
            if (!host.ownsEntity(player)) throw new IllegalStateException("Scoreboard tag edit outside player region");
            // Reject strings that would be corrupted in the player's NBT representation.
            if (name.length() > 65535 || !StandardCharsets.UTF_8.newEncoder().canEncode(name)) return false;
            int modifiedLength = 0;
            for (int i = 0; i < name.length(); i++) {
                char c = name.charAt(i);
                modifiedLength += c >= 1 && c <= 127 ? 1 : c <= 2047 ? 2 : 3;
            }
            if (modifiedLength > 65535) return false;
            byte[] bytes = name.getBytes(StandardCharsets.UTF_8);
            try {
                for (int i = 0; i < bytes.length; i += 8) {
                    int count = Math.min(bytes.length - i, 8);
                    long word = 0;
                    for (int j = 0; j < count; ++j) word |= (bytes[i + j] & 255L) << (56 - 8 * j);
                    if ((int) write.invokeExact(id, add, i, word, count) != 0) throw new IllegalStateException("Invalid scoreboard tag");
                }
                int result = (int) write.invokeExact(id, add, bytes.length, 0L, 0);
                if (result < 0) throw new IllegalStateException("Unavailable player for scoreboard tag edit");
                return result != 0;
            } catch (RuntimeException | Error failure) {
                throw failure;
            } catch (Throwable failure) {
                throw new IllegalStateException(failure);
            }
        }
    }
}
