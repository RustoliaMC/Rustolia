import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.lang.foreign.Arena;
import java.nio.file.Path;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicReference;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Item;
import org.bukkit.entity.Skeleton;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.event.entity.ItemSpawnEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.inventory.ItemStack;
import org.bukkit.plugin.Plugin;

import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;

public final class Wave0JLaneBProbe implements Listener {
    private record Identity(int id, UUID uuid) {
        static Identity of(Entity entity) {
            check(entity.getEntityId() > 0, "Missing numeric identity");
            return new Identity(entity.getEntityId(), java.util.Objects.requireNonNull(entity.getUniqueId()));
        }
    }

    private static void check(boolean condition, String detail) {
        if (!condition) throw new AssertionError(detail);
    }

    private void verify(Plugin plugin, Location at) {
        var world = at.getWorld();
        var manager = Bukkit.getPluginManager();
        var pending = new AtomicReference<Identity>();
        int[] calls = {0};
        boolean[] veto = {false};
        manager.registerEvent(CreatureSpawnEvent.class, this, EventPriority.NORMAL, (listener, raw) -> {
            if (!(raw instanceof CreatureSpawnEvent event)) return;
            if (!event.getEntity().getLocation().toVector().equals(at.toVector())) return;
            calls[0]++;
            check(pending.get().equals(Identity.of(event.getEntity())), "Creature identity changed before event");
            check(world.getEntity(pending.get().uuid()) == null, "Creature published before event");
            event.getEntity().setSilent(true);
            event.setCancelled(veto[0]);
        }, plugin);
        manager.registerEvent(ItemSpawnEvent.class, this, EventPriority.NORMAL, (listener, raw) -> {
            if (!(raw instanceof ItemSpawnEvent event)) return;
            if (!event.getEntity().getLocation().toVector().equals(at.toVector())) return;
            calls[0]++;
            check(pending.get().equals(Identity.of(event.getEntity())), "Drop identity changed before event");
            check(world.getEntity(pending.get().uuid()) == null, "Drop published before event");
            check(event.getEntity().getItemStack().getAmount() == 3, "Event missed initializer stack");
            event.getEntity().getItemStack().setAmount(2);
            event.setCancelled(veto[0]);
        }, plugin);

        for (boolean randomize : new boolean[]{false, true}) {
            var entity = world.spawn(at, Skeleton.class, randomize, candidate -> {
                var identity = Identity.of(candidate);
                pending.set(identity);
                check(world.getEntity(identity.uuid()) == null, "Creature published before initializer");
                check(candidate.getEquipment().getItemInMainHand().getType() ==
                    (randomize ? Material.BOW : Material.AIR), "Unexpected finalized equipment");
            });
            check(pending.get().equals(Identity.of(entity)) && world.getEntity(entity.getUniqueId()) == entity
                && entity.isSilent(), "Creature publication lost identity or event edits");
        }
        var failure = new IllegalArgumentException("initializer failed");
        try {
            world.spawn(at, Skeleton.class, candidate -> {
                pending.set(Identity.of(candidate));
                candidate.setCustomName("discarded");
                throw failure;
            });
            throw new AssertionError("Initializer exception was swallowed");
        } catch (IllegalArgumentException caught) {
            check(caught == failure && calls[0] == 2 && world.getEntity(pending.get().uuid()) == null,
                "Failed initializer published a creature or dispatched an event");
        }

        veto[0] = true;
        var cancelled = world.spawn(at, Skeleton.class, candidate -> pending.set(Identity.of(candidate)));
        check(pending.get().equals(Identity.of(cancelled)) && world.getEntity(cancelled.getUniqueId()) == null,
            "Vetoed creature lost identity or was published");

        try {
            world.dropItem(at, ItemStack.of(Material.STONE), candidate -> {
                pending.set(Identity.of(candidate));
                candidate.setItemStack(ItemStack.of(Material.APPLE, 3));
                throw failure;
            });
            throw new AssertionError("Drop initializer exception was swallowed");
        } catch (IllegalArgumentException caught) {
            check(caught == failure && calls[0] == 3 && world.getEntity(pending.get().uuid()) == null,
                "Failed initializer published a drop or dispatched an event");
        }

        for (boolean cancelledDrop : new boolean[]{true, false}) {
            veto[0] = cancelledDrop;
            Item drop = world.dropItem(at, ItemStack.of(Material.STONE), candidate -> {
                pending.set(Identity.of(candidate));
                check(world.getEntity(pending.get().uuid()) == null, "Drop published before initializer");
                candidate.setItemStack(ItemStack.of(Material.APPLE, 3));
            });
            check(pending.get().equals(Identity.of(drop)), "Drop identity changed after event");
            check(world.getEntity(drop.getUniqueId()) == (cancelledDrop ? null : drop),
                "Drop publication disagreed with event decision");
            if (!cancelledDrop) check(drop.getItemStack().isSimilar(ItemStack.of(Material.APPLE))
                && drop.getItemStack().getAmount() == 2, "Drop missed event stack edit");
        }
        check(calls[0] == 5, "Unexpected number of spawn events");
    }

    private void run(Path library) throws Throwable {
        var plugin = mock(Plugin.class);
        var meta = mock(io.papermc.paper.plugin.configuration.PluginMeta.class);
        doReturn("LaneBSpawnProbe").when(meta).getDisplayName();
        doReturn(meta).when(plugin).getPluginMeta();
        doReturn(true).when(plugin).isEnabled();
        doReturn("LaneBSpawnProbe").when(plugin).getName();
        var done = new CompletableFuture<Void>();
        var input = System.in;
        try (var arena = Arena.ofShared(); var pipe = new PipedInputStream(); var console = new PipedOutputStream(pipe)) {
            System.setIn(pipe);
            var host = PluginProbe.launcher(arena, library);
            Bukkit.getPluginManager().registerEvent(ServerLoadEvent.class, this, EventPriority.NORMAL, (listener, raw) -> {
                var world = Bukkit.getWorlds().getLast();
                var at = new Location(world, 40.5, 96, 40.5);
                world.addPluginChunkTicket(2, 2, plugin);
                world.getChunkAtAsync(2, 2, true, true).thenAccept(chunk ->
                    Bukkit.getRegionScheduler().execute(plugin, at, () -> {
                        try {
                            verify(plugin, at);
                            done.complete(null);
                        } catch (Throwable failure) {
                            done.completeExceptionally(failure);
                        }
                    })).exceptionally(error -> { done.completeExceptionally(error); return null; });
            }, plugin);
            done.orTimeout(60, TimeUnit.SECONDS).whenCompleteAsync((ignored, failure) -> Bukkit.shutdown());
            host.runSession();
            done.join();
        } finally {
            System.setIn(input);
            HandlerList.unregisterAll(this);
        }
        Bootstrap.realStdoutPrintln("Lane B spawn checks passed");
    }

    public static void main(String[] args) throws Throwable {
        var stderr = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        new Wave0JLaneBProbe().run(Path.of(args[0]).toAbsolutePath());
    }
}
