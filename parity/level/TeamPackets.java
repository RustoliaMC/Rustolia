import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import io.papermc.paper.configuration.GlobalConfiguration;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Optional;
import net.minecraft.ChatFormatting;
import net.minecraft.SharedConstants;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.NbtUtils;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.ServerScoreboard;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.server.players.PlayerList;
import net.minecraft.world.scores.DisplaySlot;
import net.minecraft.world.scores.ScoreHolder;
import net.minecraft.world.scores.ScoreboardSaveData;
import net.minecraft.world.scores.Team;
import net.minecraft.world.scores.TeamColor;
import net.minecraft.world.scores.criteria.ObjectiveCriteria;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.scoreboard.CraftScoreboard;
import static org.mockito.Mockito.*;

/** Real team storage, network updates and join ordering for one mock viewer. */
public final class TeamPackets extends ServerScoreboard {
    private TeamPackets(MinecraftServer server) {
        super(server);
    }

    private void seed() {
        var plain = addPlayerTeam("plain");
        addPlayerToTeam("Ada", plain);
        addPlayerToTeam("Ben", plain);

        var gold = addPlayerTeam("gold");
        gold.setDisplayName(Component.literal("Sun").withStyle(ChatFormatting.GOLD));
        gold.setPlayerPrefix(Component.literal("[G] "));
        gold.setPlayerSuffix(Component.literal(" ★"));
        gold.setColor(Optional.of(TeamColor.GOLD));
        gold.setAllowFriendlyFire(false);
        gold.setNameTagVisibility(Team.Visibility.HIDE_FOR_OWN_TEAM);
        gold.setDeathMessageVisibility(Team.Visibility.NEVER);
        gold.setCollisionRule(Team.CollisionRule.PUSH_OTHER_TEAMS);
        addPlayerToTeam("Kai", gold);
        addPlayerToTeam("Mira", gold);

        var score = addObjective("demo", ObjectiveCriteria.DUMMY, Component.literal("Demo"),
            ObjectiveCriteria.RenderType.INTEGER, false, null);
        getOrCreatePlayerScore(ScoreHolder.forNameOnly("Ada"), score).set(7);
        setDisplayObjective(DisplaySlot.SIDEBAR, score);
    }

    private void modify() {
        var plain = getPlayerTeam("plain");
        plain.setDisplayName(Component.literal("Trail"));
        plain.setPlayerPrefix(Component.literal("[T] "));
        plain.setPlayerSuffix(Component.literal(" !"));
        plain.setColor(Optional.of(TeamColor.GREEN));
        plain.setAllowFriendlyFire(false);
        plain.setSeeFriendlyInvisibles(false);
        plain.setNameTagVisibility(Team.Visibility.HIDE_FOR_OTHER_TEAMS);
        plain.setDeathMessageVisibility(Team.Visibility.HIDE_FOR_OWN_TEAM);
        plain.setCollisionRule(Team.CollisionRule.PUSH_OWN_TEAM);
    }

    private void members() {
        var plain = getPlayerTeam("plain");
        addPlayerToTeam("Xiu", plain);
        addPlayerToTeam("Kai", plain); // move between teams
        addPlayerToTeam("Ada", plain); // remove and reinsert on the same team
        // TeamCommand.leaveTeam chooses the one-argument overload.
        if (!removePlayerFromTeam("Ben")) throw new AssertionError("Missing Ben");
    }

    private void change() {
        getPlayerTeam("plain").setColor(Optional.empty());
        var temp = addPlayerTeam("temp");
        temp.setDisplayName(Component.literal("temp")); // TeamCommand.createTeam
        addPlayerToTeam("Mira", temp);
        addPlayerToTeam("Neo", temp);
        removePlayerTeam(temp);
    }

    private void save(Path file) throws Exception {
        var packed = new ScoreboardSaveData.Packed(packObjectives(), packPlayerScores(), packDisplaySlots(), packPlayerTeams());
        var root = NbtUtils.addCurrentDataVersion(new CompoundTag());
        root.put("data", ScoreboardSaveData.Packed.CODEC.encodeStart(NbtOps.INSTANCE, packed).getOrThrow());
        NbtIo.writeCompressed(root, file);
    }

    private static TeamPackets reopen(MinecraftServer server, Path file) throws Exception {
        var root = NbtIo.readCompressed(file, NbtAccounter.uncompressedQuota());
        var board = new TeamPackets(server);
        board.load(ScoreboardSaveData.Packed.CODEC.parse(NbtOps.INSTANCE, root.get("data")).getOrThrow());
        return board;
    }

    private static void trace(Path dir) throws Exception {
        var server = mock(MinecraftServer.class);
        var players = mock(PlayerList.class);
        when(server.getPlayerList()).thenReturn(players);
        var seed = new TeamPackets(server);
        seed.seed();
        seed.save(dir.resolve("seed.dat"));
        var board = reopen(server, dir.resolve("seed.dat"));

        var player = mock(ServerPlayer.class);
        var view = mock(CraftPlayer.class);
        var bukkit = mock(CraftScoreboard.class);
        when(bukkit.getHandle()).thenReturn(board);
        when(view.getScoreboard()).thenReturn(bukkit);
        when(player.getBukkitEntity()).thenReturn(view);
        when(players.getPlayers()).thenReturn(List.of(player));
        doCallRealMethod().when(players).updateEntireScoreboard(any(ServerScoreboard.class), same(player));
        var protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(
            RegistryFriendlyByteBuf.decorator(RegistryLayer.createRegistryAccess().compositeAccess()));
        var rows = new ArrayList<String>();
        class Capture {
            String phase = "join";
            void send(Packet<? super ClientGamePacketListener> packet) {
                var buf = Unpooled.buffer();
                try {
                    protocol.codec().encode(buf, packet);
                    rows.add(phase + "\t" + ByteBufUtil.hexDump(buf));
                } finally {
                    buf.release();
                }
            }
        }
        var capture = new Capture();
        player.connection = mock(ServerGamePacketListenerImpl.class);
        doAnswer(call -> {
            capture.send(call.getArgument(0));
            return null;
        }).when(player.connection).send(any(Packet.class));
        players.updateEntireScoreboard(board, player);
        capture.phase = "modify";
        board.modify();
        capture.phase = "members";
        board.members();
        board.save(dir.resolve("modified.dat"));
        capture.phase = "change";
        board.change();
        board.save(dir.resolve("final.dat"));
        capture.phase = "rejoin";
        var reloaded = reopen(server, dir.resolve("final.dat"));
        when(bukkit.getHandle()).thenReturn(reloaded);
        players.updateEntireScoreboard(reloaded, player);
        Files.write(dir.resolve("packets.tsv"), rows);
        Bootstrap.realStdoutPrintln("TRACE scoreboard team packets " + rows.size());
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var config = new GlobalConfiguration();
        config.scoreboards = config.new Scoreboards();
        config.collisions = config.new Collisions();
        try (var globals = mockStatic(GlobalConfiguration.class)) {
            globals.when(GlobalConfiguration::get).thenReturn(config);
            trace(Files.createDirectories(Path.of(args[0])));
        }
    }
}
