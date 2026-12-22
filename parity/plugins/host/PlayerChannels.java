import com.destroystokyo.paper.ClientOption;
import io.papermc.paper.connection.PlayerGameConnection;
import java.io.ByteArrayOutputStream;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayDeque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import net.kyori.adventure.text.Component;
import net.minecraft.resources.Identifier;
import org.bukkit.NamespacedKey;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerKickEvent;
import org.bukkit.event.player.PlayerRegisterChannelEvent;
import org.bukkit.event.player.PlayerUnregisterChannelEvent;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.messaging.StandardMessenger;

import static java.lang.foreign.ValueLayout.*;
import static org.mockito.Mockito.*;

/** The StandardMessenger owns listener registrations. Each play connection
 * separately tracks the client subscriptions and outstanding cookie requests. */
final class PlayerChannels {
    private static final int MESSAGE = 0, REQUEST = 1, STORE = 2;
    private static final byte[] EMPTY = new byte[0];
    private final LiveHost host;
    final StandardMessenger messenger = new StandardMessenger();
    final PlayerConnections connections;
    private final org.bukkit.craftbukkit.CraftServerLinks serverLinks =
        new org.bukkit.craftbukkit.CraftServerLinks(net.minecraft.server.ServerLinks.EMPTY);
    private boolean defaultsLoaded;
    private final MethodHandle send, read;
    private static volatile java.lang.ref.WeakReference<PlayerChannels> active;
    private final Map<Integer, LoginCookies> logins = new com.google.common.collect.MapMaker().weakValues().makeMap();
    private final ConcurrentHashMap<Integer, Session> sessions = new ConcurrentHashMap<>();

    PlayerChannels(LiveHost host, SymbolLookup symbols) {
        this.host = host;
        connections = new PlayerConnections(host, symbols);
        send = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_custom_payload"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_INT));
        read = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_client_info"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_INT));
        active = new java.lang.ref.WeakReference<>(this);
    }

    static LoginCookies loginCookies() {
        var owner = active.get();
        try {
            int token = Math.toIntExact((long) owner.read.invokeExact(0, 4, -1));
            return owner.logins.computeIfAbsent(token, owner::newLogin);
        } catch (Throwable failure) {
            throw new IllegalStateException(failure);
        }
    }

    private LoginCookies newLogin(int token) { return new LoginCookies(token); }

    final class LoginCookies {
        private final int token;
        private final Map<String, ArrayDeque<CompletableFuture<byte[]>>> waiting = new HashMap<>();
        private boolean reading;

        LoginCookies(int token) { this.token = token; }

        synchronized CompletableFuture<byte[]> request(NamespacedKey key) {
            if (key == null) throw new IllegalArgumentException("Cookie key cannot be null");
            String name = key.toString();
            if (token < 1 || !send(token, 8, name, EMPTY)) throw new IllegalStateException("Login cookie unavailable");
            var future = new CompletableFuture<byte[]>();
            waiting.computeIfAbsent(name, ignored -> new ArrayDeque<>()).addLast(future);
            if (!reading) {
                reading = true;
                // Keep the word reads on one native thread. A pre-login listener
                // can wait on its future without blocking the packet reader.
                Thread.ofPlatform().daemon().name("login-cookie").start(this::receive);
            }
            return future;
        }

        private void receive() {
            try {
                while (true) {
                    synchronized (this) {
                        if (waiting.isEmpty()) { reading = false; return; }
                    }
                    int length = Math.toIntExact((long) read.invokeExact(token, 3, -1));
                    if (length < 3) throw new IllegalStateException("Login cookie exchange failed");
                    var input = ByteBuffer.allocate(Math.ceilDiv(length, 8) * 8);
                    for (int i = 0; i < length; i += 8) input.putLong((long) read.invokeExact(token, 3, i));
                    input.flip().limit(length);
                    byte[] key = new byte[Short.toUnsignedInt(input.getShort())];
                    input.get(key);
                    String name = new String(key, StandardCharsets.UTF_8);
                    byte[] data = input.get() == 0 ? null : new byte[input.remaining()];
                    if (data != null) input.get(data);
                    CompletableFuture<byte[]> next;
                    synchronized (this) {
                        var queue = waiting.get(name);
                        next = queue.removeFirst();
                        if (queue.isEmpty()) waiting.remove(name);
                    }
                    next.complete(data);
                    if (!send(token, 9, "", EMPTY)) throw new IllegalStateException("Login ended");
                }
            } catch (Throwable failure) {
                var cancelled = new ArrayDeque<CompletableFuture<byte[]>>();
                synchronized (this) {
                    waiting.values().forEach(cancelled::addAll);
                    waiting.clear();
                    reading = false;
                }
                cancelled.forEach(future -> future.completeExceptionally(failure));
            }
        }
    }

