import com.google.common.base.Preconditions;
import io.papermc.paper.configuration.GlobalConfiguration;
import com.mojang.serialization.Codec;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.invoke.MethodHandle;
import java.util.ArrayDeque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Set;
import java.util.WeakHashMap;
import java.util.Collection;
import java.util.IdentityHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtOps;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientboundSetDisplayObjectivePacket;
import net.minecraft.network.protocol.game.ClientboundSetObjectivePacket;
import net.minecraft.network.protocol.game.ClientboundSetPlayerTeamPacket;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.ServerScoreboard;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.server.players.PlayerList;
import net.minecraft.world.scores.DisplaySlot;
import net.minecraft.world.scores.Objective;
import net.minecraft.world.scores.PlayerTeam;
import net.minecraft.world.scores.Score;
import net.minecraft.world.scores.ScoreHolder;
import net.minecraft.world.scores.Scoreboard.PackedScore;
import net.minecraft.world.scores.ScoreboardSaveData;
import net.minecraft.world.scores.criteria.ObjectiveCriteria;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.scoreboard.CraftScoreboard;
import org.bukkit.craftbukkit.scoreboard.CraftScoreboardManager;
import org.bukkit.entity.Player;
import org.bukkit.scoreboard.Scoreboard;

import static java.lang.foreign.ValueLayout.JAVA_INT;
import static java.lang.foreign.ValueLayout.JAVA_LONG;
import static org.mockito.Mockito.*;

/** Native commands, saves, criteria and gameplay share the main board.
 * Canvas tracks private boards and exposes the native records to Bukkit. */
final class PluginScoreboards {
    private final LiveHost host;
    private final ViewerChanges changes;
    private final MinecraftServer server = mock(MinecraftServer.class, withSettings().stubOnly());
    private final PlayerList playerList = mock(PlayerList.class, withSettings().stubOnly());
    private final Map<Player, Viewer> viewers = new IdentityHashMap<>();
    private final CraftScoreboardManager manager;
    private final CraftScoreboard main;
    private final MethodHandle bridge;
    private final Set<Board> privateBoards = java.util.Collections.newSetFromMap(new WeakHashMap<>());
    private final Map<String, ObjectiveCriteria> subscriptions = new HashMap<>();
    private boolean polling, draining;

    private int exchange(int id, int mode, int offset, long word, int count) {
        try {
            return (int) bridge.invokeExact(id, mode, offset, word, count);
        } catch (Throwable error) {
            throw new IllegalStateException("Scoreboard bridge failed", error);
        }
    }

    private byte[] read(int id, int mode) {
        int length = exchange(id, mode, -1, 0, 0);
        if (length < 0) throw new IllegalStateException("Scoreboard unavailable");
        var bytes = new byte[length];
        for (int i = 0; i < length; i += 4) {
            int word = exchange(id, mode, i, 0, 0);
            for (int n = 0; n < Math.min(4, length - i); n++) bytes[i + n] = (byte) (word >>> (24 - 8 * n));
        }
        return bytes;
    }

    private int write(int id, int mode, byte[] bytes) {
        for (int i = 0; i < bytes.length; i += 8) {
            int count = Math.min(8, bytes.length - i);
            long word = 0;
            for (int n = 0; n < count; n++) word |= Byte.toUnsignedLong(bytes[i + n]) << (56 - 8 * n);
            if (exchange(id, mode, i, word, count) != 1) throw new IllegalArgumentException("Invalid scoreboard record");
        }
        return exchange(id, mode, bytes.length, 0, 0);
    }

    // Only live non-manual private objectives subscribe. The native board
    // has already received these changes, including CraftStatistic writes.
    private void subscribe(ObjectiveCriteria criterion) {
        if (bridge == null || criterion == ObjectiveCriteria.DUMMY || criterion == ObjectiveCriteria.TRIGGER) return;
        String name = criterion.getName();
        if (!subscriptions.containsKey(name)) {
            if (write(1, 34, name.getBytes(java.nio.charset.StandardCharsets.UTF_8)) != 1)
                throw new IllegalStateException("Unsupported scoreboard criterion " + name);
            subscriptions.put(name, criterion);
        }
        scheduleAwards();
    }

