import com.destroystokyo.paper.profile.CraftPlayerProfile;
import com.mojang.authlib.GameProfile;
import io.netty.buffer.ByteBuf;
import io.netty.channel.Channel;
import io.netty.channel.ChannelFuture;
import io.netty.channel.ChannelHandlerContext;
import io.netty.channel.ChannelInboundHandlerAdapter;
import io.netty.channel.ChannelOutboundHandlerAdapter;
import io.netty.channel.ChannelPromise;
import io.netty.util.ReferenceCountUtil;
import io.papermc.paper.configuration.GlobalConfiguration;
import io.papermc.paper.network.ChannelInitializeListenerHolder;
import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import io.papermc.paper.threadedregions.scheduler.EntityScheduler;
import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemoryLayout;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandles;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Optional;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.logging.Logger;
import net.kyori.adventure.key.Key;
import net.minecraft.SharedConstants;
import net.minecraft.network.Connection;
import net.minecraft.network.HandlerNames;
import net.minecraft.network.VarInt;
import net.minecraft.network.protocol.game.ClientboundLoginPacket;
import net.minecraft.network.protocol.game.ClientboundPlayerPositionPacket;
import net.minecraft.network.protocol.login.ClientboundLoginFinishedPacket;
import net.minecraft.network.protocol.login.LoginProtocols;
import net.minecraft.network.protocol.ping.ClientboundPongResponsePacket;
import net.minecraft.network.protocol.ping.ServerboundPingRequestPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.dedicated.DedicatedServer;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerCommonPacketListenerImpl;
import net.minecraft.server.network.ServerConnectionListener;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.item.ItemStack;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.command.SimpleCommandMap;
import org.bukkit.configuration.file.YamlConfiguration;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.craftbukkit.entity.CraftHumanEntity;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.player.AsyncPlayerPreLoginEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerLoginEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.permissions.PermissionAttachment;
import org.bukkit.plugin.Plugin;

import static java.lang.foreign.ValueLayout.*;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.Mockito.*;

/** Exercises virtual-channel injection and, with a native library argument, a live login. */
public final class PlayerJoinLifecycleProbe {
    private static final int ID = 42;
    private static final String NAME = "0xBit";
    private static final String PERMISSION = "test.perm";
    private static final UUID UUID_0XBIT = UUID.fromString("73df3e62-456b-41a0-8750-c10ade6feb84");
    private static final InetSocketAddress REMOTE = new InetSocketAddress("127.0.0.1", 25564);

    private final PluginLauncher host;
    private final VirtualTraffic traffic;

    private PlayerJoinLifecycleProbe(PluginLauncher host, VirtualTraffic traffic) {
        this.host = host;
        this.traffic = traffic;
    }

    public static void main(String[] args) throws Throwable {
        var stderr = System.err;
        // The Minecraft bootstrap redirects stderr through its logger.
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        CraftRegistry.setMinecraftRegistry(RegistryDump.load().compositeAccess());
        if (args.length > 1) throw new IllegalArgumentException("Expected an optional native library path");
        if (args.length == 1) verifyLiveJoin(Path.of(args[0]).toAbsolutePath());
        else verifyVirtualJoin();
        Bootstrap.realStdoutPrintln("PLAYER_JOIN_LIFECYCLE_PROBE_OK");
    }

