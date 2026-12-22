import java.io.DataInputStream;
import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.lang.foreign.Arena;
import java.net.Socket;
import java.nio.ByteBuffer;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;
import net.minecraft.SharedConstants;
import net.minecraft.network.protocol.common.ClientboundCustomPayloadPacket;
import net.minecraft.network.protocol.common.custom.DiscardedPayload;
import net.minecraft.network.protocol.game.ClientboundSetScorePacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Bukkit;
import org.bukkit.NamespacedKey;
import org.bukkit.boss.BarColor;
import org.bukkit.boss.BarFlag;
import org.bukkit.boss.BarStyle;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.player.AsyncPlayerPreLoginEvent;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.raid.RaidTriggerEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.plugin.Plugin;
import org.bukkit.scoreboard.Criteria;
import org.bukkit.scoreboard.DisplaySlot;
import static org.mockito.Mockito.*;

/** Run with a fresh local server directory and the native JVM library as argument. */
public final class LaneAConnectionProbe implements Listener {
    private static final String CHANNEL = "probe:burst";
    private final Plugin plugin = mock(Plugin.class);
    private final CompletableFuture<Void> done = new CompletableFuture<>();
    private final CompletableFuture<Void> cookies = new CompletableFuture<>();
    private final CompletableFuture<org.bukkit.Raid> triggered = new CompletableFuture<>();
    private final CompletableFuture<Void> stopped = new CompletableFuture<>();

    private static void check(boolean ok, String what) {
        if (!ok) throw new AssertionError(what);
    }

    private <T extends Event> void listen(Class<T> type, Consumer<T> listener) {
        Bukkit.getPluginManager().registerEvent(type, this, EventPriority.NORMAL, (ignored, event) -> {
            try { listener.accept(type.cast(event)); }
            catch (Throwable failure) { done.completeExceptionally(failure); }
        }, plugin);
    }

    private void preLogin(AsyncPlayerPreLoginEvent event) {
        if (!event.getName().equals("Cookie")) return;
        var connection = event.getConnection();
        var key = new NamespacedKey("probe", "a");
        var first = connection.retrieveCookie(key);
        var second = connection.retrieveCookie(key);
        var other = connection.retrieveCookie(new NamespacedKey("probe", "b"));
        first.thenCombine(second, (a, b) -> {
            check(a == null && Arrays.equals(b, new byte[]{42}), "same-key cookie order");
            return b;
        }).thenCombine(other, (a, b) -> {
            check(b.length == 0, "present empty cookie");
            return b;
        }).whenComplete((ignored, failure) -> {
            if (failure == null) cookies.complete(null);
            else cookies.completeExceptionally(failure);
        });
    }

    private void login() throws Exception {
        try (var socket = new Socket("127.0.0.1", Bukkit.getPort())) {
            socket.setSoTimeout(10000);
            var out = socket.getOutputStream();
            var in = new DataInputStream(socket.getInputStream());
            out.write(ByteBuffer.allocate(17).put((byte) 16).put((byte) 0).put((byte) 0x89).put((byte) 6)
                .put((byte) 9).put("localhost".getBytes()).putShort((short) Bukkit.getPort()).put((byte) 2).array());
            out.write(ByteBuffer.allocate(25).put((byte) 24).put((byte) 0).put((byte) 6).put("Cookie".getBytes()).array());
            for (String key : new String[]{"probe:a", "probe:a", "probe:b"}) {
                check(in.readUnsignedByte() == 9 && in.readUnsignedByte() == 5 && in.readUnsignedByte() == 7, "cookie packet");
                check(Arrays.equals(in.readNBytes(7), key.getBytes()), "cookie key");
            }
            for (byte[] value : new byte[][]{{1, 0}, {0}, {1, 1, 42}}) {
                out.write(9 + value.length);
                out.write(4);
                out.write(7);
                out.write((value.length == 2 ? "probe:b" : "probe:a").getBytes());
                out.write(value);
            }
            check(in.readUnsignedByte() == 3 && in.readUnsignedByte() == 3, "login resumed");
            cookies.get(3, TimeUnit.SECONDS);
        }
    }

    private void worldRecipients() {
        var world = mock(org.bukkit.World.class);
        var player = mock(org.bukkit.entity.Player.class);
        var leaving = mock(org.bukkit.entity.Player.class);
        doReturn(true).when(player).isConnected();
        doReturn(java.util.Set.of(CHANNEL)).when(player).getListeningPluginChannels();
        doReturn(java.util.List.of(player, leaving)).when(world).getPlayers();
        check(PlayerChannels.listening(world).equals(java.util.Set.of(CHANNEL)), "connected recipients only");
        byte[] data = {1};
        PlayerChannels.broadcast(world, plugin, CHANNEL, data);
        verify(player).sendPluginMessage(plugin, CHANNEL, data);
        verify(leaving, never()).sendPluginMessage(any(), any(), any());
        doReturn(java.util.List.of()).when(world).getPlayers();
        check(PlayerChannels.listening(world).isEmpty(), "empty world after transfer");
        PlayerChannels.broadcast(world, plugin, CHANNEL, data);
        verify(player, times(1)).sendPluginMessage(plugin, CHANNEL, data);
        try {
            PlayerChannels.broadcast(world, plugin, "probe:unknown", data);
            throw new AssertionError("empty world skipped validation");
        } catch (org.bukkit.plugin.messaging.ChannelNotRegisteredException expected) {}
    }

