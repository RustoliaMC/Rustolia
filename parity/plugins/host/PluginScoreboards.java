import com.google.common.base.Preconditions;
import io.papermc.paper.configuration.GlobalConfiguration;
import java.util.ArrayDeque;
import java.util.Collection;
import java.util.IdentityHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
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
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.scoreboard.CraftScoreboard;
import org.bukkit.craftbukkit.scoreboard.CraftScoreboardManager;
import org.bukkit.entity.Player;
import org.bukkit.scoreboard.Scoreboard;

import static org.mockito.Mockito.*;

/** Canvas owns scoreboard state and tracking. The player list routes its packets to Rust. */
final class PluginScoreboards {
    private final LiveHost host;
    private final ViewerChanges changes;
    private final MinecraftServer server = mock(MinecraftServer.class, withSettings().stubOnly());
    private final PlayerList playerList = mock(PlayerList.class, withSettings().stubOnly());
    private final Map<Player, Viewer> viewers = new IdentityHashMap<>();
    private final CraftScoreboardManager manager;
    private final CraftScoreboard main;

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

        boolean resync(int id) {
            // Remove exactly what was accepted, including entries deleted or
            // switched away from while a previous snapshot was in flight.
            if (replay == null) {
                if (!clear(id, 24, objectives) || !clear(id, 28, teams)) return false;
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
            .spiedInstance(new CraftScoreboardManager(server, new Board())).defaultAnswer(CALLS_REAL_METHODS));
        main = manager.getMainScoreboard();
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

    private CraftScoreboard newBoard() {
        // The manager constructor wraps the supplied handle and marks it registered.
        // CraftScoreboard can then add non-dummy criteria without a MinecraftServer singleton.
        return new CraftScoreboardManager(server, new Board()).getMainScoreboard();
    }

    private synchronized List<ServerPlayer> connections() {
        return viewers.values().stream().map(Viewer::handle).toList();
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
        playerList.updateEntireScoreboard((Board) main.getHandle(), connection);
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
        var previous = viewer.board().getHandle();
        if (previous == next) return;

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
        viewer.board = craft;
        playerList.updateEntireScoreboard(next, viewer.handle());
        updateCombatTeam(player, next);
    }

    private void updateCombatTeam(Player player, Board board) {
        var viewer = viewers.get(player);
        if (viewer != null && !viewer.scheduled && !submitCombatTeam(player, board)) viewer.retry(player, 50);
    }

    private boolean submitCombatTeam(Player player, Board board) {
        var team = board.getPlayersTeam(player.getName());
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
        viewers.forEach((player, viewer) -> {
            if (viewer.board().getHandle() == board) updateCombatTeam(player, board);
        });
    }

    // Keep Canvas's packet-producing operations ordered with viewer switches and snapshots.
    private final class Board extends ServerScoreboard {
        Board() {
            super(server);
        }

        boolean belongsTo(PluginScoreboards manager) {
            return PluginScoreboards.this == manager;
        }

        @Override public void setDisplayObjective(DisplaySlot slot, Objective objective) {
            synchronized (PluginScoreboards.this) {
                super.setDisplayObjective(slot, objective);
            }
        }

        @Override public void removeObjective(Objective objective) {
            synchronized (PluginScoreboards.this) {
                super.removeObjective(objective);
            }
        }

        @Override public void onObjectiveChanged(Objective objective) {
            synchronized (PluginScoreboards.this) {
                super.onObjectiveChanged(objective);
            }
        }

        @Override protected void onScoreChanged(ScoreHolder owner, Objective objective, Score score) {
            synchronized (PluginScoreboards.this) {
                super.onScoreChanged(owner, objective, score);
            }
        }

        @Override public void onPlayerRemoved(ScoreHolder owner) {
            synchronized (PluginScoreboards.this) {
                super.onPlayerRemoved(owner);
            }
        }

        @Override public void onPlayerScoreRemoved(ScoreHolder owner, Objective objective) {
            synchronized (PluginScoreboards.this) {
                super.onPlayerScoreRemoved(owner, objective);
            }
        }

        @Override public PlayerTeam addPlayerTeam(String name) {
            synchronized (PluginScoreboards.this) {
                return super.addPlayerTeam(name);
            }
        }

        @Override public void removePlayerTeam(PlayerTeam team) {
            synchronized (PluginScoreboards.this) {
                super.removePlayerTeam(team);
                updateCombatTeams(this);
            }
        }

        @Override public void onTeamChanged(PlayerTeam team) {
            synchronized (PluginScoreboards.this) {
                super.onTeamChanged(team);
                updateCombatTeams(this);
            }
        }

        @Override public boolean addPlayerToTeam(String entry, PlayerTeam team) {
            synchronized (PluginScoreboards.this) {
                boolean changed = super.addPlayerToTeam(entry, team);
                if (changed) updateCombatTeams(this);
                return changed;
            }
        }

        @Override public boolean addPlayersToTeam(Collection<String> entries, PlayerTeam team) {
            synchronized (PluginScoreboards.this) {
                boolean changed = super.addPlayersToTeam(entries, team);
                if (changed) updateCombatTeams(this);
                return changed;
            }
        }

        @Override public void removePlayerFromTeam(String entry, PlayerTeam team) {
            synchronized (PluginScoreboards.this) {
                super.removePlayerFromTeam(entry, team);
                updateCombatTeams(this);
            }
        }

        @Override public void removePlayersFromTeam(Collection<String> entries, PlayerTeam team) {
            synchronized (PluginScoreboards.this) {
                super.removePlayersFromTeam(entries, team);
                updateCombatTeams(this);
            }
        }
    }
}