    private static void verifyVirtualJoin() throws Throwable {
        var manager = mock(PaperPluginManagerImpl.class);
        var server = mock(CraftServer.class, withSettings().stubOnly());
        doReturn(Logger.getLogger("PlayerJoinLifecycleProbe")).when(server).getLogger();
        doReturn(manager).when(server).getPluginManager();
        doReturn(mock(DedicatedServer.class, withSettings().stubOnly())).when(server).getServer();
        verifySpigot(server);
        Bukkit.setServer(server);

        var perm = CraftHumanEntity.class.getDeclaredField("perm");
        perm.setAccessible(true);
        var fresh = CraftHandles.player(ID, new GameProfile(UUID_0XBIT, NAME));
        var initial = perm.get(fresh);
        check(initial != null && initial.getClass() == PermissibleBase.class, "Fresh CraftPlayer must have a PermissibleBase");
        check(fresh.getHandle().getItemBySlot(null) == ItemStack.EMPTY, "Null equipment slot must be empty");
        check(fresh.getHandle().getMainHandItem() == ItemStack.EMPTY, "Player without inventory must have an empty hand");

        try (var arena = Arena.ofShared()) {
            var world = mock(CraftWorld.class, withSettings().stubOnly());
            var traffic = new VirtualTraffic();
            var host = launcher(server, world, manager, symbols(arena, traffic), arena);
            var profile = new CraftPlayerProfile(UUID_0XBIT, NAME);
            var player = (CraftPlayer) host.commands.admission.loginPlayer(ID, profile, REMOTE,
                InetSocketAddress.createUnresolved("probe.local", 25565), world);
            check(player.getPlayerProfile() == profile, "Login must expose the authenticated profile");
            check(REMOTE.equals(player.getAddress()), "Login must expose the remote address");
            check(player.isConnected() && !player.isOnline(), "Pending login must be connected and outside the roster");
            var handle = player.getHandle();
            check(handle instanceof ServerPlayer, "Login must have a ServerPlayer handle");
            var plugin = mock(Plugin.class);
            doReturn(true).when(plugin).isEnabled();
            var login = new PlayerLoginEvent(player, "probe.local", REMOTE.getAddress(), REMOTE.getAddress());
            var injected = new CompletableFuture<TestLuckPermsPermissible>();
            doAnswer(call -> {
                injected.complete(injectPermissions(call.getArgument(0), plugin));
                return null;
            }).when(manager).callEvent(any(PlayerLoginEvent.class));
            manager.callEvent(login);
            var replacement = injected.join();

            doAnswer(call -> {
                PlayerJoinEvent event = call.getArgument(0);
                check(event.getPlayer() == player, "Join event must reuse the login player");
                check(player.getHandle() == handle, "Join must preserve the ServerPlayer handle");
                check("fr_ca".equals(player.getLocale()), "Join must expose the client language");
                check(Locale.CANADA_FRENCH.equals(player.locale()), "Join must expose the parsed client locale");
                check(player.isOnline(), "Joined player must be online");
                check(player.isConnected(), "Joined player must be connected");
                check(player.isValid(), "Joined player must be valid");
                check(player.isInWorld(), "Joined player must be in world");
                check(player.getType() == EntityType.PLAYER, "Joined player must have type PLAYER");
                check(player.getPersistentDataContainer() != null, "Joined player must have persistent data");
                check(NAME.equals(player.getName()), "Join must preserve the name");
                check(UUID_0XBIT.equals(player.getUniqueId()), "Join must preserve the UUID");
                check(player.getEntityId() == ID, "Join must preserve the entity ID");
                check(player.getPlayer() == player, "getPlayer() must return the joined player");
                check(player.getInventory() != null, "Join must attach the player inventory");
                verifyEmptySpecialEquipment(player);
                for (var slot : List.of(EquipmentSlot.MAINHAND, EquipmentSlot.OFFHAND, EquipmentSlot.HEAD,
                        EquipmentSlot.CHEST, EquipmentSlot.LEGS, EquipmentSlot.FEET, EquipmentSlot.BODY,
                        EquipmentSlot.SADDLE)) {
                    checkEmpty(handle.getItemBySlot(slot), slot.name());
                }
                checkEmpty(handle.getMainHandItem(), "main hand accessor");
                checkEmpty(handle.getOffhandItem(), "offhand accessor");
                check(player.hasPermission(PERMISSION) && replacement.queried, "Permission check must reach the injected permissible");
                check(perm.get(player) == replacement, "Join must preserve the injected permissible instance");
                var channel = reflectedChannel(player);
                check(channel.isOpen() && channel.isActive() && channel.pipeline().get("test_pe_decoder") != null,
                    "Join must see the injected channel through the NMS fields");
                return null;
            }).when(manager).callEvent(any(PlayerJoinEvent.class));

            new PlayerJoinLifecycleProbe(host, traffic).verifyVirtualChannelInjection(server, arena, player);
        }
    }