    private void retryScoreboard(LiveHost host) throws Exception {
        var sink = mock(ViewerChanges.class);
        doReturn(true).when(sink).submit(eq(8000), eq(28), any());
        var player = mock(CraftPlayer.class);
        doReturn("Recovery").when(player).getName();
        doReturn(8000).when(player).getEntityId();
        var rejected = new java.util.concurrent.atomic.AtomicBoolean();
        var replayed = new CompletableFuture<Void>();
        doAnswer(call -> {
            if (call.getArgument(1) instanceof ClientboundSetScorePacket score) {
                if (rejected.compareAndSet(false, true)) return false;
                if (score.score() == 32) replayed.complete(null);
            }
            return true;
        }).when(sink).scoreboard(eq(8000), any());
        doReturn(true).when(sink).removeScoreboardEntry(eq(8000), anyInt(), anyString());
        var boards = new PluginScoreboards(host, sink);
        boards.attach(player);
        try {
            var board = player.getScoreboard();
            var obj = board.registerNewObjective("retry", Criteria.DUMMY, net.kyori.adventure.text.Component.text("Replay"));
            obj.setDisplaySlot(DisplaySlot.SIDEBAR);
            board.registerNewTeam("survivor").addEntry("Recovery");
            obj.getScore("Recovery").setScore(32);
            replayed.get(5, TimeUnit.SECONDS);
            verify(sink).removeScoreboardEntry(8000, 24, "retry");
            verify(sink).removeScoreboardEntry(8000, 28, "survivor");
            verify(sink, atLeast(2)).scoreboard(eq(8000), isA(net.minecraft.network.protocol.game.ClientboundSetObjectivePacket.class));
            verify(sink, atLeast(3)).scoreboard(eq(8000), isA(net.minecraft.network.protocol.game.ClientboundSetPlayerTeamPacket.class));
        } finally {
            boards.detach(player);
        }
    }

    private void burst(CraftPlayer player) {
        var world = player.getWorld();
        player.addChannel(CHANNEL);
        check(world.getListeningPluginChannels().contains(CHANNEL), "world subscription");
        for (var other : Bukkit.getWorlds()) {
            if (other != world) check(!other.getListeningPluginChannels().contains(CHANNEL), "world isolation");
        }
        var board = player.getScoreboard();
        var objective = board.registerNewObjective("burst", Criteria.DUMMY, net.kyori.adventure.text.Component.text("Burst"));
        objective.setDisplaySlot(DisplaySlot.SIDEBAR);
        for (int i = 0; i < 300; i++) {
            world.sendPluginMessage(plugin, CHANNEL, ByteBuffer.allocate(4).putInt(i).array());
            objective.getScore("entry" + i).setScore(i + 1);
        }
        player.removeChannel(CHANNEL);
        check(!world.getListeningPluginChannels().contains(CHANNEL), "fresh world membership");
        world.sendPluginMessage(plugin, CHANNEL, new byte[0]);
        try {
            world.sendPluginMessage(plugin, "probe:unknown", new byte[0]);
            throw new AssertionError("unregistered channel");
        } catch (org.bukkit.plugin.messaging.ChannelNotRegisteredException expected) {}
        player.addAttachment(plugin, "minecraft.command.raid", true);
    }

