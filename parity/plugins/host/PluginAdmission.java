import com.destroystokyo.paper.profile.CraftPlayerProfile;
import com.google.common.base.Preconditions;
import com.google.common.collect.MapMaker;
import com.google.common.net.InetAddresses;
import io.papermc.paper.ban.BanListType;
import io.papermc.paper.persistence.PaperPersistentDataContainerView;
import io.papermc.paper.persistence.PersistentDataContainerView;
import java.io.IOException;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.invoke.MethodHandle;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.nio.file.attribute.BasicFileAttributes;
import java.nio.file.attribute.FileTime;
import java.time.Duration;
import java.time.Instant;
import java.util.Date;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Locale;
import java.util.Optional;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.Set;
import java.util.UUID;
import net.minecraft.core.UUIDUtil;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.Tag;
import net.minecraft.server.MinecraftServer;
import net.minecraft.stats.ServerStatsCounter;
import net.minecraft.util.FileUtil;
import net.minecraft.util.datafix.DataFixers;
import org.bukkit.BanEntry;
import org.bukkit.BanList;
import org.bukkit.OfflinePlayer;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Server;
import org.bukkit.Statistic;
import org.bukkit.ban.IpBanList;
import org.bukkit.ban.ProfileBanList;
import org.bukkit.craftbukkit.CraftStatistic;
import org.bukkit.craftbukkit.persistence.CraftPersistentDataTypeRegistry;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;

import static java.lang.foreign.ValueLayout.JAVA_INT;
import static java.lang.foreign.ValueLayout.JAVA_LONG;
import static org.mockito.Mockito.*;

/** Bukkit views over the login server's admission lists. */
@SuppressWarnings("deprecation")
final class PluginAdmission {
    private static final String DEFAULT_SOURCE = "(Unknown)";
    private static final long FOREVER_DATE = Instant.parse("1899-12-31T04:00:00Z").toEpochMilli();
    private static final List<String> PLAYER_DATA_FOLDERS = List.of("playerdata", "players/data");
    private static final CraftPersistentDataTypeRegistry PERSISTENT_TYPES = new CraftPersistentDataTypeRegistry();
    private final LiveHost host;
    private final MethodHandle operator;
    private final java.util.concurrent.ConcurrentHashMap<Integer, org.bukkit.craftbukkit.entity.CraftPlayer> loginPlayers =
        new java.util.concurrent.ConcurrentHashMap<>();
    private final Map<Player, Boolean> boundPlayers = new MapMaker().weakKeys().makeMap();
    private final Path playerWorld;
    private final Map<String, Identity> cachedNames = new ConcurrentHashMap<>();
    private final Map<UUID, Long> firstJoins = new ConcurrentHashMap<>();
    private final Map<UUID, Long> lastSeen = new ConcurrentHashMap<>();

    PluginAdmission(LiveHost host) {
        this.host = host;
        playerWorld = playerWorld();
        operator = Linker.nativeLinker().downcallHandle(host.symbols.findOrThrow("rustolia_live_operator"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_LONG, JAVA_INT));
    }

    static Path playerWorld() {
        String root = System.getenv("RUSTOLIA_PLUGIN_SERVER_ROOT");
        if (root == null) {
            String save = System.getenv("RUSTOLIA_PLUGIN_SAVE");
            return save == null ? null : Path.of(save);
        }
        var directory = Path.of(root);
        String level = System.getenv("RUSTOLIA_PLUGIN_LEVEL_NAME");
        if (level == null) {
            level = PluginProbe.serverProperties(directory).getProperty("level-name", "world");
        }
        return directory.resolve(level);
    }

    private BasicFileAttributes savedAttributes(UUID uuid) {
        if (playerWorld == null) return null;
        String file = uuid + ".dat";
        for (String folder : PLAYER_DATA_FOLDERS) {
            try {
                var attributes = Files.readAttributes(playerWorld.resolve(folder).resolve(file),
                    BasicFileAttributes.class);
                if (attributes.isRegularFile()) return attributes;
            } catch (IOException ignored) {
                // A save may be absent or replaced concurrently.
            }
        }
        return null;
    }

    private FileTime savedLastPlayed(UUID uuid) {
        var saved = savedAttributes(uuid);
        return saved == null ? null : saved.lastModifiedTime();
    }

    private long lastPlayed(UUID id, boolean online) {
        if (online) return System.currentTimeMillis();
        var saved = savedLastPlayed(id);
        return saved == null ? 0L : saved.toMillis();
    }

    static void bindProfiles(Server server) {
        doCallRealMethod().when(server).createProfile(nullable(UUID.class));
        doCallRealMethod().when(server).createProfile(nullable(String.class));
        doCallRealMethod().when(server).createProfile(nullable(UUID.class), nullable(String.class));
        doCallRealMethod().when(server).createProfileExact(nullable(UUID.class), nullable(String.class));
        doCallRealMethod().when(server).createPlayerProfile(nullable(UUID.class));
        doCallRealMethod().when(server).createPlayerProfile(nullable(String.class));
        doCallRealMethod().when(server).createPlayerProfile(nullable(UUID.class), nullable(String.class));
    }