    static void broadcast(org.bukkit.World world, Plugin plugin, String channel, byte[] data) {
        StandardMessenger.validatePluginMessage(org.bukkit.Bukkit.getMessenger(), plugin, channel, data);
        broadcast(world.getPlayers(), plugin, channel, data);
    }

    private static void broadcast(Iterable<? extends Player> players, Plugin plugin, String channel, byte[] data) {
        IllegalStateException failed = null;
        for (var player : players) {
            if (!player.isConnected()) continue;
            try {
                player.sendPluginMessage(plugin, channel, data);
            } catch (IllegalStateException failure) {
                if (failed == null) failed = failure;
                else failed.addSuppressed(failure);
            }
        }
        if (failed != null) throw failed;
    }

    static Set<String> listening(org.bukkit.World world) {
        var result = new HashSet<String>();
        for (var player : world.getPlayers()) {
            if (player.isConnected()) result.addAll(player.getListeningPluginChannels());
        }
        return result;
    }

    void bind(org.bukkit.Server server) {
        doReturn(messenger).when(server).getMessenger();
        doReturn(serverLinks).when(server).getServerLinks();
        doAnswer(c -> {
            Plugin plugin = c.getArgument(0);
            String channel = c.getArgument(1);
            byte[] data = c.getArgument(2);
            StandardMessenger.validatePluginMessage(messenger, plugin, channel, data);
            broadcast(host.onlinePlayers(), plugin, channel, data);
            return null;
        }).when(server).sendPluginMessage(nullable(Plugin.class), nullable(String.class), nullable(byte[].class));
        doAnswer(c -> {
            var result = new HashSet<String>();
            for (var player : host.onlinePlayers()) result.addAll(player.getListeningPluginChannels());
            return result;
        }).when(server).getListeningPluginChannels();
    }

    boolean send(int id, int mode, String key, byte[] value) {
        boolean accepted = submit(id, mode, key, value);
        if (!accepted && mode == MESSAGE) {
            throw new IllegalStateException("Cannot deliver plugin message on " + key + " to player " + id);
        }
        return accepted;
    }

    private boolean submit(int id, int mode, String key, byte[] value) {
        var name = key.getBytes(StandardCharsets.UTF_8);
        if (name.length > 32767 * 3) return false;
        var bytes = ByteBuffer.allocate(4 + name.length + value.length + 7);
        bytes.putInt(name.length).put(name).put(value);
        int size = bytes.position();
        try {
            for (int i = 0; i < size; i += 8) {
                int count = Math.min(8, size - i);
                if ((int) send.invokeExact(id, mode, i, bytes.getLong(i), count) != 1) return false;
            }
            return (int) send.invokeExact(id, mode, size, 0L, 0) == 1;
        } catch (Throwable e) {
            throw new IllegalStateException(e);
        }
    }

    void advertise(int id) {
        var channels = messenger.getIncomingChannels();
        if (channels.isEmpty()) return;
        var data = new ByteArrayOutputStream();
        for (String name : channels) {
            data.writeBytes(name.getBytes(StandardCharsets.UTF_8));
            data.write(0);
        }
        send(id, MESSAGE, "minecraft:register", data.toByteArray());
    }

    final class Session {
        volatile ConfiguringPlayer configuring;
        final int id;
        final Set<String> channels = ConcurrentHashMap.newKeySet();
        final Map<String, ArrayDeque<CompletableFuture<byte[]>>> requests = new HashMap<>();
        boolean closed;

        Session(int id) { this.id = id; }

        synchronized CompletableFuture<byte[]> request(NamespacedKey key) {
            if (key == null) throw new IllegalArgumentException("Cookie key cannot be null");
            String name = key.toString();
            if (closed || !send(id, REQUEST, name, EMPTY))
                throw new IllegalStateException("Cannot request a cookie at this time");
            var future = new CompletableFuture<byte[]>();
            requests.computeIfAbsent(name, ignored -> new ArrayDeque<>()).addLast(future);
            return future;
        }

        void store(NamespacedKey key, byte[] value) {
            if (key == null) throw new IllegalArgumentException("Cookie key cannot be null");
            if (value == null) throw new IllegalArgumentException("Cookie value cannot be null");
            if (value.length > 5120) throw new IllegalArgumentException("Cookie value too large, must be smaller than 5120 bytes");
            if (!send(id, STORE, key.toString(), value))
                throw new IllegalStateException("Cannot store a cookie at this time");
        }

