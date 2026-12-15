import com.google.common.collect.ImmutableList;
import com.google.common.collect.ImmutableSet;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Set;
import java.util.function.Predicate;
import org.bukkit.Bukkit;
import org.bukkit.event.server.ServiceRegisterEvent;
import org.bukkit.event.server.ServiceUnregisterEvent;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.RegisteredServiceProvider;
import org.bukkit.plugin.ServicePriority;
import org.bukkit.plugin.ServicesManager;
import static java.lang.foreign.ValueLayout.JAVA_INT;

/** Keep Java identities in the host and provider ordering in Rust. The
 * buckets monitor covers both maps and all native operations on this host.
 * Bukkit events are always delivered after releasing it. */
final class RustServices implements ServicesManager {
    private final HashMap<Class<?>, Integer> buckets = new HashMap<>();
    private final HashMap<Integer, RegisteredServiceProvider<?>> records = new HashMap<>();
    private final MethodHandle add, get, remove;
    private int next;

    RustServices(SymbolLookup symbols) {
        var linker = Linker.nativeLinker();
        add = linker.downcallHandle(symbols.findOrThrow("rustolia_service_add"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        var pair = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT);
        get = linker.downcallHandle(symbols.findOrThrow("rustolia_service_get"), pair);
        remove = linker.downcallHandle(symbols.findOrThrow("rustolia_service_remove"), pair);
    }

    private int call(MethodHandle method, int bucket, int arg) {
        int result;
        try {
            result = (int) method.invokeExact(bucket, arg);
        } catch (Throwable ex) {
            throw new IllegalStateException("Service registry unavailable", ex);
        }
        if (result < 0) throw new IllegalStateException("Unknown service bucket or registration");
        return result;
    }

    @Override public <T> void register(Class<T> service, T provider, Plugin plugin, ServicePriority priority) {
        var registration = new RegisteredServiceProvider<>(service, provider, priority, plugin);
        synchronized (buckets) {
            int token = Math.incrementExact(next);
            int current = buckets.getOrDefault(service, 0);
            int bucket;
            try {
                bucket = (int) add.invokeExact(current, token, priority.ordinal());
            } catch (Throwable ex) {
                throw new IllegalStateException("Service registry unavailable", ex);
            }
            if (bucket <= 0) throw new IllegalStateException("Service registration rejected");
            next = token;
            buckets.put(service, bucket);
            records.put(token, registration);
        }
        Bukkit.getPluginManager().callEvent(new ServiceRegisterEvent(registration));
    }

    private void removeMatching(Predicate<RegisteredServiceProvider<?>> match) {
        var events = new ArrayList<ServiceUnregisterEvent>();
        synchronized (buckets) {
            var iterator = buckets.values().iterator();
            while (iterator.hasNext()) {
                int bucket = iterator.next();
                int index = 0;
                while (true) {
                    int token = call(get, bucket, index);
                    if (token == 0) break;
                    var registered = records.get(token);
                    if (!match.test(registered)) {
                        ++index;
                        continue;
                    }
                    int left = call(remove, bucket, token);
                    records.remove(token);
                    events.add(new ServiceUnregisterEvent(registered));
                    if (left == 0) {
                        iterator.remove();
                        break;
                    }
                }
            }
        }
        for (var event : events) Bukkit.getPluginManager().callEvent(event);
    }

    @Override public void unregisterAll(Plugin plugin) {
        removeMatching(r -> r.getPlugin().equals(plugin));
    }

    @Override public void unregister(Class<?> service, Object provider) {
        removeMatching(r -> r.getService() == service && r.getProvider() == provider);
    }

    @Override public void unregister(Object provider) {
        removeMatching(r -> r.getProvider().equals(provider));
    }

    @Override public <T> T load(Class<T> service) {
        var registered = getRegistration(service);
        return registered == null ? null : service.cast(registered.getProvider());
    }

    @SuppressWarnings("unchecked")
    @Override public <T> RegisteredServiceProvider<T> getRegistration(Class<T> service) {
        synchronized (buckets) {
            var bucket = buckets.get(service);
            return bucket == null ? null : (RegisteredServiceProvider<T>) records.get(call(get, bucket, 0));
        }
    }

    @Override public List<RegisteredServiceProvider<?>> getRegistrations(Plugin plugin) {
        var copy = ImmutableList.<RegisteredServiceProvider<?>>builder();
        synchronized (buckets) {
            for (int bucket : buckets.values()) {
                for (int i = 0; ; ++i) {
                    int token = call(get, bucket, i);
                    if (token == 0) break;
                    var registration = records.get(token);
                    if (registration.getPlugin().equals(plugin)) copy.add(registration);
                }
            }
        }
        return copy.build();
    }

    @SuppressWarnings("unchecked")
    @Override public <T> List<RegisteredServiceProvider<T>> getRegistrations(Class<T> service) {
        var copy = ImmutableList.<RegisteredServiceProvider<T>>builder();
        synchronized (buckets) {
            var bucket = buckets.get(service);
            if (bucket == null) return ImmutableList.of();
            for (int i = 0; ; ++i) {
                int token = call(get, bucket, i);
                if (token == 0) break;
                copy.add((RegisteredServiceProvider<T>) records.get(token));
            }
        }
        return copy.build();
    }

    @Override public Set<Class<?>> getKnownServices() {
        synchronized (buckets) {
            return ImmutableSet.copyOf(buckets.keySet());
        }
    }

    @Override public <T> boolean isProvidedFor(Class<T> service) {
        synchronized (buckets) {
            return buckets.containsKey(service);
        }
    }

    // The Paper manager unregisters services on disable. Also retire orphaned
    // handles if a callback or plugin startup failed before normal teardown.
    void release() {
        synchronized (buckets) {
            for (int bucket : buckets.values()) call(remove, bucket, 0);
            buckets.clear();
            records.clear();
        }
    }
}