    private net.minecraft.nbt.CompoundTag savedData(UUID uuid) {
        if (playerWorld != null) {
            for (String folder : PLAYER_DATA_FOLDERS) {
                var path = playerWorld.resolve(folder).resolve(uuid + ".dat");
                try {
                    return net.minecraft.nbt.NbtIo.readCompressed(path, net.minecraft.nbt.NbtAccounter.create(16L * 1024 * 1024));
                } catch (IOException ignored) {
                    // A save may be absent or replaced concurrently.
                }
            }
        }
        return new net.minecraft.nbt.CompoundTag();
    }

    String lastKnownName(UUID id) {
        return savedData(id).getCompoundOrEmpty("bukkit").getStringOr("lastKnownName", "");
    }

    private long timestamp(UUID id, String section, String key, long fallback) {
        return savedData(id).getCompoundOrEmpty(section).getLongOr(key, fallback);
    }

    private long firstPlayed(UUID id) {
        var saved = savedAttributes(id);
        return timestamp(id, "bukkit", "firstPlayed", saved == null
            ? firstJoins.getOrDefault(id, 0L) : saved.creationTime().toMillis());
    }

    private Location deathLocation(UUID id) {
        return savedData(id).read("LastDeathLocation", net.minecraft.core.GlobalPos.CODEC)
            .map(point -> location(point.dimension().identifier(), point.pos(), 0, 0)).orElse(null);
    }

    private Location respawnLocation(UUID id, boolean validate) {
        var player = online(id);
        if (player != null) return player.getRespawnLocation(validate);
        return savedData(id).read("respawn", net.minecraft.server.level.ServerPlayer.RespawnConfig.CODEC).map(config -> {
            var point = config.respawnData();
            return location(point.dimension().identifier(), point.pos(), point.yaw(), point.pitch());
        }).orElse(null);
    }

    private Location location(net.minecraft.resources.Identifier dimension, net.minecraft.core.BlockPos point,
                              float yaw, float pitch) {
        var world = org.bukkit.Bukkit.getWorld(NamespacedKey.fromString(dimension.toString()));
        return world == null ? null : new Location(world, point.getX(), point.getY(), point.getZ(), yaw, pitch);
    }

    void attach(Player player) {
        var id = player.getUniqueId();
        long joined = System.currentTimeMillis();
        cachedNames.put(player.getName().toLowerCase(Locale.ROOT), new Identity(id, player.getName()));
        firstJoins.putIfAbsent(id, joined);
        lastSeen.put(id, joined);
        doAnswer(call -> firstPlayed(id)).when(player).getFirstPlayed();
        doReturn(joined).when(player).getLastLogin();
        doAnswer(call -> lastSeen.getOrDefault(id, joined)).when(player).getLastSeen();
        doAnswer(call -> deathLocation(id)).when(player).getLastDeathLocation();
        doAnswer(call -> PlayerRecipeAndRespawn.lookup(host, player, call.getArgument(0)))
            .when(player).getRespawnLocationAsync(anyBoolean());
        doAnswer(call -> player.ban(call.getArgument(0), call.<Date>getArgument(1), call.getArgument(2), false))
            .when(player).ban(nullable(String.class), nullable(Date.class), nullable(String.class));
        doAnswer(call -> player.ban(call.getArgument(0), call.<Instant>getArgument(1), call.getArgument(2), false))
            .when(player).ban(nullable(String.class), nullable(Instant.class), nullable(String.class));
        doAnswer(call -> player.ban(call.getArgument(0), call.<Duration>getArgument(1), call.getArgument(2), false))
            .when(player).ban(nullable(String.class), nullable(Duration.class), nullable(String.class));
        org.mockito.stubbing.Answer<BanEntry<?>> profileBan = call -> {
            var ban = profileBan(current(new Identity(id, player.getName())), call.getArguments());
            if (call.<Boolean>getArgument(3)) player.kickPlayer(call.getArgument(0));
            return ban;
        };
        org.mockito.stubbing.Answer<BanEntry<InetAddress>> ipBan = call -> {
            var address = player.getAddress();
            if (address == null) return null;
            var entry = org.bukkit.Bukkit.getBanList(BanListType.IP).addBan(address.getAddress(),
                call.getArgument(0), expiration(call.getArgument(1)), call.getArgument(2));
            if (call.<Boolean>getArgument(3)) player.kickPlayer(call.getArgument(0));
            return entry;
        };
        doAnswer(profileBan).when(player).ban(nullable(String.class), nullable(Date.class), nullable(String.class), anyBoolean());
        doAnswer(profileBan).when(player).ban(nullable(String.class), nullable(Instant.class), nullable(String.class), anyBoolean());
        doAnswer(profileBan).when(player).ban(nullable(String.class), nullable(Duration.class), nullable(String.class), anyBoolean());
        doAnswer(ipBan).when(player).banIp(nullable(String.class), nullable(Date.class), nullable(String.class), anyBoolean());
        doAnswer(ipBan).when(player).banIp(nullable(String.class), nullable(Instant.class), nullable(String.class), anyBoolean());
        doAnswer(ipBan).when(player).banIp(nullable(String.class), nullable(Duration.class), nullable(String.class), anyBoolean());
        doCallRealMethod().when(player).banPlayer(nullable(String.class));
        doCallRealMethod().when(player).banPlayer(nullable(String.class), nullable(String.class));
        doCallRealMethod().when(player).banPlayer(nullable(String.class), nullable(Date.class));
        doCallRealMethod().when(player).banPlayer(nullable(String.class), nullable(Date.class), nullable(String.class));
        doCallRealMethod().when(player).banPlayer(nullable(String.class), nullable(Date.class), nullable(String.class), anyBoolean());
        doCallRealMethod().when(player).banPlayerFull(nullable(String.class));
        doCallRealMethod().when(player).banPlayerFull(nullable(String.class), nullable(String.class));
        doCallRealMethod().when(player).banPlayerFull(nullable(String.class), nullable(Date.class));
        doAnswer(call -> {
            player.banPlayer(call.getArgument(0), call.getArgument(1), call.getArgument(2), false);
            return player.banIp(call.getArgument(0), call.<Date>getArgument(1), call.getArgument(2), true);
        }).when(player).banPlayerFull(nullable(String.class), nullable(Date.class), nullable(String.class));
    }

