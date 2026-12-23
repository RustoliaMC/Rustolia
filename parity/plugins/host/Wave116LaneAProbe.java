import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.lang.foreign.Arena;
import java.net.Socket;
import java.nio.file.Path;
import java.util.List;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Consumer;
import net.minecraft.SharedConstants;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.block.CreatureSpawner;
import org.bukkit.block.ShulkerBox;
import org.bukkit.entity.Cow;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.LightningStrike;
import org.bukkit.entity.Player;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.event.weather.LightningStrikeEvent;
import org.bukkit.metadata.FixedMetadataValue;
import org.bukkit.plugin.Plugin;
import org.bukkit.scoreboard.Criteria;
import static org.mockito.Mockito.*;

/** Run independently with the native library and one issue number. */
@SuppressWarnings({"deprecation", "removal"})
public final class Wave116LaneAProbe implements Listener {
    private final Plugin plugin = mock(Plugin.class);
    private final CompletableFuture<Void> done = new CompletableFuture<>();

    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }

    private <T extends Event> void listen(Class<T> type, Consumer<T> body) {
        Bukkit.getPluginManager().registerEvent(type, this, EventPriority.NORMAL, (listener, event) -> {
            try {
                if (type.isInstance(event)) body.accept(type.cast(event));
            } catch (Throwable error) {
                done.completeExceptionally(error);
            }
        }, plugin);
    }

    private static Entity anotherView(Entity original) {
        return RustWorld.adapter(Entity.class, (proxy, method, args) -> switch (method.getName()) {
            case "getEntityId" -> original.getEntityId();
            case "getUniqueId" -> original.getUniqueId();
            case "getWorld" -> original.getWorld();
            default -> EntityAdapterDefaults.read(proxy, method, args);
        });
    }

    private void metadata(Player player) {
        var other = mock(Plugin.class);
        var cow = player.getWorld().spawn(player.getLocation(), Cow.class);
        for (Entity entity : List.of(player, cow)) {
            Entity view = entity == player ? player : anotherView(entity);
            var first = new FixedMetadataValue(plugin, 1);
            var second = new FixedMetadataValue(other, 2);
            var replacement = new FixedMetadataValue(plugin, 3);
            entity.setMetadata("combat", first);
            view.setMetadata("combat", second);
            view.setMetadata("combat", replacement);
            check(entity.hasMetadata("combat") && entity.getMetadata("combat").size() == 2
                && entity.getMetadata("combat").containsAll(List.of(replacement, second)), "plugin ownership");
            entity.removeMetadata("combat", plugin);
            check(view.getMetadata("combat").equals(List.of(second)), "remove only one owner");
            view.removeMetadata("combat", other);
            check(!entity.hasMetadata("combat") && entity.getMetadata("combat").isEmpty(), "last owner removed");
        }
    }

    private static void tiles(Player player) throws Throwable {
        var states = new BlockTileStates();
        var block = player.getLocation().getBlock();
        var fields = new CompoundTag();
        var entity = new CompoundTag();
        entity.putString("id", "minecraft:cow");
        var spawn = new CompoundTag();
        spawn.put("entity", entity);
        fields.put("SpawnData", spawn);
        fields.putShort("Delay", (short) 123);
        fields.putInt("RequiredPlayerRange", 31);
        var spawner = Blocks.SPAWNER.defaultBlockState();
        var saved = (CreatureSpawner) states.create(block, spawner, true, true, null, null, null,
            fields::copy, ignored -> {});
        var live = (CreatureSpawner) states.create(block, spawner, false, true, null, null, null,
            fields::copy, ignored -> {});
        check(saved.getSpawnedType() == EntityType.COW && saved.getRequiredPlayerRange() == 31, "spawner data");
        fields.putShort("Delay", (short) 97);
        check(saved.getDelay() == 123 && live.getDelay() == 97, "snapshot isolation and live refresh");

        var item = new CompoundTag();
        item.putByte("Slot", (byte) 4);
        item.putString("id", "minecraft:diamond");
        item.putInt("count", 3);
        var items = new ListTag();
        items.add(item);
        var box = new CompoundTag();
        box.put("Items", items);
        var shulker = (ShulkerBox) states.create(block,
            net.minecraft.core.registries.BuiltInRegistries.BLOCK.getValue(
                net.minecraft.resources.Identifier.withDefaultNamespace("blue_shulker_box")).defaultBlockState(),
            true, true, null, null, null, box::copy, ignored -> {});
        var stack = shulker.getInventory().getItem(4);
        check(stack != null && stack.getType() == Material.DIAMOND && stack.getAmount() == 3, "shulker inventory");
    }

    private static void scoreboard(Player player) {
        var cow = player.getWorld().spawn(player.getLocation(), Cow.class, actor -> actor.addScoreboardTag("born"));
        var view = anotherView(cow);
        var board = Bukkit.getScoreboardManager().getNewScoreboard();
        var team = board.registerNewTeam("actors");
        team.addEntity(cow);
        check(team.hasEntity(view) && team.hasEntry(cow.getUniqueId().toString())
            && team.equals(board.getEntityTeam(view)), "team single and lookup");
        check(team.removeEntity(view), "team removal");
        team.addEntities(List.of(player, cow));
        check(team.hasEntry(player.getName()) && team.hasEntity(view)
            && team.removeEntities(List.of(player, view)), "bulk membership");
        var objective = board.registerNewObjective("points", Criteria.DUMMY,
            net.kyori.adventure.text.Component.text("Points"));
        objective.getScoreFor(cow).setScore(12);
        check(board.getScoresFor(view).iterator().next().getScore() == 12, "shared score");
        board.resetScoresFor(view);
        check(!objective.getScoreFor(cow).isScoreSet(), "reset score");
        var retained = view.getScoreboardTags();
        check(retained.equals(Set.of("born")) && cow.addScoreboardTag("combat")
            && !view.addScoreboardTag("combat") && retained.remove("born"), "native tag mutations");
        check(cow.getScoreboardTags().equals(Set.of("combat")) && cow.removeScoreboardTag("combat")
            && retained.isEmpty(), "retained tag set");
    }

    private void lightning(Player player) {
        var seen = new AtomicReference<LightningStrike>();
        listen(LightningStrikeEvent.class, event -> {
            if (event.getCause() != LightningStrikeEvent.Cause.CUSTOM) return;
            var bolt = event.getLightning();
            check(bolt.getFlashCount() >= 1 && bolt.getFlashCount() <= 3 && bolt.getLifeTicks() == 2,
                "native initial fields");
            bolt.setFlashCount(4);
            bolt.setLifeTicks(17);
            bolt.setCausingPlayer(player);
            check(bolt.getFlashes() == 4 && bolt.getCausingEntity() == player, "event mutations");
            if (!seen.compareAndSet(null, bolt)) event.setCancelled(true);
        });
        var at = player.getLocation().add(0, 8, 0);
        var bolt = player.getWorld().strikeLightningEffect(at);
        check(bolt.getUniqueId().equals(seen.get().getUniqueId()) && bolt.getLifeTicks() == 17
            && bolt.getFlashCount() == 4 && bolt.getCausingPlayer() == player, "published strike");
        bolt.setFlashes(0);
        seen.get().setLifeTicks(9);
        seen.get().setCausingPlayer(null);
        check(bolt.getLifeTicks() == 9 && seen.get().getFlashCount() == 0 && bolt.getCausingEntity() == null,
            "owner edits through both views");
        try {
            bolt.setFlashCount(-1);
            throw new AssertionError("negative flash count accepted");
        } catch (IllegalArgumentException expected) {
            check(bolt.getFlashCount() == 0, "rejected edit changed the strike");
        }
        var cancelled = player.getWorld().strikeLightningEffect(at);
        check(cancelled.isDead() && !cancelled.isValid() && bolt.isValid(), "cancelled strike isolation");
    }

    private void client() {
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, Bukkit.getPort(), "LaneProbe", null,
                net.minecraft.server.level.ClientInformation.createDefault(),
                ((org.bukkit.craftbukkit.CraftServer) Bukkit.getServer()).getServer().registryAccess());
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
            client.command("laneprobe");
            done.get(30, TimeUnit.SECONDS);
        } catch (Throwable error) {
            done.completeExceptionally(error);
        }
    }

    private void run(Path library, int issue) throws Throwable {
        doReturn(true).when(plugin).isEnabled();
        doReturn("LaneProbe").when(plugin).getName();
        var previous = System.in;
        try (var arena = Arena.ofShared(); var pipe = new PipedInputStream(); var console = new PipedOutputStream(pipe)) {
            System.setIn(pipe);
            var host = PluginProbe.launcher(arena, library);
            listen(PlayerCommandPreprocessEvent.class, event -> {
                if (!event.getMessage().equals("/laneprobe")) return;
                event.setCancelled(true);
                var player = event.getPlayer();
                player.getScheduler().runDelayed(plugin, ignored -> {
                    try {
                        switch (issue) {
                            case 190 -> metadata(player);
                            case 276 -> tiles(player);
                            case 466 -> scoreboard(player);
                            case 506 -> lightning(player);
                            default -> throw new AssertionError("Unknown issue " + issue);
                        }
                        done.complete(null);
                    } catch (Throwable failure) {
                        done.completeExceptionally(failure);
                    }
                }, null, 8);
            });
            listen(ServerLoadEvent.class, event -> Thread.ofPlatform().daemon().start(this::client));
            done.orTimeout(45, TimeUnit.SECONDS).whenCompleteAsync((ignored, failure) -> Bukkit.shutdown());
            host.runSession();
            done.join();
        } finally {
            System.setIn(previous);
            HandlerList.unregisterAll(this);
        }
        Bootstrap.realStdoutPrintln("Lane A regression passed #" + issue);
    }

    public static void main(String[] args) throws Throwable {
        var stderr = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        new Wave116LaneAProbe().run(Path.of(args[0]).toAbsolutePath(), Integer.parseInt(args[1]));
    }
}
