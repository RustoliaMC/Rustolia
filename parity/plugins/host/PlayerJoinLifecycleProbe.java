import com.destroystokyo.paper.profile.CraftPlayerProfile;
import com.mojang.authlib.GameProfile;
import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import io.papermc.paper.threadedregions.scheduler.EntityScheduler;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemoryLayout;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandles;
import java.net.InetSocketAddress;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Locale;
import java.util.Map;
import java.util.Optional;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.logging.Logger;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.dedicated.DedicatedServer;
import net.minecraft.server.level.ServerPlayer;
import org.bukkit.Bukkit;
import org.bukkit.command.SimpleCommandMap;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.craftbukkit.entity.CraftHumanEntity;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.entity.EntityType;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.permissions.PermissibleBase;

import static java.lang.foreign.ValueLayout.*;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.Mockito.*;

/** Exercises the Java login-to-join path with no Rust library loaded. */
public final class PlayerJoinLifecycleProbe {
    private static final int ID = 42;
    private static final String NAME = "0xBit";
    private static final String PERMISSION = "test.perm";
    private static final UUID UUID_0XBIT = UUID.fromString("73df3e62-456b-41a0-8750-c10ade6feb84");
    private static final InetSocketAddress REMOTE = new InetSocketAddress("127.0.0.1", 25564);

    private PlayerJoinLifecycleProbe() {}

    public static void main(String[] args) throws Throwable {
        var stderr = System.err;
        // The Minecraft bootstrap redirects stderr through its logger.
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        CraftRegistry.setMinecraftRegistry(RegistryDump.load().compositeAccess());
        var manager = mock(PaperPluginManagerImpl.class);
        var server = mock(CraftServer.class, withSettings().stubOnly());
        doReturn(Logger.getLogger("PlayerJoinLifecycleProbe")).when(server).getLogger();
        doReturn(manager).when(server).getPluginManager();
        doReturn(mock(DedicatedServer.class, withSettings().stubOnly())).when(server).getServer();
        Bukkit.setServer(server);

        var perm = CraftHumanEntity.class.getDeclaredField("perm");
        perm.setAccessible(true);
        var fresh = CraftHandles.player(ID, new GameProfile(UUID_0XBIT, NAME));
        var initial = perm.get(fresh);
        check(initial != null && initial.getClass() == PermissibleBase.class, "Fresh CraftPlayer must have a PermissibleBase");

        try (var arena = Arena.ofConfined()) {
            var world = mock(CraftWorld.class, withSettings().stubOnly());
            var host = launcher(server, world, manager, arena);
            var profile = new CraftPlayerProfile(UUID_0XBIT, NAME);
            var player = (CraftPlayer) host.commands.admission.loginPlayer(ID, profile, REMOTE,
                InetSocketAddress.createUnresolved("probe.local", 25565), world);
            check(player.getPlayerProfile() == profile, "Login must expose the authenticated profile");
            check(REMOTE.equals(player.getAddress()), "Login must expose the remote address");
            check(player.isConnected() && !player.isOnline(), "Pending login must be connected and outside the roster");
            var handle = player.getHandle();
            check(handle instanceof ServerPlayer, "Login must have a ServerPlayer handle");
            var injected = new TestLuckPermsPermissible(player);
            perm.set(player, injected);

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
                check(player.hasPermission(PERMISSION) && injected.queried, "Permission check must reach the injected permissible");
                check(perm.get(player) == injected, "Join must preserve the injected permissible instance");
                return null;
            }).when(manager).callEvent(any(PlayerJoinEvent.class));

            host.onPlayer(NAME, UUID_0XBIT, ID, 0, 0, LiveHost.Lifecycle.JOIN);
            verify(manager).callEvent(any(PlayerJoinEvent.class));
        }
        Bootstrap.realStdoutPrintln("PLAYER_JOIN_LIFECYCLE_PROBE_OK");
    }

    private static PluginLauncher launcher(CraftServer server, CraftWorld world,
            PaperPluginManagerImpl manager, Arena arena) throws ReflectiveOperationException {
        // Run the real join callback without constructing LiveHost's Rust session.
        var host = mock(PluginLauncher.class);
        var symbols = symbols(arena);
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
        setField(PluginLauncher.class, host, "virtualChannels", mock(VirtualChannelManager.class, withSettings().stubOnly()));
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

    private static SymbolLookup symbols(Arena arena) throws ReflectiveOperationException {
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
        var stubs = Map.of(
            "rustolia_live_client_info", linker.upcallStub(
                lookup.findStatic(PlayerJoinLifecycleProbe.class, "clientInfo", clientType.toMethodType()), clientType, arena),
            "rustolia_live_player_status", linker.upcallStub(
                MethodHandles.dropArguments(MethodHandles.constant(MemorySegment.class, status), 0, int.class),
                statusType, arena),
            "rustolia_live_operator", linker.upcallStub(
                MethodHandles.dropArguments(MethodHandles.constant(int.class, 0), 0, int.class, long.class, long.class, int.class),
                operatorType, arena)
        );
        // The other adapters can bind handles during construction. The closed
        // scope makes accidental invocation fail before entering native code.
        MemorySegment unavailable;
        try (var closed = Arena.ofConfined()) {
            unavailable = closed.allocate(1);
        }
        return name -> Optional.of(stubs.getOrDefault(name, unavailable));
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
            queried = PERMISSION.equals(permission);
            return queried;
        }
    }
}