    void markSeen(Player player) {
        lastSeen.put(player.getUniqueId(), System.currentTimeMillis());
    }

    private BanEntry<?> profileBan(Identity target, Object[] args) {
        return org.bukkit.Bukkit.getBanList(BanListType.PROFILE).addBan(profile(target), (String) args[0],
            expiration(args[1]), (String) args[2]);
    }

    void bind(Server server) {
        doAnswer(call -> control(RustApiBridge.AdmissionControl.HAS_WHITELIST, false)).when(server).hasWhitelist();
        doAnswer(call -> {
            boolean enabled = call.getArgument(0);
            if (control(RustApiBridge.AdmissionControl.AVAILABLE, false)) {
                new com.destroystokyo.paper.event.server.WhitelistToggleEvent(enabled).callEvent();
                control(RustApiBridge.AdmissionControl.SET_WHITELIST, enabled);
            }
            return null;
        }).when(server).setWhitelist(anyBoolean());
        doAnswer(call -> control(RustApiBridge.AdmissionControl.ENFORCED, false)).when(server).isWhitelistEnforced();
        doAnswer(call -> {
            control(RustApiBridge.AdmissionControl.SET_ENFORCED, call.getArgument(0));
            return null;
        }).when(server).setWhitelistEnforced(anyBoolean());
        doAnswer(call -> {
            control(RustApiBridge.AdmissionControl.RELOAD, false);
            return null;
        }).when(server).reloadWhitelist();

        doAnswer(call -> offlineEntries(RustApiBridge.AdmissionList.WHITELIST)).when(server).getWhitelistedPlayers();
        doAnswer(call -> offlineEntries(RustApiBridge.AdmissionList.PROFILE)).when(server).getBannedPlayers();
        doAnswer(call -> {
            var result = new HashSet<String>();
            for (var row : rows(RustApiBridge.AdmissionList.IP)) result.add(row.target());
            return result;
        }).when(server).getIPBans();
        doAnswer(call -> {
            BanList.Type type = call.getArgument(0);
            Preconditions.checkArgument(type != null, "BanList.Type cannot be null");
            return switch (type) {
                case NAME -> banList(RustApiBridge.AdmissionList.NAME, ProfileBanList.class);
                case PROFILE -> banList(RustApiBridge.AdmissionList.PROFILE, ProfileBanList.class);
                case IP -> banList(RustApiBridge.AdmissionList.IP, IpBanList.class);
            };
        }).when(server).getBanList(nullable(BanList.Type.class));
        doAnswer(call -> {
            BanListType<?> type = call.getArgument(0);
            Preconditions.checkArgument(type != null, "BanList.BanType cannot be null");
            if (type == BanListType.IP) return banList(RustApiBridge.AdmissionList.IP, IpBanList.class);
            if (type == BanListType.PROFILE) return banList(RustApiBridge.AdmissionList.PROFILE, ProfileBanList.class);
            throw new IllegalArgumentException("Unknown BanListType: " + type);
        }).when(server).getBanList(nullable(BanListType.class));
        bindIp(server);
        doAnswer(call -> {
            var target = cached(call.getArgument(0));
            return target == null ? null : offline(target, true);
        }).when(server).getOfflinePlayerIfCached(nullable(String.class));
        doAnswer(call -> {
            String name = call.getArgument(0);
            var target = cached(name);
            if (target != null) return target.uuid();
            return server.getServerConfig().isProxyOnlineMode() ? null : UUIDUtil.createOfflinePlayerUUID(name);
        }).when(server).getPlayerUniqueId(nullable(String.class));
        doAnswer(call -> offlinePlayers()).when(server).getOfflinePlayers();
        doAnswer(call -> {
            UUID id = call.getArgument(0);
            Preconditions.checkArgument(id != null, "UUID cannot be null");
            return offline(new Identity(id, ""), true);
        }).when(server).getOfflinePlayer(nullable(UUID.class));
        doAnswer(call -> {
            String name = call.getArgument(0);
            Preconditions.checkArgument(name != null, "Name cannot be null");
            Preconditions.checkArgument(!name.isBlank(), "Name cannot be empty");
            return offline(named(name), true);
        }).when(server).getOfflinePlayer(nullable(String.class));
    }

