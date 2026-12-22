import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.lang.foreign.Arena;
import java.net.Socket;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.time.Instant;
import java.util.ArrayList;
import java.util.BitSet;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;
import net.minecraft.SharedConstants;
import net.minecraft.commands.arguments.ArgumentSignatures;
import net.minecraft.network.chat.LastSeenMessages;
import net.minecraft.network.protocol.game.ClientboundPlayerCombatKillPacket;
import net.minecraft.network.protocol.game.ClientboundPlayerPositionPacket;
import net.minecraft.network.protocol.game.ServerboundChatCommandSignedPacket;
import net.minecraft.network.protocol.game.ServerboundMovePlayerPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Bukkit;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.entity.Cow;
import org.bukkit.entity.Player;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.event.world.WorldInitEvent;
import org.bukkit.plugin.Plugin;
import static org.mockito.Mockito.*;

/** Run once per permission phase with a fresh server directory and native JVM library. */
public final class Wave0HLaneAProbe implements Listener {
    private final Plugin plugin = mock(Plugin.class);
    private final CompletableFuture<Void> done = new CompletableFuture<>();
    private final CompletableFuture<Void> pending = new CompletableFuture<>();
    private final List<String> events = new ArrayList<>();
    private final List<String> runs = new ArrayList<>();
    private boolean initialized;
    private Cow cow;

    private static void check(boolean value, String label) {
        if (!value) throw new AssertionError(label);
    }

    private void verify(Runnable action) {
        try { action.run(); }
        catch (Throwable error) { done.completeExceptionally(error); }
    }

    private <T extends Event> void listen(Class<T> type, Consumer<T> action) {
        Bukkit.getPluginManager().registerEvent(type, this, EventPriority.NORMAL, (listener, raw) -> {
            if (type.isInstance(raw)) verify(() -> action.accept(type.cast(raw)));
        }, plugin);
    }

    @SuppressWarnings({"deprecation", "removal"})
    private void startup() {
        var server = Bukkit.getServer();
        check(initialized && Bukkit.getPluginManager().getPermission("probe.parent") != null, "startup permissions");
        for (Runnable action : List.<Runnable>of(server::restart, server.spigot()::restart, server::reload, server::reloadData)) {
            try {
                action.run();
                throw new AssertionError("Unsupported lifecycle call succeeded");
            } catch (UnsupportedOperationException expected) {
                check(!server.isStopping(), "lifecycle call stopped the host");
            }
        }
        Bukkit.getCommandMap().register("probe", new Command("window") {
            @Override public boolean execute(CommandSender sender, String label, String[] args) {
                verify(() -> runCommand((Player) sender, args[0]));
                return true;
            }
        });
        Thread.ofPlatform().daemon().start(this::client);
    }

    private void runCommand(Player player, String arg) {
        runs.add(arg);
        switch (arg) {
            case "initial" -> {
                check(player.hasPermission("probe.parent") && player.hasPermission("probe.child")
                    && player.isPermissionSet("probe.denied") && !player.hasPermission("probe.denied"),
                    "default permissions and children");
                check(!player.performCommand("probe-missing"), "unknown player command");
                cow = player.getWorld().spawn(player.getLocation(), Cow.class);
                check(!Bukkit.dispatchCommand(cow, "op WindowProbe"), "entity permissions");
                check(Bukkit.dispatchCommand(cow, "minecraft:kill @s"), "entity dispatch");
                check(player.performCommand(" /minecraft:tp   ~ ~1 ~ "), "player teleport");
                Bukkit.getGlobalRegionScheduler().execute(plugin, () -> verify(() -> {
                    var sender = Bukkit.getConsoleSender();
                    check(!Bukkit.dispatchCommand(sender, "probe-missing"), "unknown console command");
                    check(Bukkit.dispatchCommand(sender, "tag WindowProbe add temporary"), "console add");
                    check(Bukkit.dispatchCommand(sender, "tag WindowProbe remove temporary"), "console remove");
                    check(Bukkit.dispatchCommand(sender, "minecraft:tag WindowProbe add console"), "console dispatch");
                }));
            }
            case "edited" -> check(player.performCommand("tag @s add player"), "nested player dispatch");
            case "signed" -> {
                check(player.getLocation().getX() == 40.5, "movement before teleport confirmation");
                check(events.equals(List.of("/window initial", "/window cancel", "/window edit", "/window signed")),
                    "preprocess order " + events);
                check(runs.equals(List.of("initial", "edited", "signed")), "executor order " + runs);
                pending.complete(null);
            }
            case "confirmed" -> player.getScheduler().runAtFixedRate(plugin, task -> verify(() -> {
                if (cow.isDead() && player.getScoreboardTags().containsAll(List.of("player", "console"))) {
                    task.cancel();
                    check(events.size() == 5 && runs.size() == 4, "duplicate dispatch");
                    check(!player.getScoreboardTags().contains("temporary"), "console command order");
                    LiveApiProbe.verifyZeroHealth(player);
                }
            }), null, 1, 1);
            default -> throw new AssertionError("Unexpected argument " + arg);
        }
    }