    private void scheduleAwards() {
        if (polling || viewers.isEmpty() || subscriptions.isEmpty()) return;
        polling = true;
        java.util.concurrent.CompletableFuture.delayedExecutor(50, java.util.concurrent.TimeUnit.MILLISECONDS)
            .execute(() -> {
                synchronized (PluginScoreboards.this) {
                    polling = false;
                    if (viewers.isEmpty()) return;
                    drainAwards();
                    scheduleAwards();
                }
            });
    }

    synchronized void drainAwards() {
        if (draining || subscriptions.isEmpty()) return;
        draining = true;
        try {
            var boards = List.copyOf(privateBoards);
            var input = new net.minecraft.network.FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(read(0, 31)));
            try {
                while (input.isReadable()) {
                    var criterion = subscriptions.get(input.readUtf());
                    var owner = ScoreHolder.forNameOnly(input.readUtf());
                    boolean absolute = input.readBoolean();
                    int value = input.readInt();
                    for (var board : boards) {
                        board.forAllObjectives(criterion, owner, score -> {
                            if (absolute) score.set(value);
                            else score.add(value);
                        });
                    }
                }
            } finally {
                input.release();
            }
            subscriptions.entrySet().removeIf(entry -> {
                if (boards.stream().anyMatch(board -> board.tracks(entry.getValue()))) return false;
                return write(0, 34, entry.getKey().getBytes(java.nio.charset.StandardCharsets.UTF_8)) == 1;
            });
        } finally {
            draining = false;
        }
    }

    private final class Viewer {
        final ServerPlayer handle;
        CraftScoreboard board;
        final LinkedHashSet<String> objectives = new LinkedHashSet<>(), teams = new LinkedHashSet<>();
        ArrayDeque<Packet<?>> replay;
        boolean scheduled;

        Viewer(ServerPlayer handle, CraftScoreboard board) {
            this.handle = handle;
            this.board = board;
        }

        ServerPlayer handle() { return handle; }
        CraftScoreboard board() { return board; }

        boolean deliver(int id, Packet<?> packet) {
            try {
                if (!changes.scoreboard(id, packet)) return false;
            } catch (IllegalStateException unavailable) {
                return false;
            }
            if (packet instanceof ClientboundSetObjectivePacket objective) {
                if (objective.getMethod() == 1) objectives.remove(objective.getObjectiveName());
                else objectives.add(objective.getObjectiveName());
            } else if (packet instanceof ClientboundSetPlayerTeamPacket team) {
                if (team.getTeamAction() == ClientboundSetPlayerTeamPacket.Action.REMOVE) teams.remove(team.getName());
                else teams.add(team.getName());
            }
            return true;
        }

        void send(Player player, Packet<?> packet) {
            if (scheduled) {
                // A newer mutation invalidates the unsubmitted snapshot.
                replay = null;
            } else if (!deliver(player.getEntityId(), packet)) {
                retry(player, 50);
            }
        }

        void retry(Player player, int delay) {
            scheduled = true;
            java.util.concurrent.CompletableFuture.delayedExecutor(delay, java.util.concurrent.TimeUnit.MILLISECONDS)
                .execute(() -> {
                    synchronized (PluginScoreboards.this) {
                        if (viewers.get(player) != this) return;
                        try {
                            if (resync(player.getEntityId()) && submitCombatTeam(player, (Board) board.getHandle())) {
                                scheduled = false;
                                return;
                            }
                        } catch (RuntimeException failure) {
                            replay = null;
                            if (delay == 50) org.bukkit.Bukkit.getLogger().log(java.util.logging.Level.WARNING,
                                "Scoreboard resynchronization failed", failure);
                        }
                        retry(player, Math.min(1000, delay * 2));
                    }
                });
        }

        boolean clear(int id, int mode, LinkedHashSet<String> names) {
            while (!names.isEmpty()) {
                if (!changes.removeScoreboardEntry(id, mode, names.getFirst())) return false;
                names.removeFirst();
            }
            return true;
        }

        boolean assign(int id) {
            return bridge == null || exchange(id, 33, 0, board == main ? 0L : 1L, 0) == 1;
        }

        boolean resync(int id) {
            // Remove exactly what was accepted, including entries deleted or
            // switched away from while a previous snapshot was in flight.
            if (replay == null) {
                if (!clear(id, 24, objectives) || !clear(id, 28, teams)) return false;
                if (!assign(id)) return false;
                if (bridge != null && board == main) return true;
                var snapshot = new ArrayDeque<Packet<?>>();
                var current = (Board) board.getHandle();
                for (var team : current.getPlayerTeams()) {
                    ViewerChanges.snapshotTeam(snapshot, team);
                }
                var displayed = new LinkedHashSet<Objective>();
                for (var slot : DisplaySlot.values()) {
                    var objective = current.getDisplayObjective(slot);
                    if (objective != null && displayed.add(objective)) snapshot.addAll(current.getStartTrackingPackets(objective));
                }
                replay = snapshot;
            }
            while (!replay.isEmpty()) {
                if (!deliver(id, replay.getFirst())) return false;
                replay.removeFirst();
            }
            replay = null;
            return true;
        }
    }

    PluginScoreboards(LiveHost host, ViewerChanges changes) throws ReflectiveOperationException {
        this.host = host;
        this.changes = changes;
        bridge = changes.symbols == null ? null : Linker.nativeLinker().downcallHandle(
            changes.symbols.findOrThrow("rustolia_live_view_change"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_INT));
        // The team codec and NMS/Paper classes read GlobalConfiguration sections
        // even in the standalone host. Populate every ConfigurationPart tree so
        // nested defaults (misc, proxies, collisions, messages, etc.) are non-null.
        if (GlobalConfiguration.get() == null) {
            var config = new GlobalConfiguration();
            populateConfigurationParts(config);
            var setter = GlobalConfiguration.class.getDeclaredMethod("set", GlobalConfiguration.class);
            setter.setAccessible(true);
            setter.invoke(null, config);
        }
        doReturn(playerList).when(server).getPlayerList();
        doReturn(List.of()).when(server).getAllLevels();
        doAnswer(call -> connections()).when(playerList).getPlayers();
        doCallRealMethod().when(playerList).updateEntireScoreboard(any(), any());
        manager = mock(CraftScoreboardManager.class, withSettings().stubOnly()
            .spiedInstance(new CraftScoreboardManager(server, new Board(bridge != null))).defaultAnswer(CALLS_REAL_METHODS));
        main = manager.getMainScoreboard();
        doReturn(main.getHandle()).when(server).getScoreboard();
        doAnswer(call -> newBoard()).when(manager).getNewScoreboard();
    }

    private static void populateConfigurationParts(Object target) throws ReflectiveOperationException {
        for (var field : target.getClass().getDeclaredFields()) {
            if (java.lang.reflect.Modifier.isStatic(field.getModifiers())) continue;
            var type = field.getType();
            if (!io.papermc.paper.configuration.ConfigurationPart.class.isAssignableFrom(type)) continue;
            field.setAccessible(true);
            if (field.get(target) != null) continue;
            Object child;
            if (type.getEnclosingClass() != null && !java.lang.reflect.Modifier.isStatic(type.getModifiers())) {
                var ctor = type.getDeclaredConstructor(type.getEnclosingClass());
                ctor.setAccessible(true);
                child = ctor.newInstance(target);
            } else {
                var ctor = type.getDeclaredConstructor();
                ctor.setAccessible(true);
                child = ctor.newInstance();
            }
            field.set(target, child);
            populateConfigurationParts(child);
        }
    }

    CraftScoreboardManager manager() {
        return manager;
    }

    private synchronized CraftScoreboard newBoard() {
        // The manager constructor wraps the supplied handle and marks it registered.
        // CraftScoreboard can then add non-dummy criteria without a MinecraftServer singleton.
        var handle = new Board(false);
        var board = new CraftScoreboardManager(server, handle).getMainScoreboard();
        privateBoards.add(handle);
        manager.registerScoreboardForVanilla(board);
        return board;
    }

    private synchronized List<ServerPlayer> connections() {
        return viewers.values().stream().filter(v -> bridge == null || v.board != main)
            .map(Viewer::handle).toList();
    }

    synchronized void attach(CraftPlayer player) {
        var connection = mock(ServerPlayer.class, withSettings().stubOnly());
        connection.connection = mock(ServerGamePacketListenerImpl.class, withSettings().stubOnly());
        doReturn(player).when(connection).getBukkitEntity();
        doAnswer(call -> {
            synchronized (PluginScoreboards.this) {
                var viewer = viewers.get(player);
                if (viewer != null) viewer.send(player, call.getArgument(0));
            }
            return null;
        }).when(connection.connection).send(any());
        doAnswer(call -> boardOf(player)).when(player).getScoreboard();
        doAnswer(call -> {
            switchBoard(player, call.getArgument(0));
            return null;
        }).when(player).setScoreboard(nullable(Scoreboard.class));
        viewers.put(player, new Viewer(connection, main));
        if (bridge == null) playerList.updateEntireScoreboard((Board) main.getHandle(), connection);
        scheduleAwards();
        viewers.forEach((viewer, assigned) -> updateCombatTeam(viewer, (Board) assigned.board().getHandle()));
    }

    synchronized void detach(Player player) {
        viewers.remove(player);
    }

    private synchronized CraftScoreboard boardOf(Player player) {
        var viewer = viewers.get(player);
        return viewer == null ? main : viewer.board();
    }

    private synchronized void switchBoard(Player player, Scoreboard scoreboard) {
        Preconditions.checkArgument(scoreboard != null, "Scoreboard cannot be null");
        var viewer = viewers.get(player);
        Preconditions.checkState(viewer != null, "Cannot set scoreboard yet (invalid player connection)");
        if (!(scoreboard instanceof CraftScoreboard craft)
            || !(craft.getHandle() instanceof Board next) || !next.belongsTo(this)) {
            throw new IllegalArgumentException("Cannot set player scoreboard to an unregistered Scoreboard");
        }
        Preconditions.checkState(host.ownsEntity(player), "Not on player owner");
        var previous = (Board) viewer.board().getHandle();
        if (previous == next) return;

        drainAwards();
        if (!previous.nativeMain) {
            var connection = viewer.handle().connection;
            var objectives = new LinkedHashSet<Objective>();
            for (var slot : DisplaySlot.values()) {
                var objective = previous.getDisplayObjective(slot);
                if (objective != null) {
                    connection.send(new ClientboundSetDisplayObjectivePacket(slot, null));
                    objectives.add(objective);
                }
            }
            for (var objective : objectives) {
                connection.send(new ClientboundSetObjectivePacket(objective, ClientboundSetObjectivePacket.METHOD_REMOVE));
            }
            for (var team : previous.getPlayerTeams()) {
                connection.send(ClientboundSetPlayerTeamPacket.createRemovePacket(team));
            }
        }
        viewer.board = craft;
        viewer.replay = null;
        if (!viewer.scheduled) {
            if (!viewer.assign(player.getEntityId())) viewer.retry(player, 50);
            else if (!next.nativeMain) playerList.updateEntireScoreboard(next, viewer.handle());
        }
        updateCombatTeam(player, next);
    }

    private void updateCombatTeam(Player player, Board board) {
        var viewer = viewers.get(player);
        if (viewer != null && !viewer.scheduled && !submitCombatTeam(player, board)) viewer.retry(player, 50);
    }

    private boolean submitCombatTeam(Player player, Board board) {
        // An empty main projection makes combat consult the current native team.
        var team = board.nativeMain ? null : board.getPlayersTeam(player.getName());
        var out = new net.minecraft.network.RegistryFriendlyByteBuf(io.netty.buffer.Unpooled.buffer(),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            out.writeUtf("");
            out.writeByte(5);
            out.writeBoolean(board != main.getHandle());
            out.writeByte(team == null ? 0 : team.isAllowFriendlyFire() ? 2 : 1);
            if (team != null) {
                for (var member : viewers.keySet()) {
                    if (team == board.getPlayersTeam(member.getName())) out.writeUtf(member.getName());
                }
            }
            return changes.submit(player.getEntityId(), 28, out);
        } finally {
            out.release();
        }
    }

    private void updateCombatTeams(Board board) {
        if (board.nativeMain) return;
        viewers.forEach((player, viewer) -> {
            if (viewer.board().getHandle() == board) updateCombatTeam(player, board);
        });
    }

    // Keep Canvas's packet-producing operations ordered with viewer switches and snapshots.
    private final class Board extends ServerScoreboard {
        final boolean nativeMain;
        private int revision = -1;
        private boolean importing;

        Board(boolean nativeMain) {
            super(server);
            this.nativeMain = nativeMain;
        }

        boolean tracks(ObjectiveCriteria criterion) {
            return super.getObjectives().stream().anyMatch(o -> o.getCriteria() == criterion);
        }

        private void refresh() {
            synchronized (PluginScoreboards.this) {
                if (importing) return;
                if (!nativeMain) {
                    drainAwards();
                    return;
                }
                byte[] bytes = read(revision, 30);
                if (bytes.length == 0) return;
                importing = true;
                try (var input = new java.io.DataInputStream(new java.io.ByteArrayInputStream(bytes))) {
                    int next = input.readInt();
                    var tag = net.minecraft.nbt.NbtIo.readAnyTag(input, net.minecraft.nbt.NbtAccounter.create(100L << 20));
                    var ops = CraftRegistry.getMinecraftRegistry().createSerializationContext(NbtOps.INSTANCE);
                    reconcile(ScoreboardSaveData.Packed.CODEC.parse(ops, tag).getOrThrow());
                    revision = next;
                } catch (java.io.IOException error) {
                    throw new IllegalStateException("Invalid scoreboard snapshot", error);
                } finally {
                    importing = false;
                }
            }
        }

        // Keep previously returned CraftObjective and CraftTeam handles live.
        // Main-board broadcasts come exclusively from the native display journal.
        private void reconcile(ScoreboardSaveData.Packed data) {
            var names = new HashSet<>(super.getObjectiveNames());
            for (var packed : data.objectives()) {
                names.remove(packed.name());
                var objective = super.getObjective(packed.name());
                if (objective == null || objective.getCriteria() != packed.criteria()) {
                    if (objective != null) super.removeObjective(objective);
                    super.loadObjective(packed);
                } else if (!objective.pack().equals(packed)) {
                    objective.setDisplayName(packed.displayName());
                    objective.setRenderType(packed.renderType());
                    objective.setDisplayAutoUpdate(packed.displayAutoUpdate());
                    objective.setNumberFormat(packed.numberFormat().orElse(null));
                }
            }
            for (var name : names) super.removeObjective(super.getObjective(name));
            for (var owner : super.getTrackedPlayers()) super.resetAllPlayerScores(owner);
            for (var row : data.scores()) super.loadPlayerScore(row);
            for (var slot : DisplaySlot.values()) {
                var objective = super.getObjective(data.displaySlots().get(slot));
                if (super.getDisplayObjective(slot) != objective) super.setDisplayObjective(slot, objective);
            }
            names = new HashSet<>(super.getTeamNames());
            for (var packed : data.teams()) {
                names.remove(packed.name());
                var team = super.getPlayerTeam(packed.name());
                if (team == null) {
                    super.loadPlayerTeam(packed);
                } else if (!team.pack().equals(packed)) {
                    team.setDisplayName(packed.displayName().orElseGet(() -> net.minecraft.network.chat.Component.literal(packed.name())));
                    team.setColor(packed.color());
                    team.setAllowFriendlyFire(packed.allowFriendlyFire());
                    team.setSeeFriendlyInvisibles(packed.seeFriendlyInvisibles());
                    team.setPlayerPrefix(packed.memberNamePrefix());
                    team.setPlayerSuffix(packed.memberNameSuffix());
                    team.setNameTagVisibility(packed.nameTagVisibility());
                    team.setDeathMessageVisibility(packed.deathMessageVisibility());
                    team.setCollisionRule(packed.collisionRule());
                    for (var member : List.copyOf(team.getPlayers())) super.removePlayerFromTeam(member, team);
                    for (var member : packed.players()) super.addPlayerToTeam(member, team);
                }
            }
            for (var name : names) super.removePlayerTeam(super.getPlayerTeam(name));
        }

        private void submit(String operation, CompoundTag tag) {
            tag.putString("op", operation);
            int previous = revision;
            revision = -1;
            int next = write(previous, 32, LivePersistentData.encode(tag));
            if (next == -1) throw new IllegalStateException("Rejected main scoreboard edit " + operation);
            revision = next;
        }

        private void edit(String operation, String name, Objective objective) {
            if (!nativeMain || importing) return;
            var tag = new CompoundTag();
            tag.putString("Name", name);
            if (objective != null) tag.putString("Objective", objective.getName());
            submit(operation, tag);
        }

        private <T> void recordEdit(String operation, Codec<T> codec, T record) {
            if (!nativeMain || importing) return;
            var ops = CraftRegistry.getMinecraftRegistry().createSerializationContext(NbtOps.INSTANCE);
            submit(operation, (CompoundTag) codec.encodeStart(ops, record).getOrThrow());
        }

        @Override public Objective getObjective(String name) {
            refresh();
            return super.getObjective(name);
        }

        @Override public Collection<String> getObjectiveNames() {
            refresh();
            return super.getObjectiveNames();
        }

        @Override public Collection<String> getTeamNames() {
            refresh();
            return super.getTeamNames();
        }

        @Override public net.minecraft.world.scores.ReadOnlyScoreInfo getPlayerScoreInfo(ScoreHolder owner, Objective objective) {
            refresh();
            return super.getPlayerScoreInfo(owner, objective);
        }

        @Override public Collection<Objective> getObjectives() {
            refresh();
            return super.getObjectives();
        }

        @Override public Objective getDisplayObjective(DisplaySlot slot) {
            refresh();
            return super.getDisplayObjective(slot);
        }

        @Override public Collection<ScoreHolder> getTrackedPlayers() {
            refresh();
            return super.getTrackedPlayers();
        }

        @Override public PlayerTeam getPlayerTeam(String name) {
            refresh();
            return super.getPlayerTeam(name);
        }

        @Override public PlayerTeam getPlayersTeam(String name) {
            refresh();
            return super.getPlayersTeam(name);
        }

        @Override public Collection<PlayerTeam> getPlayerTeams() {
            refresh();
            return super.getPlayerTeams();
        }

        @Override public void onObjectiveAdded(Objective objective) {
            synchronized (PluginScoreboards.this) {
                super.onObjectiveAdded(objective);
                if (nativeMain) recordEdit("add", Objective.Packed.CODEC, objective.pack());
                else subscribe(objective.getCriteria());
            }
        }

        @Override protected void onScoreLockChanged(ScoreHolder owner, Objective objective) {
            synchronized (PluginScoreboards.this) {
                super.onScoreLockChanged(owner, objective);
                if (nativeMain && !importing) {
                    for (var row : super.packPlayerScores()) {
                        if (row.owner().equals(owner.getScoreboardName()) && row.objective().equals(objective.getName())) {
                            recordEdit("score", PackedScore.CODEC, row);
                            break;
                        }
                    }
                }
            }
        }

        private void publishTeam(PlayerTeam team) {
            if (nativeMain) recordEdit("team", PlayerTeam.Packed.CODEC, team.pack());
            else updateCombatTeams(this);
        }

        boolean belongsTo(PluginScoreboards manager) {
            return PluginScoreboards.this == manager;
        }

        @Override public void setDisplayObjective(DisplaySlot slot, Objective objective) {
            synchronized (PluginScoreboards.this) {
                if (super.getDisplayObjective(slot) == objective) return;
                super.setDisplayObjective(slot, objective);
                edit("display", slot.getSerializedName(), objective);
            }
        }

        @Override public void removeObjective(Objective objective) {
            synchronized (PluginScoreboards.this) {
                super.removeObjective(objective);
                edit("remove", objective.getName(), null);
            }
        }

        @Override public void onObjectiveChanged(Objective objective) {
            synchronized (PluginScoreboards.this) {
                super.onObjectiveChanged(objective);
                if (nativeMain) recordEdit("modify", Objective.Packed.CODEC, objective.pack());
            }
        }

        @Override protected void onScoreChanged(ScoreHolder owner, Objective objective, Score score) {
            synchronized (PluginScoreboards.this) {
                super.onScoreChanged(owner, objective, score);
                if (nativeMain) recordEdit("score", PackedScore.CODEC,
                    new PackedScore(owner.getScoreboardName(), objective.getName(), score.pack()));
            }
        }

        @Override public void onPlayerRemoved(ScoreHolder owner) {
            synchronized (PluginScoreboards.this) {
                super.onPlayerRemoved(owner);
                edit("reset", owner.getScoreboardName(), null);
            }
        }

        @Override public void onPlayerScoreRemoved(ScoreHolder owner, Objective objective) {
            synchronized (PluginScoreboards.this) {
                super.onPlayerScoreRemoved(owner, objective);
                edit("reset", owner.getScoreboardName(), objective);
            }
        }

        @Override public PlayerTeam addPlayerTeam(String name) {
            synchronized (PluginScoreboards.this) {
                var team = super.addPlayerTeam(name);
                if (nativeMain) publishTeam(team);
                return team;
            }
        }

        @Override public void removePlayerTeam(PlayerTeam team) {
            synchronized (PluginScoreboards.this) {
                super.removePlayerTeam(team);
                edit("unregister", team.getName(), null);
                updateCombatTeams(this);
            }
        }

        @Override public void onTeamChanged(PlayerTeam team) {
            synchronized (PluginScoreboards.this) {
                super.onTeamChanged(team);
                publishTeam(team);
            }
        }

        @Override public boolean addPlayerToTeam(String entry, PlayerTeam team) {
            synchronized (PluginScoreboards.this) {
                boolean changed = super.addPlayerToTeam(entry, team);
                if (changed) publishTeam(team);
                return changed;
            }
        }

        @Override public boolean addPlayersToTeam(Collection<String> entries, PlayerTeam team) {
            synchronized (PluginScoreboards.this) {
                boolean changed = super.addPlayersToTeam(entries, team);
                if (changed) publishTeam(team);
                return changed;
            }
        }

        @Override public void removePlayerFromTeam(String entry, PlayerTeam team) {
            synchronized (PluginScoreboards.this) {
                super.removePlayerFromTeam(entry, team);
                publishTeam(team);
            }
        }

        @Override public void removePlayersFromTeam(Collection<String> entries, PlayerTeam team) {
            synchronized (PluginScoreboards.this) {
                super.removePlayersFromTeam(entries, team);
                publishTeam(team);
            }
        }
    }
}