    private OfflinePlayer[] offlinePlayers() {
        var players = new HashMap<UUID, OfflinePlayer>();
        for (var player : host.onlinePlayers()) players.put(player.getUniqueId(), player);
        if (playerWorld != null) {
            for (String folder : PLAYER_DATA_FOLDERS) {
                var files = playerWorld.resolve(folder).toFile().listFiles(
                    file -> file.getName().endsWith(".dat") && file.isFile());
                if (files == null) continue;
                for (var file : files) {
                    String name = file.getName();
                    UUID id;
                    try {
                        id = UUID.fromString(name.substring(0, name.length() - 4));
                    } catch (IllegalArgumentException ignored) {
                        continue;
                    }
                    players.computeIfAbsent(id, uuid -> offline(new Identity(uuid, ""), true));
                }
            }
        }
        return players.values().toArray(OfflinePlayer[]::new);
    }

    private static void bindIp(Server server) {
        doAnswer(call -> {
            String address = call.getArgument(0);
            Preconditions.checkArgument(address != null && !address.isBlank(), "Address cannot be null or blank.");
            server.getBanList(BanListType.IP).addBan(address, null, (Date) null, null);
            return null;
        }).when(server).banIP(nullable(String.class));
        doAnswer(call -> {
            String address = call.getArgument(0);
            Preconditions.checkArgument(address != null && !address.isBlank(), "Address cannot be null or blank.");
            server.getBanList(BanListType.IP).pardon(address);
            return null;
        }).when(server).unbanIP(nullable(String.class));
        doAnswer(call -> {
            InetAddress address = call.getArgument(0);
            Preconditions.checkArgument(address != null, "Address cannot be null");
            server.getBanList(BanListType.IP).addBan(address, null, (Date) null, null);
            return null;
        }).when(server).banIP(nullable(InetAddress.class));
        doAnswer(call -> {
            InetAddress address = call.getArgument(0);
            Preconditions.checkArgument(address != null, "Address cannot be null");
            server.getBanList(BanListType.IP).pardon(address);
            return null;
        }).when(server).unbanIP(nullable(InetAddress.class));
    }

    void bindPlayer(Player player) {
        synchronized (player) {
            if (boundPlayers.containsKey(player)) return;
            var target = new Identity(player.getUniqueId(), player.getName());
            doAnswer(call -> player.isOnline() || savedLastPlayed(target.uuid()) != null)
                .when(player).hasPlayedBefore();
            doAnswer(call -> lastPlayed(target.uuid(), player.isOnline())).when(player).getLastPlayed();
            doAnswer(call -> whitelisted(target)).when(player).isWhitelisted();
            doAnswer(call -> {
                setWhitelisted(target, call.getArgument(0));
                return null;
            }).when(player).setWhitelisted(anyBoolean());
            doAnswer(call -> banned(RustApiBridge.AdmissionList.PROFILE, target)).when(player).isBanned();
            doAnswer(call -> profile(target)).when(player).getPlayerProfile();
            boundPlayers.put(player, true);
        }
    }

    static io.papermc.paper.connection.PlayerLoginConnection loginConnection(CraftPlayerProfile profile,
            InetSocketAddress remote, InetSocketAddress rawRemote, InetSocketAddress virtualHost, boolean transferred) {
        var connection = mock(io.papermc.paper.connection.PlayerLoginConnection.class, withSettings().stubOnly());
        doReturn(profile).when(connection).getAuthenticatedProfile();
        doReturn(profile).when(connection).getUnsafeProfile();
        doReturn(rawRemote).when(connection).getAddress();
        doReturn(remote).when(connection).getClientAddress();
        doReturn(virtualHost).when(connection).getVirtualHost();
        doReturn(true).when(connection).isConnected();
        doReturn(transferred).when(connection).isTransferred();
        var cookies = PlayerChannels.loginCookies();
        doAnswer(call -> cookies.request(call.getArgument(0)))
            .when(connection).retrieveCookie(nullable(NamespacedKey.class));
        return connection;
    }