    private static void verifyLiveJoin(Path library) throws Throwable {
        var originalInput = System.in;
        try (var arena = Arena.ofShared(); var input = new PipedInputStream();
             var console = new PipedOutputStream(input)) {
            System.setIn(input);
            var host = PluginProbe.launcher(arena, library);
            var plugin = mock(Plugin.class);
            doReturn(true).when(plugin).isEnabled();
            doReturn("PlayerJoinLifecycleProbe").when(plugin).getName();
            var listener = new Listener() {};
            var ready = new CompletableFuture<Integer>();
            var preLogin = new CompletableFuture<UUID>();
            var login = new CompletableFuture<Player>();
            var injected = new CompletableFuture<TestLuckPermsPermissible>();
            var joined = new CompletableFuture<Void>();
            try {
                host.manager.registerEvent(ServerLoadEvent.class, listener, EventPriority.NORMAL,
                    (source, event) -> ready.complete(Bukkit.getPort()), plugin);
                host.manager.registerEvent(AsyncPlayerPreLoginEvent.class, listener, EventPriority.LOW,
                    (source, event) -> preLogin.complete(((AsyncPlayerPreLoginEvent) event).getUniqueId()), plugin);
                host.manager.registerEvent(PlayerLoginEvent.class, listener, EventPriority.LOWEST, (source, event) -> {
                    try {
                        var pending = (PlayerLoginEvent) event;
                        check(pending.getPlayer().getUniqueId().equals(preLogin.getNow(null)),
                            "Pre-login must complete first with the same UUID");
                        injected.complete(injectPermissions(pending, plugin));
                        login.complete(pending.getPlayer());
                    } catch (Throwable failure) {
                        joined.completeExceptionally(failure);
                    }
                }, plugin);
                host.manager.registerEvent(PlayerJoinEvent.class, listener, EventPriority.NORMAL,
                    (source, event) -> {
                        try {
                            var player = ((PlayerJoinEvent) event).getPlayer();
                            check(login.getNow(null) == player, "Live join must reuse the login player");
                            check(player.isOnline() && player.isConnected(), "Live joined player must be online");
                            verifyEmptySpecialEquipment(player);
                            check(player.hasPermission(PERMISSION) && injected.getNow(null).queried,
                                "Live join must retain the injected permissible");
                            joined.complete(null);
                        } catch (Throwable failure) {
                            joined.completeExceptionally(failure);
                        }
                    }, plugin);
                var client = CompletableFuture.runAsync(() -> {
                    try (var socket = new Socket()) {
                        var protocol = new LocalClient(socket, ready.get(60, TimeUnit.SECONDS), NAME, null,
                            net.minecraft.server.level.ClientInformation.createDefault(), CraftRegistry.getMinecraftRegistry());
                        protocol.next(ClientboundLoginPacket.class);
                        while (true) {
                            if (protocol.receivePlayPacket() instanceof ClientboundPlayerPositionPacket position) {
                                protocol.accept(position);
                                break;
                            }
                        }
                        joined.get(15, TimeUnit.SECONDS);
                    } catch (Exception failure) {
                        throw new java.util.concurrent.CompletionException(failure);
                    } finally {
                        Bukkit.shutdown();
                    }
                });
                try {
                    host.runSession();
                } finally {
                    ready.completeExceptionally(new IllegalStateException("Live host stopped before server load"));
                }
                client.get(15, TimeUnit.SECONDS);
            } finally {
                HandlerList.unregisterAll(listener);
            }
        } finally {
            System.setIn(originalInput);
        }
    }

    @SuppressWarnings("unchecked")
    private static TestLuckPermsPermissible injectPermissions(PlayerLoginEvent event, Plugin plugin) throws Exception {
        var player = (CraftPlayer) event.getPlayer();
        var perm = CraftHumanEntity.class.getDeclaredField("perm");
        perm.setAccessible(true);
        var original = (PermissibleBase) perm.get(player);
        check(original != null && original.getClass() == PermissibleBase.class, "Login must expose a vanilla permissible");
        var attachment = player.addAttachment(plugin, "test.attachment", true);
        check(attachment.getPermissible() == player && player.hasPermission("test.attachment"),
            "The original attachment must be owned by the login player");
        var attachments = PermissibleBase.class.getDeclaredField("attachments");
        attachments.setAccessible(true);
        var originalAttachments = (List<PermissionAttachment>) attachments.get(original);
        var injected = new TestLuckPermsPermissible(player);
        ((List<PermissionAttachment>) attachments.get(injected)).addAll(originalAttachments);
        originalAttachments.clear();
        original.clearPermissions();
        perm.set(player, injected);
        injected.recalculatePermissions();
        check(perm.get(player) == injected && player.hasPermission(PERMISSION) && player.hasPermission("test.attachment"),
            "Reflective injection must retain the replacement and transfer the attachment");
        return injected;
    }

    private static Channel reflectedChannel(CraftPlayer player) throws ReflectiveOperationException {
        var playerConnection = ServerPlayer.class.getDeclaredField("connection");
        var listenerConnection = ServerCommonPacketListenerImpl.class.getDeclaredField("connection");
        var connectionChannel = Connection.class.getDeclaredField("channel");
        playerConnection.setAccessible(true);
        listenerConnection.setAccessible(true);
        connectionChannel.setAccessible(true);
        return (Channel) connectionChannel.get(listenerConnection.get(playerConnection.get(player.getHandle())));
    }