        boolean response(String key, byte[] value) {
            CompletableFuture<byte[]> next;
            synchronized (this) {
                var waiting = requests.get(key);
                if (waiting == null) return false;
                next = waiting.removeFirst();
                if (waiting.isEmpty()) requests.remove(key);
            }
            // A completion stage can synchronously request the same key.
            next.complete(value);
            return true;
        }

        void close() {
            if (configuring != null) configuring.finish();
            var outstanding = new ArrayDeque<CompletableFuture<byte[]>>();
            synchronized (this) {
                closed = true;
                requests.values().forEach(outstanding::addAll);
                requests.clear();
                channels.clear();
            }
            for (var request : outstanding) request.cancel(false);
        }
    }

    boolean configure(int id, int action, byte[] bytes, int length) {
        if (action == 234) {
            var session = new Session(id);
            var connection = new ConfiguringPlayer(this, session, ByteBuffer.wrap(bytes, 0, length));
            session.configuring = connection;
            var previous = sessions.put(id, session);
            if (previous != null) previous.close();
            host.manager.callEvent(new io.papermc.paper.event.connection.configuration.PlayerConnectionInitialConfigureEvent(connection));
            return true;
        }
        var session = sessions.get(id);
        if (action == 238) {
            if (session != null && session.configuring != null && sessions.remove(id, session)) session.close();
            return true;
        }
        if (session == null || session.configuring == null) return false;
        var connection = session.configuring;
        if (action == 235) {
            synchronized (serverLinks) {
                if (!defaultsLoaded) {
                    defaultsLoaded = true;
                    var bug = org.bukkit.ServerLinks.Type.REPORT_BUG;
                    if (length > 0 && serverLinks.getLink(bug) == null) {
                        try {
                            serverLinks.addLink(bug, java.net.URI.create(new String(bytes, 0, length, StandardCharsets.UTF_8)));
                        } catch (IllegalArgumentException ignored) {}
                    }
                }
            }
            var links = serverLinks.copy();
            host.manager.callEvent(new org.bukkit.event.player.PlayerLinksSendEvent(connection, links));
            if (!links.getLinks().isEmpty() && connection.isConnected()) connection.sendLinks(links);
            return true;
        }
        return incoming(session, connection, connection, action == 237, bytes, length);
    }

    ConfiguringPlayer configuration(int id) {
        var session = sessions.get(id);
        return session == null ? null : session.configuring;
    }

    void detach(int id) {
        var session = sessions.remove(id);
        if (session != null) session.close();
    }

    void attach(CraftPlayer player, int id) {
        var session = sessions.computeIfAbsent(id, Session::new);
        if (session.configuring != null) {
            session.configuring.finish();
            session.configuring = null;
        }
        doAnswer(c -> {
            send(id, 3, "", ConfiguringPlayer.links(c.getArgument(0)));
            return null;
        }).when(player).sendLinks(nullable(org.bukkit.ServerLinks.class));
        doReturn(session.channels).when(player).channels();
        doAnswer(c -> changeChannel(player, session, c.getArgument(0), true))
            .when(player).addChannel(nullable(String.class));
        doAnswer(c -> changeChannel(player, session, c.getArgument(0), false))
            .when(player).removeChannel(nullable(String.class));
        doAnswer(c -> { advertise(id); return null; }).when(player).sendSupportedChannels();
        doAnswer(c -> Set.copyOf(session.channels)).when(player).getListeningPluginChannels();
        doAnswer(c -> {
            Plugin source = c.getArgument(0);
            String name = c.getArgument(1);
            byte[] value = c.getArgument(2);
            StandardMessenger.validatePluginMessage(messenger, source, name, value);
            if (sessions.get(id) == session && player.isConnected() && session.channels.contains(name)) {
                var channel = Identifier.parse(StandardMessenger.validateAndCorrectChannel(name));
                send(id, MESSAGE, channel.toString(), value);
            }
            return null;
        }).when(player).sendPluginMessage(nullable(Plugin.class), nullable(String.class), nullable(byte[].class));
        doAnswer(c -> session.request(c.getArgument(0))).when(player).retrieveCookie(nullable(NamespacedKey.class));
        doAnswer(c -> {
            session.store(c.getArgument(0), c.getArgument(1));
            return null;
        }).when(player).storeCookie(nullable(NamespacedKey.class), nullable(byte[].class));
        var connection = RustWorld.adapter(PlayerGameConnection.class, (proxy, method, args) -> switch (method.getName()) {
            case "getPlayer" -> player;
            case "sendLinks" -> { player.sendLinks((org.bukkit.ServerLinks) args[0]); yield null; }
            case "sendReportDetails" -> {
                @SuppressWarnings("unchecked") var details = (Map<String, String>) args[0];
                send(id, 4, "", ConfiguringPlayer.details(details));
                yield null;
            }
            case "getAddress" -> player.getSocketAddress();
            case "getClientAddress" -> player.getAddress();
            case "getVirtualHost" -> player.getVirtualHost();
            case "getHAProxyAddress" -> player.getHAProxyAddress();
            case "isConnected" -> player.isConnected();
            case "isTransferred" -> player.isTransferred();
            case "getClientBrandName" -> player.getClientBrandName();
            case "getClientOption" -> player.getClientOption((ClientOption<?>) args[0]);
            case "getListeningPluginChannels" -> player.getListeningPluginChannels();
            case "sendPluginMessage" -> {
                player.sendPluginMessage((Plugin) args[0], (String) args[1], (byte[]) args[2]);
                yield null;
            }
            case "retrieveCookie" -> player.retrieveCookie((NamespacedKey) args[0]);
            case "storeCookie" -> { player.storeCookie((NamespacedKey) args[0], (byte[]) args[1]); yield null; }
            case "transfer" -> { player.transfer((String) args[0], (int) args[1]); yield null; }
            case "disconnect" -> { player.kick((Component) args[0], PlayerKickEvent.Cause.UNKNOWN); yield null; }
            default -> throw new UnsupportedOperationException(method.toString());
        });
        doReturn(connection).when(player).getConnection();
    }