    // Pending players can be inspected by admission listeners. The public
    // online roster and gameplay adapters are initialized by the join hook.
    Player loginPlayer(int id, CraftPlayerProfile profile, InetSocketAddress remote,
            InetSocketAddress virtualHost, org.bukkit.World world) {
        var player = CraftHandles.player(id, profile.buildGameProfile());
        doAnswer(call -> host.scheduler.findEntity(profile.getId()) == id).when(player).isConnected();
        doReturn(remote).when(player).getAddress();
        doReturn(remote).when(player).getSocketAddress();
        doReturn(virtualHost).when(player).getVirtualHost();
        doReturn(world).when(player).getWorld();
        doReturn(host.scheduler.entity(id)).when(player).getScheduler();
        bindPlayer(player);
        doReturn(profile).when(player).getPlayerProfile();
        host.commands.operators.attach(player, id, profile.getId());
        org.mockito.stubbing.Answer<Object> query = call -> {
            host.commands.operators.refresh(player);
            return call.callRealMethod();
        };
        doAnswer(query).when(player).hasPermission(nullable(String.class));
        doAnswer(query).when(player).hasPermission(nullable(org.bukkit.permissions.Permission.class));
        doAnswer(query).when(player).isPermissionSet(nullable(String.class));
        doAnswer(query).when(player).isPermissionSet(nullable(org.bukkit.permissions.Permission.class));
        doAnswer(query).when(player).getEffectivePermissions();
        doCallRealMethod().when(player).recalculatePermissions();
        doCallRealMethod().when(player).addAttachment(nullable(org.bukkit.plugin.Plugin.class));
        doCallRealMethod().when(player).addAttachment(nullable(org.bukkit.plugin.Plugin.class), nullable(String.class), anyBoolean());
        doCallRealMethod().when(player).addAttachment(nullable(org.bukkit.plugin.Plugin.class), anyInt());
        doCallRealMethod().when(player).addAttachment(nullable(org.bukkit.plugin.Plugin.class), nullable(String.class), anyBoolean(), anyInt());
        doCallRealMethod().when(player).removeAttachment(nullable(org.bukkit.permissions.PermissionAttachment.class));
        loginPlayers.put(id, player);
        return player;
    }

    org.bukkit.craftbukkit.entity.CraftPlayer takeLoginPlayer(int id) {
        var player = loginPlayers.remove(id);
        if (player != null) {
            // Restore the profile view used by joined players.
            var target = new Identity(player.getUniqueId(), player.getName());
            doAnswer(call -> profile(target)).when(player).getPlayerProfile();
        }
        return player;
    }

    void discardLoginPlayer(int id) {
        loginPlayers.remove(id);
    }

    private record Identity(UUID uuid, String name) {
        RustApiBridge.AdmissionRow row() {
            return new RustApiBridge.AdmissionRow(uuid, name, 0, null, null, null);
        }

        static Identity from(RustApiBridge.AdmissionRow row) {
            return new Identity(row.uuid(), row.target());
        }
    }

    private boolean control(RustApiBridge.AdmissionControl op, boolean value) {
        return result(host.api.admissionControl(op, value));
    }

    private static boolean result(int status) {
        if (status == -1) throw new IllegalStateException("Rust admission operation failed");
        return status == 1;
    }

    private List<RustApiBridge.AdmissionRow> rows(RustApiBridge.AdmissionList kind) {
        return host.api.admissionControl(RustApiBridge.AdmissionControl.AVAILABLE, false) == 1
            ? host.api.admissionEntries(kind) : List.of();
    }

    private Player online(UUID id) {
        for (Player player : host.onlinePlayers()) {
            if (id.equals(player.getUniqueId()) && player.isOnline()) return player;
        }
        return null;
    }

    private Identity named(String name) {
        var target = cached(name);
        return target == null ? new Identity(UUIDUtil.createOfflinePlayerUUID(name), name) : target;
    }

    private Identity cached(String name) {
        Preconditions.checkArgument(name != null && !name.isBlank(), "Name cannot be null or empty");
        for (Player player : host.onlinePlayers()) {
            if (name.equalsIgnoreCase(player.getName()) && player.isOnline()) {
                return new Identity(player.getUniqueId(), player.getName());
            }
        }
        for (var kind : List.of(RustApiBridge.AdmissionList.PROFILE, RustApiBridge.AdmissionList.WHITELIST)) {
            for (var row : rows(kind)) {
                if (name.equalsIgnoreCase(row.target())) return Identity.from(row);
            }
        }
        return cachedNames.get(name.toLowerCase(Locale.ROOT));
    }

    private Identity current(Identity id) {
        Player player = online(id.uuid());
        if (player != null) return new Identity(id.uuid(), player.getName());
        if (!id.name().isEmpty()) return id;
        for (var kind : List.of(RustApiBridge.AdmissionList.WHITELIST, RustApiBridge.AdmissionList.PROFILE)) {
            for (var row : rows(kind)) {
                if (id.uuid().equals(row.uuid()) && !row.target().isEmpty()) return Identity.from(row);
            }
        }
        var saved = lastKnownName(id.uuid());
        return saved.isEmpty() ? id : new Identity(id.uuid(), saved);
    }

