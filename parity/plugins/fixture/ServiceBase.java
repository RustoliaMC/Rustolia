package fixture;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import org.bukkit.Bukkit;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.server.PluginDisableEvent;
import org.bukkit.event.server.ServiceRegisterEvent;
import org.bukkit.event.server.ServiceUnregisterEvent;
import org.bukkit.plugin.RegisteredServiceProvider;
import org.bukkit.plugin.ServicePriority;
import org.bukkit.plugin.java.JavaPlugin;

/** Publishes the service interface from one JAR and observes the registrations
 * made by a second plugin in its own class loader. */
public final class ServiceBase extends JavaPlugin implements Listener {
    public interface Greeting { String label(); }
    public interface Other extends Greeting {}

    private final List<String> trace = Collections.synchronizedList(new ArrayList<>());

    public void record(String entry) {
        trace.add(entry);
    }

    public List<String> snapshot() {
        return List.copyOf(trace);
    }

    public void removeAcrossClasses(Object equalProvider) {
        int start = trace.size();
        Bukkit.getServicesManager().unregister(equalProvider);
        // Class identity hash codes differ between isolated plugin loaders.
        // Normalize only this pair of independent, cross-class notifications.
        if (trace.size() != start + 2) throw new AssertionError("Incomplete provider cleanup");
        Collections.sort(trace.subList(start, start + 2));
    }

    @Override public void onEnable() {
        var services = Bukkit.getServicesManager();
        if (services != getServer().getServicesManager() || !services.getKnownServices().isEmpty()
            || services.load(Greeting.class) != null || services.getRegistration(Greeting.class) != null
            || services.isProvidedFor(Greeting.class) || !services.getRegistrations(Greeting.class).isEmpty()) {
            throw new AssertionError("Expected a fresh service registry");
        }
        getServer().getPluginManager().registerEvents(this, this);
        services.register(Greeting.class, () -> "fallback", this, ServicePriority.Lowest);
    }

    private void observe(String op, RegisteredServiceProvider<?> row) {
        var services = Bukkit.getServicesManager();
        var active = services.load(Greeting.class);
        record(op + row.getService().getSimpleName() + " " + ((Greeting) row.getProvider()).label()
            + " " + row.getPriority() + " " + row.getPlugin().getName() + " " + row.getPlugin().isEnabled()
            + " " + (active == null ? "none" : active.label()) + " " + services.getRegistrations(row.getPlugin()).size());
    }

    @EventHandler public void registered(ServiceRegisterEvent event) throws Exception {
        var row = event.getProvider();
        observe("+", row);
        if (row.getProvider() instanceof Greeting greeting && greeting.label().equals("nested")) {
            // Another thread must be able to look up the registration while
            // this event is running. Remove the exact instance reentrantly.
            var services = Bukkit.getServicesManager();
            var view = CompletableFuture.supplyAsync(() -> services.getRegistration(Greeting.class));
            if (view.get(3, TimeUnit.SECONDS) != row) throw new AssertionError("Unpublished registration");
            services.unregister(Greeting.class, greeting);
            record("nested returned " + services.load(Greeting.class).label());
        }
    }

    @EventHandler public void unregistered(ServiceUnregisterEvent event) {
        observe("-", event.getProvider());
    }

    @EventHandler public void disabling(PluginDisableEvent event) {
        if (event.getPlugin().getName().equals("ServiceClient")) {
            record("disabling " + event.getPlugin().isEnabled() + " "
                + Bukkit.getServicesManager().getRegistrations(event.getPlugin()).size());
        }
    }

    @Override public void onDisable() {
        record("base disable " + Bukkit.getServicesManager().load(Greeting.class).label());
    }
}