    private boolean changeChannel(CraftPlayer player, Session session, String channel, boolean registering) {
        String name;
        synchronized (session) {
            if (session.closed) return false;
            if (registering) {
                com.google.common.base.Preconditions.checkState(
                    io.papermc.paper.connection.PluginMessageBridgeImpl.DISABLE_CHANNEL_LIMIT
                    || session.channels.size() < io.papermc.paper.connection.PluginMessageBridgeImpl.CHANNEL_LIMIT,
                    "Cannot register channel. Too many channels registered!");
            }
            name = StandardMessenger.validateAndCorrectChannel(channel);
            if (registering) {
                if (!session.channels.add(name)) return false;
            } else if (!session.channels.remove(name)) {
                return false;
            }
        }
        if (registering && PaperExtraEvents.listening(PlayerRegisterChannelEvent.getHandlerList())) {
            host.manager.callEvent(new PlayerRegisterChannelEvent(player, name));
        } else if (!registering && PaperExtraEvents.listening(PlayerUnregisterChannelEvent.getHandlerList())) {
            host.manager.callEvent(new PlayerUnregisterChannelEvent(player, name));
        }
        return true;
    }

    boolean dispatch(Player player, int action, byte[] bytes, int length) {
        var session = sessions.get(player.getEntityId());
        if (session == null || !(player instanceof CraftPlayer craft)) return false;
        return incoming(session, craft, player.getConnection(), action == 225, bytes, length);
    }

    private boolean incoming(Session session, io.papermc.paper.connection.PluginMessageBridgeImpl craft,
                             io.papermc.paper.connection.PlayerCommonConnection connection, boolean cookie,
                             byte[] bytes, int length) {
        var input = ByteBuffer.wrap(bytes, 0, length);
        int size = input.getInt();
        if (size < 1 || size > input.remaining() - 1) return false;
        var key = new String(bytes, 4, size, StandardCharsets.UTF_8);
        input.position(4 + size);
        int present = Byte.toUnsignedInt(input.get());
        if (present > 1 || present == 0 && input.hasRemaining()) return false;
        byte[] data = new byte[input.remaining()];
        input.get(data);
        if (cookie) return data.length <= 5120 && session.response(key, present == 1 ? data : null);
        if (present == 0 || data.length > 32767) return false;
        try {
            boolean register = key.equals("minecraft:register");
            if (register || key.equals("minecraft:unregister")) {
                for (int start = 0, end = 0; end <= data.length; end++) {
                    if (end < data.length && data[end] != 0) continue;
                    if (end > start) {
                        var name = new String(data, start, end - start, StandardCharsets.US_ASCII);
                        if (register) craft.addChannel(name);
                        else craft.removeChannel(name);
                    }
                    start = end + 1;
                }
            } else {
                messenger.dispatchIncomingMessage(connection, key, data);
            }
            return true;
        } catch (RuntimeException invalid) {
            return false;
        }
    }
}