    private void client() {
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, Bukkit.getPort(), "WindowProbe", null,
                net.minecraft.server.level.ClientInformation.createDefault(),
                ((org.bukkit.craftbukkit.CraftServer) Bukkit.getServer()).getServer().registryAccess());
            var initial = client.join(new Vec3(40.5, 64, 40.5));
            client.command("window initial");
            client.accept(initial);
            var packet = client.receivePlayPacket();
            while (!(packet instanceof ClientboundPlayerPositionPacket teleport)) packet = client.receivePlayPacket();
            check(teleport.change().position().y == 65, "native player source");
            client.send(client.server, new ServerboundMovePlayerPacket.PosRot(new Vec3(41.5, 65, 40.5), 0, 0, true, false));
            client.command("window cancel");
            client.command("window edit");
            client.send(client.server, new ServerboundChatCommandSignedPacket("window signed", Instant.now(), 0,
                ArgumentSignatures.EMPTY, new LastSeenMessages.Update(0, new BitSet(), (byte) 1)));
            pending.get(10, TimeUnit.SECONDS);
            client.accept(teleport);
            client.command("window confirmed");
            while (!(client.receivePlayPacket() instanceof ClientboundPlayerCombatKillPacket)) {
                // Drain the damage and inventory updates preceding the death screen.
            }
            done.complete(null);
        } catch (Throwable error) { done.completeExceptionally(error); }
    }

    private void run(Path library, boolean early) throws Throwable {
        var root = PluginLibraries.serverRoot();
        if (!early) {
            Files.createDirectories(root.resolve("config"));
            Files.writeString(root.resolve("config/paper-global.yml"),
                "misc:\n  load-permissions-yml-before-plugins: false\n", StandardOpenOption.CREATE_NEW);
            Files.writeString(root.resolve("bukkit.yml"),
                "settings:\n  permissions-file: custom.yml\n", StandardOpenOption.CREATE_NEW);
        }
        Files.writeString(root.resolve(early ? "permissions.yml" : "custom.yml"), """
            probe.parent:
              default: true
              children:
                probe.child: true
                probe.denied: false
                minecraft.command.kill: true
                minecraft.command.selector: true
            """, StandardOpenOption.CREATE_NEW);
        doReturn(true).when(plugin).isEnabled();
        doReturn("WindowProbe").when(plugin).getName();
        var input = System.in;
        try (var arena = Arena.ofShared(); var pipe = new PipedInputStream(); var console = new PipedOutputStream(pipe)) {
            System.setIn(pipe);
            var host = PluginProbe.launcher(arena, library);
            listen(WorldInitEvent.class, event -> {
                check((Bukkit.getPluginManager().getPermission("probe.parent") != null) == early, "permission phase");
                initialized = true;
            });
            listen(ServerLoadEvent.class, event -> startup());
            listen(PlayerCommandPreprocessEvent.class, event -> {
                events.add(event.getMessage());
                if (event.getMessage().equals("/window cancel")) event.setCancelled(true);
                if (event.getMessage().equals("/window edit")) event.setMessage("/window edited");
            });
            done.orTimeout(45, TimeUnit.SECONDS).whenCompleteAsync((ignored, failure) -> Bukkit.shutdown());
            host.runSession();
            done.join();
        } finally {
            System.setIn(input);
            HandlerList.unregisterAll(this);
        }
        Bootstrap.realStdoutPrintln("Command and startup probe passed (early=" + early + ")");
    }

    public static void main(String[] args) throws Throwable {
        var stderr = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        new Wave0HLaneAProbe().run(Path.of(args[0]).toAbsolutePath(), Boolean.parseBoolean(args[1]));
    }
}