    private static void verifyEmptySpecialEquipment(Player player) {
        for (var slot : List.of(org.bukkit.inventory.EquipmentSlot.BODY, org.bukkit.inventory.EquipmentSlot.SADDLE)) {
            var inventory = player.getInventory().getItem(slot);
            var equipment = player.getEquipment().getItem(slot);
            check(inventory != null && inventory.getType() == Material.AIR, "Empty inventory " + slot + " must be AIR");
            check(equipment != null && equipment.getType() == Material.AIR, "Empty equipment " + slot + " must be AIR");
        }
    }

    @SuppressWarnings({"deprecation", "removal"})
    private static void verifySpigot(CraftServer server) throws Exception {
        var root = Files.createTempDirectory("rustolia-spigot-probe");
        var file = root.resolve("spigot.yml");
        try {
            Files.writeString(file, "settings:\n  bungeecord: true\n");
            doReturn(root.toFile()).when(server).getWorldContainer();
            PluginProbe.bindSpigot(server);
            var spigot = server.spigot();
            check(spigot != null, "CraftServer.spigot() must return a Server.Spigot");
            check(spigot.getConfig() instanceof YamlConfiguration && spigot.getConfig() == spigot.getSpigotConfig(),
                "Legacy Spigot config must expose the Spigot YAML");
            check(spigot.getConfig().getBoolean("settings.bungeecord"), "Spigot YAML must load from the server root");
            check(spigot.getBukkitConfig() instanceof YamlConfiguration, "Bukkit YAML must be available");
            check(spigot.getPaperConfig() instanceof YamlConfiguration, "Paper YAML must be available");
        } finally {
            Files.deleteIfExists(file);
            Files.deleteIfExists(root);
        }
    }

    private void verifyVirtualChannelInjection(CraftServer server, Arena arena, CraftPlayer player)
            throws Throwable {
        var configuration = new GlobalConfiguration();
        configuration.misc = configuration.new Misc();
        configuration.packetLimiter = configuration.new PacketLimiter();
        configuration.spamLimiter = configuration.new SpamLimiter();
        var setter = GlobalConfiguration.class.getDeclaredMethod("set", GlobalConfiguration.class);
        setter.setAccessible(true);
        setter.invoke(null, configuration);

        try (var virtualChannels = new VirtualChannelManager(server, host.symbols, arena)) {
            var listener = server.getServer().getConnection();
            var channels = ServerConnectionListener.class.getDeclaredField("channels");
            channels.setAccessible(true);
            var serverChannel = ((ChannelFuture) ((List<?>) channels.get(listener)).getLast()).channel();

            virtualChannels.attach(player, REMOTE);
            var plainChannel = (VirtualPlayerChannel) player.getHandle().connection.connection.channel;
            try {
                check(plainChannel.parent() == serverChannel && plainChannel.isActive(), "Virtual channel must be attached");
                check(!plainChannel.isIntercepting(),
                    "Plain virtual channel must have interception disabled, pipeline " + plainChannel.pipeline().names());
            } finally {
                detach(virtualChannels, player, plainChannel);
            }

            var packetEvents = new PacketEventsProbe();
            serverChannel.pipeline().addLast("test_pe_server_handler", packetEvents);
            traffic.packets.set(0);
            traffic.callbacks.clear();
            var callback = Key.key("rustolia", "channel_probe");
            var initialized = new CompletableFuture<Channel>();
            ChannelInitializeListenerHolder.addListener(callback, accepted -> {
                try {
                    check(accepted == reflectedChannel(player), "Paper initializer must see the same player channel");
                    check(accepted.eventLoop().inEventLoop() && accepted.isRegistered() && accepted.isActive()
                        && accepted.isOpen(), "Paper initializer must run on the active child event loop");
                    var pipeline = accepted.pipeline();
                    check(pipeline.get(HandlerNames.PACKET_HANDLER) == player.getHandle().connection.connection
                        && pipeline.get(HandlerNames.DECODER) != null && pipeline.get(HandlerNames.OUTBOUND_CONFIG) != null,
                        "Paper initializer must see the connection and handshake codecs");
                    check(pipeline.get(HandlerNames.COMPRESS) == null && pipeline.get(HandlerNames.DECOMPRESS) == null,
                        "Handshake must start without compression");
                    initialized.complete(accepted);
                } catch (Throwable failure) {
                    initialized.completeExceptionally(failure);
                }
            });
            setField(PluginLauncher.class, host, "virtualChannels", virtualChannels);
            try {
                host.onPlayer(NAME, UUID_0XBIT, ID, 0, 0, LiveHost.Lifecycle.JOIN);
                verify(host.manager).callEvent(any(PlayerJoinEvent.class));
            } finally {
                ChannelInitializeListenerHolder.removeListener(callback);
            }
            var channel = (VirtualPlayerChannel) reflectedChannel(player);
            try {
                check(initialized.getNow(null) == channel && channel.parent() == serverChannel,
                    "Accept hook, Paper initializer and joined player must agree on the channel");
                check(channel.localAddress() instanceof InetSocketAddress && REMOTE.equals(channel.remoteAddress()),
                    "Virtual addresses must have the same socket types as Paper");
                check(packetEvents.profile != null && packetEvents.profile.id().equals(UUID_0XBIT)
                    && packetEvents.profile.name().equals(NAME), "Login replay must send the admitted profile");
                check(channel.pipeline().get(HandlerNames.ENCODER) != null
                    && channel.pipeline().get(HandlerNames.DECODER) != null, "Join must expose the play codecs");
                check(channel.pipeline().get("test_pe_decoder") != null && channel.pipeline().get("test_pe_encoder") != null,
                    "PacketEvents-style channelRegistered must install both handlers");
                check(packetEvents.inbound.equals(List.of(0x00, 0x03, 0x03)),
                    "Unexpected synthetic inbound packet IDs " + packetEvents.inbound);
                check(packetEvents.outbound.equals(List.of(0x02, 0x03)),
                    "Unexpected synthetic outbound packet IDs " + packetEvents.outbound);
                check(traffic.packets.get() == 0, "Synthetic outbound packets reached the native send hook");
                check(channel.isIntercepting() && !traffic.callbacks.isEmpty() && traffic.callbacks.getLast() != 0,
                    "Injected virtual channel must register a non-NULL native interceptor");
                verifyInterceptResults(arena, packetEvents);
                packetEvents.action = PacketAction.PASS;
                verifyDecodedInterception(arena, channel, packetEvents);
                channel.writeAndFlush(channel.alloc().buffer(3).writeBytes(new byte[] {0x01, 0x23, 0x45}))
                    .syncUninterruptibly();
                check(traffic.packets.get() == 1 && Arrays.equals(traffic.sent, new byte[] {0x01, 0x23, 0x45}),
                    "Virtual send must pass the complete frame to the native hook");
            } finally {
                detach(virtualChannels, player, channel);
            }
            check(traffic.callbacks.getLast() == 0, "Detach must clear the native interceptor");
        }
    }

