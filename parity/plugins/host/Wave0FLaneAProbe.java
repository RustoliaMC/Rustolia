import io.canvasmc.canvas.event.EntityPostTeleportAsyncEvent;
import io.canvasmc.canvas.event.EntityTeleportAsyncEvent;
import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.lang.foreign.Arena;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.entity.Cow;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Item;
import org.bukkit.entity.Skeleton;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason;
import org.bukkit.event.entity.EntityTeleportEvent;
import org.bukkit.event.entity.ItemSpawnEvent;
import org.bukkit.event.player.PlayerTeleportEvent.TeleportCause;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.inventory.ItemStack;
import org.bukkit.persistence.PersistentDataType;
import org.bukkit.plugin.Plugin;
import static org.mockito.Mockito.*;

/** Run with a fresh live plugin save and the native JVM library as the sole argument. */
public final class Wave0FLaneAProbe implements Listener {
    private final Plugin plugin = mock(Plugin.class);
    private final CompletableFuture<Void> done = new CompletableFuture<>();
    private final List<String> order = new ArrayList<>();
    private Entity pending;
    private boolean vetoItem;
    private Cow cow;
    private Location destination;
    private int checks;

    private void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message + " " + order);
        checks++;
    }

    private <T extends Event> void listen(Class<T> type, Consumer<T> action) {
        Bukkit.getPluginManager().registerEvent(type, this, EventPriority.NORMAL, (listener, raw) -> {
            if (!type.isInstance(raw)) return;
            try {
                action.accept(type.cast(raw));
            } catch (Throwable failure) {
                done.completeExceptionally(failure);
            }
        }, plugin);
    }

    private void initialize(Entity entity) {
        check(!entity.isValid() && !entity.isInWorld(), "Published before initializer");
        pending = entity;
        order.add("init");
        if (entity instanceof Item item) item.setItemStack(ItemStack.of(Material.APPLE, 3));
        else {
            entity.setCustomName("before");
            entity.getPersistentDataContainer().set(NamespacedKey.minecraft("probe"), PersistentDataType.INTEGER, 42);
        }
    }

    private void verify(Location at) {
        var world = at.getWorld();
        listen(CreatureSpawnEvent.class, event -> {
            if (pending == null || event.getEntity() != pending) return;
            check(!pending.isValid() && "before".equals(pending.getCustomName()), "Uninitialized creature");
            order.add(event.getSpawnReason().name());
            if (event.getSpawnReason() == SpawnReason.BREEDING) event.setCancelled(true);
            else pending.setSilent(true);
        });
        listen(ItemSpawnEvent.class, event -> {
            if (!(pending instanceof Item)) return;
            check(event.getEntity() == pending && !pending.isInWorld(), "Item identity or publication");
            check(event.getEntity().getItemStack().getAmount() == 3, "Uninitialized drop");
            order.add("item");
            if (vetoItem) event.setCancelled(true);
        });
        var failed = new IllegalArgumentException("Initializer failed");
        try {
            world.spawn(at, Cow.class, entity -> { throw failed; });
            throw new AssertionError("Initializer exception was swallowed");
        } catch (IllegalArgumentException error) {
            check(error == failed && order.isEmpty(), "Initializer failure");
        }
        var cancelled = world.spawnEntity(at, EntityType.COW, SpawnReason.BREEDING, this::initialize);
        check(cancelled == pending && !cancelled.isValid(), "Cancelled spawn succeeded");
        var spawned = world.spawnEntity(at, EntityType.COW, SpawnReason.CUSTOM, entity -> {
            initialize(entity);
            entity.setVisibleByDefault(false);
        });
        check(spawned == pending && world.getEntity(spawned.getUniqueId()) == pending
            && !spawned.isVisibleByDefault(), "Published spawn identity or visibility");
        spawned.setVisibleByDefault(true);
        cow = world.spawn(at, Cow.class, SpawnReason.CUSTOM, false, this::initialize);
        check(cow == pending && cow.isValid() && cow.isSilent() && "before".equals(cow.getCustomName()), "Live cow state");
        check(cow.getPersistentDataContainer().get(NamespacedKey.minecraft("probe"), PersistentDataType.INTEGER) == 42,
            "Lost spawn persistent data");
        check(world.spawn(at, Cow.class, this::initialize) == pending, "Class spawn");
        check(world.spawn(at, Cow.class, true, this::initialize) == pending, "Randomized class spawn");
        pending = null;
        var plain = (Skeleton) world.spawnEntity(at, EntityType.SKELETON, false);
        check(plain.getEquipment().getItemInMainHand().isEmpty(), "Unrandomized skeleton");
        var armed = (Skeleton) world.spawnEntity(at, EntityType.SKELETON, true);
        check(armed.getEquipment().getItemInMainHand().getType() == Material.BOW, "Randomized skeleton");
        var stack = ItemStack.of(Material.STONE);
        vetoItem = true;
        var vetoed = world.dropItem(at, stack, this::initialize);
        check(vetoed == pending && !vetoed.isValid() && world.getEntity(vetoed.getUniqueId()) == null, "Cancelled drop");
        vetoItem = false;
        var drop = world.dropItem(at, stack, this::initialize);
        check(drop == pending && drop.getItemStack().getType() == Material.APPLE, "Drop payload");
        var natural = world.dropItemNaturally(at, stack, this::initialize);
        check(natural == pending && natural.getItemStack().getAmount() == 3
            && natural.getLocation().distanceSquared(at) > 0 && stack.getType() == Material.STONE, "Natural drop");
        check(order.equals(List.of("init", "BREEDING", "init", "CUSTOM", "init", "CUSTOM", "init", "CUSTOM",
            "init", "CUSTOM", "init", "item", "init", "item", "init", "item")), "Spawn order");
        pending = null;
        order.clear();
        var snapshot = RustWorld.adapter(Cow.class, EntityAdapterDefaults::read);
        try {
            snapshot.setRotation(10, 25);
            throw new AssertionError("Snapshot accepted rotation");
        } catch (IllegalStateException error) {
            check(error.getMessage().contains("snapshot"), "Snapshot guard");
        }
        cow.setRotation(400, -100);
        var view = world.getEntity(cow.getUniqueId());
        check(view.getLocation().getYaw() == 40 && view.getPitch() == -90, "Rotation");
        check(view.getVelocity().isZero(), "Unexpected initial motion");
        cow.setVisibleByDefault(false);
        check(!view.isVisibleByDefault(), "Visibility");
        cow.setVisibleByDefault(true);
        cow.setHealth(7);
        cow.setGlowing(true);
        check(cow.getHealth() == 7 && cow.isGlowing(), "Live health and metadata");
        var original = cow.getLocation();
        destination = Bukkit.getWorlds().size() > 1 ? new Location(Bukkit.getWorlds().get(1), 4.5, 96, 4.5, 55, 15)
            : new Location(world, 36.5, 96, 36.5, 55, 15);
        listen(EntityTeleportAsyncEvent.class, event -> {
            if (event.getEntity() != cow) return;
            check(Bukkit.isOwnedByCurrentRegion(cow), "Wrong pre-event owner");
            order.add(event.getCause().name());
            if (event.getCause() != TeleportCause.COMMAND) event.setCancelled(true);
            else event.setTo(destination);
        });
        listen(EntityTeleportEvent.class, event -> {
            if (event.getEntity() != cow) return;
            check(destination.equals(event.getTo()), "Lost Canvas destination");
            order.add("bukkit");
            if (order.size() == 5) event.setCancelled(true);
            else event.getTo().setX(destination.getX() + 2);
        });
        listen(EntityPostTeleportAsyncEvent.class, event -> {
            if (event.getEntity() != cow) return;
            check(Bukkit.isOwnedByCurrentRegion(cow) && event.getCause() == TeleportCause.COMMAND, "Post owner or cause");
            check(event.getFrom().getWorld() == world && event.getTo().equals(destination.clone().add(2, 0, 0))
                && cow.getWorld() == destination.getWorld(), "Lost final destination");
            check(order.equals(List.of("PLUGIN", "PLUGIN", "UNKNOWN", "COMMAND", "bukkit", "COMMAND", "bukkit", "complete")), "Transfer order");
            done.complete(null);
        });
        var request = original.clone().add(1, 0, 0);
        cow.teleportAsync(request).thenCompose(success -> {
            check(!success && cow.getWorld() == world && cow.getX() != request.getX(), "Canvas veto");
            return cow.teleportAsync(request, new io.papermc.paper.entity.TeleportFlag[0]);
        }).thenCompose(success -> {
            check(!success, "Flags-only cause");
            return cow.teleportAsync(request, (TeleportCause) null);
        }).thenCompose(success -> {
            check(!success, "Null cause");
            return cow.teleportAsync(request, TeleportCause.COMMAND);
        }).thenCompose(success -> {
            check(!success && cow.getWorld() == world, "Bukkit veto");
            return cow.teleportAsync(request, TeleportCause.COMMAND, new io.papermc.paper.entity.TeleportFlag[0]);
        }).thenAccept(success -> {
            check(success && cow.isValid() && cow.getWorld() == destination.getWorld(), "Transfer publication");
            check(Bukkit.isPrimaryThread() && Bukkit.isOwnedByCurrentRegion(cow), "Completion owner");
            check(Math.abs(cow.getX() - destination.getX() - 2) < 0.5
                && Math.abs(cow.getZ() - destination.getZ()) < 0.5, "Native edited coordinates");
            order.add("complete");
        }).exceptionally(error -> { done.completeExceptionally(error); return null; });
    }

    private void run(Path library) throws Throwable {
        doReturn(true).when(plugin).isEnabled();
        doReturn("LaneAProbe").when(plugin).getName();
        var input = System.in;
        try (var arena = Arena.ofShared(); var pipe = new PipedInputStream(); var console = new PipedOutputStream(pipe)) {
            System.setIn(pipe);
            var host = PluginProbe.launcher(arena, library);
            listen(ServerLoadEvent.class, event -> {
                var world = Bukkit.getWorlds().getLast();
                var at = new Location(world, 40.5, 96, 40.5);
                world.addPluginChunkTicket(2, 2, plugin);
                world.getChunkAtAsync(2, 2, true, true).thenAccept(chunk -> {
                    if (chunk == null) throw new AssertionError("Chunk unavailable");
                    Bukkit.getRegionScheduler().execute(plugin, at, () -> {
                        try { verify(at); }
                        catch (Throwable failure) { done.completeExceptionally(failure); }
                    });
                }).exceptionally(error -> { done.completeExceptionally(error); return null; });
            });
            done.orTimeout(60, TimeUnit.SECONDS).whenCompleteAsync((ignored, failure) -> Bukkit.shutdown());
            host.runSession();
            done.join();
        } finally {
            System.setIn(input);
            HandlerList.unregisterAll(this);
        }
        Bootstrap.realStdoutPrintln("Lane A checks passed " + checks);
    }

    public static void main(String[] args) throws Throwable {
        var stderr = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        new Wave0FLaneAProbe().run(Path.of(args[0]).toAbsolutePath());
    }
}