    private OfflinePlayer offline(Identity target, boolean preferOnline) {
        Player player = online(target.uuid());
        if (preferOnline && player != null) return player;
        var persistentData = offlinePersistentData(target.uuid());
        return (OfflinePlayer) Proxy.newProxyInstance(OfflinePlayer.class.getClassLoader(),
            new Class<?>[] { OfflinePlayer.class }, (proxy, method, args) -> switch (method.getName()) {
                case "getUniqueId" -> target.uuid();
                case "getName" -> displayName(current(target));
                case "getPlayer" -> online(target.uuid());
                case "isOnline", "isConnected" -> online(target.uuid()) != null;
                case "hasPlayedBefore" -> online(target.uuid()) != null || savedLastPlayed(target.uuid()) != null;
                case "getFirstPlayed" -> firstPlayed(target.uuid());
                case "getLastPlayed" -> lastPlayed(target.uuid(), online(target.uuid()) != null);
                case "getLastSeen" -> timestamp(target.uuid(), "Paper", "LastSeen",
                    lastSeen.getOrDefault(target.uuid(), lastPlayed(target.uuid(), false)));
                case "getLastLogin" -> timestamp(target.uuid(), "Paper", "LastLogin", lastPlayed(target.uuid(), false));
                case "getLastDeathLocation" -> deathLocation(target.uuid());
                case "getRespawnLocation" -> respawnLocation(target.uuid(), args != null && (boolean) args[0]);
                case "getRespawnLocationAsync" -> {
                    var active = online(target.uuid());
                    boolean validate = (boolean) args[0];
                    if (active != null) yield active.getRespawnLocationAsync(validate);
                    yield CompletableFuture.supplyAsync(() -> savedData(target.uuid()).read("respawn",
                        net.minecraft.server.level.ServerPlayer.RespawnConfig.CODEC).orElse(null)).thenCompose(config -> {
                            if (config == null) return CompletableFuture.completedFuture(Optional.<Location>empty());
                            var key = config.respawnData().dimension().identifier();
                            var world = org.bukkit.Bukkit.getWorld(NamespacedKey.fromString(key.toString()));
                            return world instanceof org.bukkit.craftbukkit.CraftWorld craft
                                ? PlayerRecipeAndRespawn.lookup(host, craft, config, validate)
                                : CompletableFuture.completedFuture(Optional.<Location>empty());
                        });
                }
                case "ban" -> profileBan(current(target), args);
                case "isWhitelisted" -> whitelisted(target);
                case "setWhitelisted" -> {
                    setWhitelisted(current(target), (boolean) args[0]);
                    yield null;
                }
                case "isBanned" -> banned(RustApiBridge.AdmissionList.PROFILE, target);
                case "isOp" -> operator(target.uuid(), -1);
                case "setOp" -> {
                    setOperator(target.uuid(), (boolean) args[0]);
                    yield null;
                }
                case "getStatistic", "setStatistic", "incrementStatistic", "decrementStatistic" ->
                    statistic(target, method, args);
                case "getPersistentDataContainer" -> persistentData;
                case "getPlayerProfile" -> profile(current(target));
                case "applySkinToPlayerHeadContents" -> InvocationHandler.invokeDefault(proxy, method, args);
                case "serialize" -> Map.of("UUID", target.uuid().toString());
                case "equals" -> args[0] instanceof OfflinePlayer other && target.uuid().equals(other.getUniqueId());
                case "hashCode" -> 97 * 5 + target.uuid().hashCode();
                case "toString" -> "OfflinePlayer[" + target.uuid() + "]";
                default -> {
                    if (method.isDefault()) yield InvocationHandler.invokeDefault(proxy, method, args);
                    throw new UnsupportedOperationException(method.getName());
                }
            });
    }

    private boolean operator(UUID uuid, int action) throws Throwable {
        int status = (int) operator.invokeExact(-1, uuid.getMostSignificantBits(),
            uuid.getLeastSignificantBits(), action);
        if (status < 0) throw new IllegalStateException("Operator operation unavailable for " + uuid);
        return status == 1;
    }

    private void setOperator(UUID uuid, boolean grant) throws Throwable {
        var player = online(uuid);
        if (player != null) {
            player.setOp(grant);
        } else {
            operator(uuid, grant ? 1 : 0);
        }
    }

    private PersistentDataContainerView offlinePersistentData(UUID uuid) {
        return new PaperPersistentDataContainerView(PERSISTENT_TYPES) {
            @Override public CompoundTag toTagCompound() {
                return savedData(uuid).getCompoundOrEmpty("BukkitValues");
            }

            @Override public Tag getTag(String key) { return toTagCompound().get(key); }
            @Override public int getSize() { return toTagCompound().size(); }
        };
    }