    @SuppressWarnings("removal")
    private void raid(RaidTriggerEvent event) {
        var raid = event.getRaid();
        var world = event.getWorld();
        check(raid == world.getRaid(raid.getId()) && world.getRaids().contains(raid), "registry identity");
        check(CompletableFuture.supplyAsync(() -> world.getRaid(raid.getId())).orTimeout(3, TimeUnit.SECONDS).join() == null,
            "uncommitted trigger leaked outside its owner");
        for (var other : Bukkit.getWorlds()) {
            if (other != world) check(other.getRaid(raid.getId()) == null, "world-local raid ID");
        }
        check(world.locateNearestRaid(raid.getLocation(), 1) == raid, "nearest raid");
        raid.setBadOmenLevel(4);
        raid.setTotalWaves(4);
        check(raid.getTotalGroups() == 5 && raid.getTotalWaves() == 4, "raid mutation");
        try {
            raid.setTotalWaves(8);
            throw new AssertionError("invalid wave count");
        } catch (IllegalArgumentException expected) {}
        var key = new NamespacedKey("probe", "trigger");
        raid.getPersistentDataContainer().set(key, org.bukkit.persistence.PersistentDataType.INTEGER, 20);
        check(raid.getPersistentDataContainer().get(key, org.bukkit.persistence.PersistentDataType.INTEGER) == 20,
            "raid persistent data");
        var bar = raid.getBossBar();
        bar.addPlayer(event.getPlayer());
        check(bar.getPlayers().contains(event.getPlayer()), "boss bar member added");
        bar.removeAll();
        check(bar.getPlayers().isEmpty(), "boss bar members cleared");
        bar.setColor(BarColor.GREEN);
        bar.setStyle(BarStyle.SEGMENTED_6);
        bar.setTitle("Custom");
        bar.setProgress(0.5);
        bar.addFlag(BarFlag.CREATE_FOG);
        bar.setVisible(false);
        check(raid.getBossBar() == bar && !bar.isVisible() && bar.getProgress() == 0.5
            && bar.getColor() == BarColor.GREEN && bar.getStyle() == BarStyle.SEGMENTED_6
            && bar.getTitle().equals("Custom") && bar.hasFlag(BarFlag.CREATE_FOG), "boss bar mutation");
        triggered.complete(raid);
    }

    private void client() {
        try (var socket = new Socket()) {
            login();
            var client = new LocalClient(socket, Bukkit.getPort(), "Burst", null,
                net.minecraft.server.level.ClientInformation.createDefault(),
                ((org.bukkit.craftbukkit.CraftServer) Bukkit.getServer()).getServer().registryAccess());
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
            client.command("burst");
            int messages = 0, rows = 0;
            while (messages < 300 || rows < 300) {
                var packet = client.receivePlayPacket();
                if (packet instanceof ClientboundCustomPayloadPacket custom && custom.payload() instanceof DiscardedPayload payload
                        && payload.id().toString().equals(CHANNEL)) {
                    check(ByteBuffer.wrap(payload.data()).getInt() == messages++, "ordered plugin delivery");
                }
                if (packet instanceof ClientboundSetScorePacket score && score.objectiveName().equals("burst")) {
                    check(score.score() == ++rows && rows == messages, "ordered score delivery");
                }
            }
            client.command("raid start 2");
            while (!triggered.isDone()) {
                if (client.receivePlayPacket() instanceof net.minecraft.network.protocol.game.ClientboundSystemChatPacket chat)
                    check(triggered.isDone(), "Raid command returned " + chat.content().getString());
            }
            triggered.join();
            stopped.get(5, TimeUnit.SECONDS);
            done.complete(null);
        } catch (Throwable failure) { done.completeExceptionally(failure); }
    }

    private void run(Path library) throws Throwable {
        doReturn(true).when(plugin).isEnabled();
        doReturn("ConnectionProbe").when(plugin).getName();
        var previous = System.in;
        try (var arena = Arena.ofShared(); var pipe = new PipedInputStream(); var console = new PipedOutputStream(pipe)) {
            System.setIn(pipe);
            var host = PluginProbe.launcher(arena, library);
            listen(AsyncPlayerPreLoginEvent.class, this::preLogin);
            listen(PlayerCommandPreprocessEvent.class, event -> {
                if (event.getMessage().equals("/burst")) {
                    event.setCancelled(true);
                    burst((CraftPlayer) event.getPlayer());
                }
            });
            listen(RaidTriggerEvent.class, this::raid);
            // The flat test world has no village, so the owner stops the
            // newly committed raid on its next tick.
            listen(org.bukkit.event.raid.RaidStopEvent.class, event -> {
                var raid = event.getRaid();
                check(raid == triggered.getNow(null), "same raid across owner ticks");
                check(raid.getBadOmenLevel() == 4 && raid.getTotalWaves() == 4
                    && raid.getBossBar().getTitle().equals("Custom"), "committed raid edits");
                stopped.complete(null);
            });
            listen(ServerLoadEvent.class, event -> {
                Bukkit.getMessenger().registerOutgoingPluginChannel(plugin, CHANNEL);
                worldRecipients();
                try { retryScoreboard(host); }
                catch (Exception error) { throw new IllegalStateException(error); }
                Thread.ofPlatform().daemon().start(this::client);
            });
            done.orTimeout(45, TimeUnit.SECONDS).whenCompleteAsync((ignored, failure) -> Bukkit.shutdown());
            host.runSession();
            done.join();
        } finally {
            System.setIn(previous);
            HandlerList.unregisterAll(this);
        }
        Bootstrap.realStdoutPrintln("Lane A connection probe passed");
    }

    public static void main(String[] args) throws Throwable {
        var stderr = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        System.setProperty("MC_DEBUG_ENABLED", "true");
        System.setProperty("MC_DEBUG_DEV_COMMANDS", "true");
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        new LaneAConnectionProbe().run(Path.of(args[0]).toAbsolutePath());
    }
}
