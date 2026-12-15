import io.canvasmc.canvas.region.RegionTickData;
import io.canvasmc.canvas.region.RegionTickData.IRegionizedData;
import io.canvasmc.canvas.region.RegionTickData.IRegionizedData.IRegionizedCallback;
import it.unimi.dsi.fastutil.longs.Long2ReferenceOpenHashMap;
import it.unimi.dsi.fastutil.objects.ReferenceOpenHashSet;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.Objects;
import java.util.function.BiFunction;
import java.util.function.LongFunction;
import org.bukkit.World;

/** Java keeps plugin objects. The scheduler supplies the ordered retirement,
 * merge and split records for just the identities that own such objects. */
final class CanvasData {
    private record Key<T>(BiFunction<RegionTickData, World, T> supplier,
                          IRegionizedCallback<T> callback) implements IRegionizedData<T> {
        @Override public T createValue(RegionTickData region) {
            return Objects.requireNonNull(supplier.apply(region, region.getWorld()));
        }
        @Override public IRegionizedCallback<T> getCallback() { return callback; }
    }

    static <T> IRegionizedData<T> key(BiFunction<RegionTickData, World, T> supplier, IRegionizedCallback<T> callback) {
        return new Key<>(Objects.requireNonNull(supplier), Objects.requireNonNull(callback));
    }

    private final LongFunction<RegionTickData> region;
    private final LongFunction<long[]> changes;
    private final HashMap<Long, IdentityHashMap<Key<?>, Object>> owners = new HashMap<>();
    private boolean migrating;
    private volatile boolean used;

    CanvasData(LongFunction<RegionTickData> region, LongFunction<long[]> changes) {
        this.region = region;
        this.changes = changes;
    }

    boolean inUse() { return used; }

    @SuppressWarnings("unchecked")
    private <T> T get(long id, Key<T> key) {
        var values = owners.computeIfAbsent(id, ignored -> new IdentityHashMap<>());
        T value = (T) values.get(key);
        if (value == null) {
            value = key.createValue(region.apply(id));
            values.put(key, value);
        }
        return value;
    }

    synchronized <T> T value(RegionTickData data, IRegionizedData<T> key) {
        long id = data.getRegion().getId();
        used = true;
        // A non-owner may race a split while draining an earlier change.
        // Recheck this identity before putting a value into a retired map.
        while (apply(id)) {}
        return get(id, (Key<T>) key);
    }

    @SuppressWarnings("unchecked")
    private <T> void merge(Key<T> key, Object source, long into, long offset) {
        key.callback().merge((T) source, get(into, key), offset);
    }

    @SuppressWarnings("unchecked")
    private <T> void split(Key<T> key, Object source, int shift, long[] log, int cursor, int end) {
        var bySection = new Long2ReferenceOpenHashMap<T>();
        var children = new ReferenceOpenHashSet<T>();
        while (cursor < end) {
            long section = log[cursor++], id = log[cursor++];
            T value = get(id, key);
            bySection.put(section, value);
            children.add(value);
        }
        key.callback().split((T) source, shift, bySection, children);
    }

    // No native mutex is held while calling a plugin. An owner cannot read
    // a new child before the preceding migrations have populated its values.
    synchronized void apply() {
        apply(-1);
    }

    private boolean apply(long id) {
        if (migrating) throw new IllegalStateException("Cannot access region data from a migration callback");
        long[] log = changes.apply(id);
        if (log.length == 0) return false;
        migrating = true;
        try {
            for (int cursor = 0; cursor < log.length;) {
                int action = (int) log[cursor++];
                var old = owners.remove(log[cursor++]);
                if (action == 1) {
                    long into = log[cursor++], offset = log[cursor++];
                    if (old != null) old.forEach((key, source) -> merge(key, source, into, offset));
                } else if (action == 2) {
                    int shift = (int) log[cursor++];
                    int count = Math.toIntExact(log[cursor++]);
                    int start = cursor, end = start + count * 2;
                    if (old != null)
                        old.forEach((key, source) -> split(key, source, shift, log, start, end));
                    cursor = end;
                } else if (action != 0) {
                    throw new IllegalStateException("Unknown region migration");
                }
            }
            return true;
        } finally {
            migrating = false;
        }
    }
}
