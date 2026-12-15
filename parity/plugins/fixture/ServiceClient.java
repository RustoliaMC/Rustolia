package fixture;

import fixture.ServiceBase.Greeting;
import fixture.ServiceBase.Other;
import java.util.Collection;
import java.util.stream.Collectors;
import org.bukkit.Bukkit;
import org.bukkit.plugin.RegisteredServiceProvider;
import org.bukkit.plugin.ServicePriority;
import org.bukkit.plugin.ServicesManager;
import org.bukkit.plugin.java.JavaPlugin;

/** Depends on the interface supplied by ServiceBase. This JAR contains
 * only the consumer and its provider implementation. */
public final class ServiceClient extends JavaPlugin {
    private record Value(String label, String group) implements Other {
        Value(String label) { this(label, label); }
        @Override public boolean equals(Object value) {
            return value instanceof Value other && group.equals(other.group);
        }
        @Override public int hashCode() { return group.hashCode(); }
    }

    private ServiceBase base;
    private ServicesManager services;

    private static void immutable(Collection<?> snapshot) {
        try {
            snapshot.clear();
            throw new AssertionError("Service query exposed mutable storage");
        } catch (UnsupportedOperationException expected) {
        }
    }

    private static String labels(Collection<RegisteredServiceProvider<Greeting>> rows) {
        return rows.stream().map(r -> r.getProvider().label()).collect(Collectors.joining(","));
    }

    private void add(String label, ServicePriority priority) {
        services.register(Greeting.class, new Value(label), this, priority);
    }

    @Override public void onEnable() {
        services = Bukkit.getServicesManager();
        base = (ServiceBase) Bukkit.getPluginManager().getPlugin("ServiceBase");
        if (base.getClass().getClassLoader() == getClass().getClassLoader()
            || services.getRegistration(Greeting.class).getPlugin() != base) {
            throw new AssertionError("Expected a dependency in another plugin class loader");
        }
        add("nested", ServicePriority.Highest);
        add("a", ServicePriority.Normal);
        add("b", ServicePriority.Normal);
        add("c", ServicePriority.Normal);
        add("d", ServicePriority.Normal);
        add("h", ServicePriority.High);
        add("l", ServicePriority.Low);
        var winner = new Value("winner");
        services.register(Greeting.class, winner, this, ServicePriority.Highest);
        var rows = services.getRegistrations(Greeting.class);
        var owned = services.getRegistrations(this);
        var known = services.getKnownServices();
        if (services.getRegistration(Greeting.class) != rows.iterator().next()
            || rows.iterator().next() != owned.getFirst() || services.load(Greeting.class) != winner
            || !services.isProvidedFor(Greeting.class)) throw new AssertionError("Wrong provider identity");
        immutable(rows);
        immutable(owned);
        immutable(known);
        base.record("order " + labels(rows));

        var first = new Value("first", "equal");
        var second = new Value("second", "equal");
        services.register(Greeting.class, first, this, ServicePriority.Low);
        services.register(Greeting.class, first, this, ServicePriority.High);
        services.register(Greeting.class, second, this, ServicePriority.Normal);
        services.register(Other.class, first, this, ServicePriority.Lowest);
        if (services.getKnownServices().size() != 2 || services.load(Other.class) != first
            || services.getRegistrations(this).size() != 11) throw new AssertionError("Missing second service");
        services.unregister(Greeting.class, first);
        base.record("identity " + labels(services.getRegistrations(Greeting.class)) + " "
            + services.load(Other.class).label());
        base.removeAcrossClasses(new Value("equivalent", "equal"));
        services.unregister(second);
        if (services.isProvidedFor(Other.class) || services.load(Other.class) != null
            || services.getRegistration(Other.class) != null || !services.getRegistrations(Other.class).isEmpty()
            || !rows.equals(services.getRegistrations(Greeting.class))) throw new AssertionError("Removal mismatch");
        services.unregisterAll(this);
        base.record("snapshot " + labels(rows) + " " + owned.size() + " " + known.size());
        base.record("fallback " + services.load(Greeting.class).label());
        add("late", ServicePriority.Low);
        add("active", ServicePriority.High);
        Bukkit.getGlobalRegionScheduler().run(this, task -> {
            base.record("global " + Bukkit.isGlobalTickThread() + " " + services.load(Greeting.class).label());
            Bukkit.getPluginManager().disablePlugin(this);
            base.record("disabled " + services.getRegistrations(this).size() + " " + services.load(Greeting.class).label());
        });
    }

    @Override public void onDisable() {
        base.record("client disable " + isEnabled() + " " + services.load(Greeting.class).label()
            + " " + services.getRegistrations(this).size());
    }
}