    private void verifyDecodedInterception(Arena arena, VirtualPlayerChannel channel, PacketEventsProbe raw)
            throws Throwable {
        var seen = new CopyOnWriteArrayList<Long>();
        channel.eventLoop().submit(() -> {
            var pipeline = channel.pipeline();
            pipeline.addBefore(HandlerNames.PACKET_HANDLER, "test_decoded_in", new ChannelInboundHandlerAdapter() {
                @Override public void channelRead(ChannelHandlerContext ctx, Object message) {
                    if (!(message instanceof ServerboundPingRequestPacket ping)) {
                        ctx.fireChannelRead(message);
                        return;
                    }
                    seen.add(ping.getTime());
                    if (ping.getTime() == 2) {
                        ctx.executor().execute(() -> ctx.fireChannelRead(new ServerboundPingRequestPacket(42)));
                    } else if (ping.getTime() != 3) {
                        ctx.fireChannelRead(message);
                    }
                }
            });
            pipeline.addAfter(HandlerNames.ENCODER, "test_decoded_out", new ChannelOutboundHandlerAdapter() {
                @Override public void write(ChannelHandlerContext ctx, Object message, ChannelPromise promise) {
                    if (!(message instanceof ClientboundPongResponsePacket pong)) {
                        ctx.write(message, promise);
                        return;
                    }
                    seen.add(pong.time());
                    if (pong.time() == 2) {
                        ctx.executor().execute(() -> ctx.writeAndFlush(new ClientboundPongResponsePacket(42), promise));
                    } else if (pong.time() == 3) {
                        promise.trySuccess();
                    } else {
                        ctx.write(message, promise);
                    }
                }
            });
        }).syncUninterruptibly();
        var signature = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, JAVA_INT);
        var callback = MemorySegment.ofAddress(traffic.callbacks.getLast());
        var intercept = Linker.nativeLinker().downcallHandle(callback, signature);
        for (int outbound = 0; outbound <= 1; outbound++) {
            int id = outbound == 0 ? 38 : 63;
            int rewrites = traffic.rewrites.get();
            var wire = outbound == 0 ? raw.inbound : raw.outbound;
            int before = wire.size();
            for (int stamp = 1; stamp <= 3; stamp++) {
                var bytes = ByteBuffer.allocate(8).putLong(stamp).array();
                var payload = arena.allocateFrom(JAVA_BYTE, bytes);
                int result = (int) intercept.invokeExact(ID, outbound, id, payload, bytes.length);
                check(result == (stamp == 1 ? -1 : stamp == 2 ? 1 : 0), "Decoded interception failed");
            }
            check(traffic.rewrites.get() == rewrites + 1 && Arrays.equals(traffic.rewritten,
                ByteBuffer.allocate(9).put((byte) id).putLong(42).array()), "Decoded edit did not reach Rust");
            check(wire.size() == before + (outbound == 0 ? 3 : 2) && wire.getLast() == id,
                "Wire handler ran on the wrong side of the codec");
        }
        check(seen.equals(List.of(1L, 2L, 3L, 1L, 2L, 3L)), "Unexpected decoded packet order " + seen);
        check(traffic.packets.get() == 0, "Interception sent a duplicate packet");
    }

    private void verifyInterceptResults(Arena arena, PacketEventsProbe packetEvents) throws Throwable {
        var signature = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, JAVA_INT);
        var callback = MemorySegment.ofAddress(traffic.callbacks.getLast());
        var intercept = Linker.nativeLinker().downcallHandle(callback, signature);
        var payload = arena.allocateFrom(JAVA_BYTE, (byte) 0x12, (byte) 0x34);
        for (int outbound = 0; outbound <= 1; outbound++) {
            int rewrites = traffic.rewrites.get();
            packetEvents.action = PacketAction.PASS;
            int result = (int) intercept.invokeExact(ID, outbound, 0x81, payload, 2);
            check(result == -1 && traffic.rewrites.get() == rewrites,
                "Unchanged frame must pass without a rewrite, outbound=" + outbound);
            packetEvents.action = PacketAction.MODIFY;
            result = (int) intercept.invokeExact(ID, outbound, 0x81, payload, 2);
            check(result == 1 && traffic.rewrites.get() == rewrites + 1,
                "Modified frame must call rewrite once, outbound=" + outbound);
            check(Arrays.equals(traffic.rewritten, new byte[] {(byte) 0x81, 0x01, 0x12, 0x56}),
                "Rewrite must receive the packet ID and modified payload");
            packetEvents.action = PacketAction.DROP;
            result = (int) intercept.invokeExact(ID, outbound, 0x81, payload, 2);
            check(result == 0 && traffic.rewrites.get() == rewrites + 1,
                "Dropped frame must return zero without rewriting, outbound=" + outbound);
        }
    }

    private static void detach(VirtualChannelManager virtualChannels, CraftPlayer player, VirtualPlayerChannel channel) {
        virtualChannels.detach(player);
        channel.eventLoop().submit(() -> {}).syncUninterruptibly();
        check(!channel.isOpen(), "Detach must close the virtual channel");
    }

    private static void checkEmpty(ItemStack stack, String slot) {
        check(stack != null && stack.isEmpty(), "Joined player's " + slot + " must return an empty NMS item stack");
    }

    private enum PacketAction { PASS, MODIFY, DROP }

    private static final class PacketEventsProbe extends ChannelInboundHandlerAdapter {
        final List<Integer> inbound = new CopyOnWriteArrayList<>();
        final List<Integer> outbound = new CopyOnWriteArrayList<>();
        volatile PacketAction action = PacketAction.PASS;
        GameProfile profile;

        private boolean forward(Object message, List<Integer> seen) {
            if (!(message instanceof ByteBuf bytes)) return true;
            seen.add(VarInt.read(bytes.duplicate()));
            return switch (action) {
                case PASS -> true;
                case MODIFY -> {
                    bytes.setByte(bytes.writerIndex() - 1, 0x56);
                    yield true;
                }
                case DROP -> {
                    ReferenceCountUtil.release(bytes);
                    yield false;
                }
            };
        }

        @Override public void channelRead(ChannelHandlerContext ctx, Object message) {
            if (message instanceof Channel child) {
                child.pipeline().addLast(new ChannelInboundHandlerAdapter() {
                    @Override public void channelRegistered(ChannelHandlerContext ctx) {
                        var pipeline = ctx.pipeline();
                        check(pipeline.get(HandlerNames.SPLITTER) != null && pipeline.get(HandlerNames.PREPENDER) != null
                            && pipeline.get(HandlerNames.TIMEOUT) != null && pipeline.get(HandlerNames.PACKET_HANDLER) instanceof Connection,
                            "Registration must expose the Paper pipeline anchors");
                        var decoder = HandlerNames.DECODER;
                        var encoder = pipeline.get(HandlerNames.OUTBOUND_CONFIG) != null
                            ? HandlerNames.OUTBOUND_CONFIG : HandlerNames.ENCODER;
                        pipeline.addBefore(decoder, "test_pe_decoder", new ChannelInboundHandlerAdapter() {
                            @Override public void channelRead(ChannelHandlerContext ctx, Object message) {
                                if (forward(message, inbound)) ctx.fireChannelRead(message);
                            }
                        });
                        pipeline.addBefore(encoder, "test_pe_encoder", new ChannelOutboundHandlerAdapter() {
                            @Override public void write(ChannelHandlerContext ctx, Object message, ChannelPromise promise) {
                                if (message instanceof ByteBuf bytes && outbound.isEmpty()) {
                                    profile = ((ClientboundLoginFinishedPacket) LoginProtocols.CLIENTBOUND.codec()
                                        .decode(bytes.duplicate())).gameProfile();
                                }
                                if (forward(message, outbound)) ctx.write(message, promise);
                                else promise.trySuccess();
                            }
                        });
                        pipeline.remove(this);
                        ctx.fireChannelRegistered();
                    }
                });
            }
            ctx.fireChannelRead(message);
        }
    }

    private static PluginLauncher launcher(CraftServer server, CraftWorld world,
            PaperPluginManagerImpl manager, SymbolLookup symbols, Arena arena) throws ReflectiveOperationException {
        // Run the real join callback without constructing LiveHost's Rust session.
        var host = mock(PluginLauncher.class);
        var scheduler = mock(RustScheduler.class, withSettings().stubOnly());
        doReturn(ID).when(scheduler).findEntity(UUID_0XBIT);
        doReturn(mock(EntityScheduler.class, withSettings().stubOnly())).when(scheduler).entity(ID);
        var worlds = mock(MountedWorlds.class, withSettings().stubOnly());
        doReturn(world).when(worlds).player(ID);
        setField(MountedWorlds.class, worlds, "distances", new ViewDistances(symbols));
        setField(LiveHost.class, host, "manager", manager);
        setField(LiveHost.class, host, "symbols", symbols);
        setField(LiveHost.class, host, "api", mock(RustApiBridge.class, withSettings().stubOnly()));
        setField(LiveHost.class, host, "scheduler", scheduler);
        setField(LiveHost.class, host, "worlds", worlds);
        var commands = new CommandBridge(host, new SimpleCommandMap(server, new HashMap<>()), symbols, arena);
        setField(LiveHost.class, host, "commands", commands);
        setField(PluginLauncher.class, host, "actors", new ConcurrentHashMap<>());
        setField(PluginLauncher.class, host, "roster", new CopyOnWriteArrayList<>());
        setField(PluginLauncher.class, host, "ready", true);
        setField(PluginLauncher.class, host, "visibility", new PlayerVisibility(host, symbols));
        setField(PluginLauncher.class, host, "connections", commands.channels.connections);
        setField(PluginLauncher.class, host, "feedback", new PlayerFeedback(host, symbols));
        setField(PluginLauncher.class, host, "statistics", new PlayerStatistics(host, symbols));
        setField(PluginLauncher.class, host, "warnings", new PlayerWarnings(host, symbols));
        setField(PluginLauncher.class, host, "teleports", new PlayerTeleports(host, symbols, arena));
        doCallRealMethod().when(host).onPlayer(NAME, UUID_0XBIT, ID, 0, 0, LiveHost.Lifecycle.JOIN);
        doCallRealMethod().when(host).notifyPlayer(any(CraftPlayer.class), eq(LiveHost.Lifecycle.JOIN));
        return host;
    }

    private static void setField(Class<?> owner, Object target, String name, Object value)
            throws ReflectiveOperationException {
        var field = owner.getDeclaredField(name);
        field.setAccessible(true);
        field.set(target, value);
    }

    private static SymbolLookup symbols(Arena arena, VirtualTraffic traffic) throws ReflectiveOperationException {
        var statusLayout = MemoryLayout.structLayout(JAVA_FLOAT, JAVA_INT, JAVA_FLOAT, JAVA_FLOAT,
            JAVA_FLOAT, JAVA_FLOAT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_FLOAT, JAVA_INT);
        var status = arena.allocate(statusLayout);
        status.set(JAVA_FLOAT, 0, 20F);
        status.set(JAVA_FLOAT, 44, 20F);
        var linker = Linker.nativeLinker();
        var lookup = MethodHandles.lookup();
        var clientType = FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_INT);
        var statusType = FunctionDescriptor.of(statusLayout, JAVA_INT);
        var operatorType = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_LONG, JAVA_INT);
        var inventoryType = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT);
        var inventoryWordType = FunctionDescriptor.of(JAVA_LONG, JAVA_INT);
        var packetType = FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS, JAVA_INT);
        var interceptType = FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS);
        var rewriteType = FunctionDescriptor.of(JAVA_INT, ADDRESS, JAVA_INT);
        var stubs = Map.of(
            "rustolia_live_client_info", linker.upcallStub(
                lookup.findStatic(PlayerJoinLifecycleProbe.class, "clientInfo", clientType.toMethodType()), clientType, arena),
            "rustolia_live_player_status", linker.upcallStub(
                MethodHandles.dropArguments(MethodHandles.constant(MemorySegment.class, status), 0, int.class),
                statusType, arena),
            "rustolia_live_operator", linker.upcallStub(
                MethodHandles.dropArguments(MethodHandles.constant(int.class, 0), 0, int.class, long.class, long.class, int.class),
                operatorType, arena),
            "rustolia_live_inventory", linker.upcallStub(
                lookup.findStatic(PlayerJoinLifecycleProbe.class, "emptyInventory", inventoryType.toMethodType()),
                inventoryType, arena),
            "rustolia_live_inventory_word", linker.upcallStub(
                MethodHandles.dropArguments(MethodHandles.constant(long.class, 0L), 0, int.class), inventoryWordType, arena),
            "rustolia_live_virtual_packet", linker.upcallStub(
                lookup.findVirtual(VirtualTraffic.class, "packet", packetType.toMethodType()).bindTo(traffic), packetType, arena),
            "rustolia_live_virtual_intercept", linker.upcallStub(
                lookup.findVirtual(VirtualTraffic.class, "intercept", interceptType.toMethodType()).bindTo(traffic),
                interceptType, arena),
            "rustolia_live_virtual_rewrite", linker.upcallStub(
                lookup.findVirtual(VirtualTraffic.class, "rewrite", rewriteType.toMethodType()).bindTo(traffic),
                rewriteType, arena)
        );
        // The other adapters can bind handles during construction. The closed
        // scope makes accidental invocation fail before entering native code.
        MemorySegment unavailable;
        try (var closed = Arena.ofConfined()) {
            unavailable = closed.allocate(1);
        }
        return name -> Optional.of(stubs.getOrDefault(name, unavailable));
    }

    private static int emptyInventory(int id, int start, int count) {
        // Each empty stack encodes as a single zero byte.
        return id == ID ? count : -1;
    }

    private static final class VirtualTraffic {
        final AtomicInteger packets = new AtomicInteger();
        final AtomicInteger rewrites = new AtomicInteger();
        final List<Long> callbacks = new CopyOnWriteArrayList<>();
        byte[] sent;
        byte[] rewritten;

        int packet(int id, MemorySegment data, int length) {
            sent = data.reinterpret(length).toArray(JAVA_BYTE);
            packets.incrementAndGet();
            return 1;
        }

        int intercept(int id, MemorySegment callback) {
            if (id != ID) return 0;
            callbacks.add(callback.address());
            return 1;
        }

        int rewrite(MemorySegment data, int length) {
            rewritten = data.reinterpret(length).toArray(JAVA_BYTE);
            rewrites.incrementAndGet();
            return 1;
        }
    }

    private static long clientInfo(int id, int mode, int offset) {
        if (id != ID || mode != 0) return -1;
        var data = ByteBuffer.allocate(64);
        data.put((byte) 4).put(REMOTE.getAddress().getAddress()).putShort((short) REMOTE.getPort());
        data.putShort((short) 25565).putInt(0).putInt(0).putInt(8);
        data.put(new byte[] {0, 0, 1, 0, 1, 0, 1, 0}); // flags, chat, colors, skin, hand, filtering, listings, particles
        putText(data, "fr_ca");
        putText(data, "probe.local");
        return offset == -1 ? data.position() : data.getLong(offset);
    }

    private static void putText(ByteBuffer data, String value) {
        var bytes = value.getBytes(StandardCharsets.UTF_8);
        data.putShort((short) bytes.length).put(bytes);
    }

    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }

    private static final class TestLuckPermsPermissible extends PermissibleBase {
        private boolean queried;

        TestLuckPermsPermissible(CraftPlayer player) {
            super(player);
        }

        @Override public boolean hasPermission(String permission) {
            if (!PERMISSION.equals(permission)) return super.hasPermission(permission);
            queried = true;
            return true;
        }
    }
}