    // Keep offline read/modify/write and StatType interning under the same guard
    // as the live adapter. An online proxy uses the player's normal API.
    private Object statistic(Identity target, Method method, Object[] args) throws Throwable {
        var player = online(target.uuid());
        if (player != null) {
            try {
                return method.invoke(player, args);
            } catch (InvocationTargetException failure) {
                throw failure.getCause();
            }
        }
        synchronized (StatisticEvents.class) {
            Path path = statisticPath(target);
            var stats = new OfflineStatistics(path);
            String operation = method.getName();
            var parameters = method.getParameterTypes();
            int last = parameters.length - 1;
            int amount = parameters[last] == int.class ? (int) args[last] : 1;
            Statistic statistic = (Statistic) args[0];
            if (last > 0 && parameters[1] == Material.class) {
                Material material = (Material) args[1];
                switch (operation) {
                    case "getStatistic" -> { return CraftStatistic.getStatistic(stats, statistic, material); }
                    case "setStatistic" -> CraftStatistic.setStatistic(stats, statistic, material, amount, null);
                    case "incrementStatistic" -> CraftStatistic.incrementStatistic(stats, statistic, material, amount, null);
                    case "decrementStatistic" -> CraftStatistic.decrementStatistic(stats, statistic, material, amount, null);
                    default -> throw new AssertionError(operation);
                }
            } else if (last > 0 && parameters[1] == EntityType.class) {
                EntityType entity = (EntityType) args[1];
                switch (operation) {
                    case "getStatistic" -> { return CraftStatistic.getStatistic(stats, statistic, entity); }
                    case "setStatistic" -> CraftStatistic.setStatistic(stats, statistic, entity, amount, null);
                    case "incrementStatistic" -> CraftStatistic.incrementStatistic(stats, statistic, entity, amount, null);
                    case "decrementStatistic" -> CraftStatistic.decrementStatistic(stats, statistic, entity, amount, null);
                    default -> throw new AssertionError(operation);
                }
            } else {
                switch (operation) {
                    case "getStatistic" -> { return CraftStatistic.getStatistic(stats, statistic); }
                    case "setStatistic" -> CraftStatistic.setStatistic(stats, statistic, amount, null);
                    case "incrementStatistic" -> CraftStatistic.incrementStatistic(stats, statistic, amount, null);
                    case "decrementStatistic" -> CraftStatistic.decrementStatistic(stats, statistic, amount, null);
                    default -> throw new AssertionError(operation);
                }
            }
            stats.saveTo(path);
            return null;
        }
    }

    private Path statisticPath(Identity target) {
        if (playerWorld == null) throw new IllegalStateException("Player statistics storage unavailable");
        Path folder = playerWorld.resolve("players/stats");
        Path legacy = playerWorld.resolve("stats");
        if (!Files.isDirectory(folder) && Files.isDirectory(legacy)) folder = legacy;
        Path path = folder.resolve(target.uuid() + ".json");
        if (Files.exists(path)) return path;

        String name = current(target).name();
        if (name.isEmpty() || !FileUtil.isValidPathSegment(name + ".json")) return path;
        Path named = folder.resolve(name + ".json");
        if (!Files.isRegularFile(named) || named.equals(path)) return path;
        try {
            return Files.move(named, path);
        } catch (IOException ignored) {
            // A login may already have migrated the same file.
            return Files.exists(path) ? path : named;
        }
    }

    private static final class OfflineStatistics extends ServerStatsCounter {
        private static final MinecraftServer SERVER = dataFixingServer();

        private static MinecraftServer dataFixingServer() {
            var server = mock(MinecraftServer.class, withSettings().stubOnly());
            doAnswer(call -> DataFixers.getDataFixer()).when(server).getFixerUpper();
            return server;
        }

        OfflineStatistics(Path path) {
            super(SERVER, path);
        }

        void saveTo(Path path) {
            if (org.spigotmc.SpigotConfig.disableStatSaving) return;
            var folder = path.getParent();
            try {
                Files.createDirectories(folder);
                var temporary = Files.createTempFile(folder, "stats-", ".json");
                try {
                    Files.writeString(temporary, toJson().toString());
                    Files.move(temporary, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
                } finally {
                    Files.deleteIfExists(temporary);
                }
            } catch (IOException failure) {
                throw new IllegalStateException("Unable to save player statistics", failure);
            }
        }
    }

    private Set<OfflinePlayer> offlineEntries(RustApiBridge.AdmissionList kind) {
        var result = new HashSet<OfflinePlayer>();
        for (var row : rows(kind)) result.add(offline(Identity.from(row), false));
        return result;
    }

    private static String displayName(Identity target) {
        return target.name().isEmpty() ? null : target.name();
    }

    private static CraftPlayerProfile profile(Identity target) {
        return new CraftPlayerProfile(target.uuid(), displayName(target));
    }

    private boolean whitelisted(Identity target) {
        return result(host.api.admissionEdit(RustApiBridge.AdmissionEdit.WHITELISTED,
            RustApiBridge.AdmissionList.WHITELIST, target.row()));
    }

    private void setWhitelisted(Identity target, boolean add) {
        result(host.api.admissionEdit(add ? RustApiBridge.AdmissionEdit.WHITELIST : RustApiBridge.AdmissionEdit.UNWHITELIST,
            RustApiBridge.AdmissionList.WHITELIST, target.row()));
    }

    private boolean banned(RustApiBridge.AdmissionList kind, Identity target) {
        return result(host.api.admissionEdit(RustApiBridge.AdmissionEdit.BANNED, kind, target.row()));
    }

    private void pardon(RustApiBridge.AdmissionList kind, Identity target) {
        result(host.api.admissionEdit(RustApiBridge.AdmissionEdit.PARDON, kind, target.row()));
    }

    private Identity banTarget(RustApiBridge.AdmissionList kind, Object target, boolean add) {
        Preconditions.checkArgument(target != null, "Ban target cannot be null");
        if (kind == RustApiBridge.AdmissionList.IP) {
            var address = target instanceof InetAddress ip ? InetAddresses.toAddrString(ip) : (String) target;
            Preconditions.checkArgument(!address.isEmpty(), "Address cannot be empty");
            return new Identity(null, address);
        }
        if (target instanceof org.bukkit.profile.PlayerProfile profile) {
            UUID id = profile.getUniqueId();
            Preconditions.checkArgument(id != null, "The PlayerProfile UUID cannot be null");
            return new Identity(id, profile.getName() == null ? "" : profile.getName());
        }
        String text = (String) target;
        Preconditions.checkArgument(!text.isBlank(), "Ban target cannot be empty");
        if (!add) {
            try {
                return new Identity(UUID.fromString(text), "");
            } catch (IllegalArgumentException ignored) {
                // The legacy API accepts either a UUID or a name for lookups.
            }
        }
        return named(text);
    }

    private static Date expiration(Object value) {
        return switch (value) {
            case null -> null;
            case Date date -> date;
            case Instant instant -> Date.from(instant);
            case Duration duration -> Date.from(Instant.now().plus(duration));
            default -> throw new IllegalArgumentException("Invalid ban expiration");
        };
    }

    private <T extends BanList<?>> T banList(RustApiBridge.AdmissionList kind, Class<T> type) {
        return type.cast(Proxy.newProxyInstance(type.getClassLoader(), new Class<?>[] { type }, (proxy, method, args) ->
            switch (method.getName()) {
                case "getEntries", "getBanEntries" -> {
                    var result = new HashSet<BanEntry<?>>();
                    for (var row : rows(kind)) result.add(entry(kind, row));
                    yield Set.copyOf(result);
                }
                case "getBanEntry" -> {
                    var target = banTarget(kind, args[0], false);
                    BanEntry<?> match = null;
                    for (var row : rows(kind)) {
                        if (target.uuid() == null ? target.name().equals(row.target()) : target.uuid().equals(row.uuid())) {
                            match = entry(kind, row);
                            break;
                        }
                    }
                    yield match;
                }
                case "addBan" -> {
                    var target = banTarget(kind, args[0], true);
                    var date = expiration(args[2]);
                    var row = new RustApiBridge.AdmissionRow(target.uuid(), target.name(), System.currentTimeMillis(),
                        date == null ? null : date.getTime(), defaultText((String) args[1], null),
                        defaultText((String) args[3], DEFAULT_SOURCE));
                    yield save(kind, row) ? entry(kind, row) : null;
                }
                case "isBanned" -> banned(kind, banTarget(kind, args[0], false));
                case "pardon" -> {
                    pardon(kind, banTarget(kind, args[0], false));
                    yield null;
                }
                case "equals" -> proxy == args[0];
                case "hashCode" -> System.identityHashCode(proxy);
                case "toString" -> "BanList[" + kind + "]";
                default -> throw new UnsupportedOperationException(method.getName());
            }));
    }

    private static String defaultText(String text, String fallback) {
        return text == null || text.isBlank() ? fallback : text;
    }

    private boolean save(RustApiBridge.AdmissionList kind, RustApiBridge.AdmissionRow row) {
        int status = host.api.admissionEdit(RustApiBridge.AdmissionEdit.BAN, kind, row);
        result(status);
        return status == 0;
    }

    private BanEntry<?> entry(RustApiBridge.AdmissionList kind, RustApiBridge.AdmissionRow row) {
        if (kind == RustApiBridge.AdmissionList.IP) {
            return new Entry<>(kind, row, () -> InetAddresses.forString(row.target()));
        }
        return new Entry<>(kind, row, () -> profile(Identity.from(row)));
    }

    private final class Entry<T> implements BanEntry<T> {
        private final RustApiBridge.AdmissionList kind;
        private final Identity target;
        private final java.util.function.Supplier<T> typedTarget;
        private long created;
        private Long expiration;
        private String reason;
        private String source;

        Entry(RustApiBridge.AdmissionList kind, RustApiBridge.AdmissionRow row, java.util.function.Supplier<T> typedTarget) {
            this.kind = kind;
            this.typedTarget = typedTarget;
            target = Identity.from(row);
            created = row.created();
            expiration = row.expiration();
            reason = row.reason();
            source = row.source();
        }

        @Override public String getTarget() { return target.name(); }
        @Override public T getBanTarget() { return typedTarget.get(); }
        @Override public Date getCreated() { return new Date(created); }
        @Override public void setCreated(Date value) {
            Preconditions.checkArgument(value != null, "Created date cannot be null");
            created = value.getTime();
        }
        @Override public Date getExpiration() { return expiration == null ? null : new Date(expiration); }
        @Override public void setExpiration(Date value) {
            expiration = value == null || value.getTime() == FOREVER_DATE ? null : value.getTime();
        }
        @Override public String getReason() { return reason; }
        @Override public void setReason(String value) { reason = value; }
        @Override public String getSource() { return source; }
        @Override public void setSource(String value) { source = value; }
        @Override public void save() {
            PluginAdmission.this.save(kind, new RustApiBridge.AdmissionRow(target.uuid(), target.name(), created,
                expiration, reason, source == null ? DEFAULT_SOURCE : source));
        }
        @Override public void remove() { pardon(kind, target); }
    }
}
