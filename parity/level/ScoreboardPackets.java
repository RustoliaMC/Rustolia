import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.ChatFormatting;
import net.minecraft.SharedConstants;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.NbtUtils;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.Style;
import net.minecraft.network.chat.numbers.BlankFormat;
import net.minecraft.network.chat.numbers.FixedFormat;
import net.minecraft.network.chat.numbers.StyledFormat;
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
import net.minecraft.util.Mth;
import net.minecraft.world.scores.DisplaySlot;
import net.minecraft.world.scores.ScoreAccess;
import net.minecraft.world.scores.ScoreHolder;
import net.minecraft.world.scores.ScoreboardSaveData;
import net.minecraft.world.scores.criteria.ObjectiveCriteria;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.scoreboard.CraftScoreboard;
import static net.minecraft.world.scores.criteria.ObjectiveCriteria.RenderType.*;
import static org.mockito.Mockito.*;

/** A real Canvas scoreboard, its saved-data codec and a single mock viewer. */
public final class ScoreboardPackets extends ServerScoreboard {
    private static final ScoreHolder OWNER = ScoreHolder.forNameOnly("Victim");

    private ScoreboardPackets(MinecraftServer server) {
        super(server);
    }

    private void seed() {
        var life = addObjective("life", ObjectiveCriteria.HEALTH, Component.literal("Life ♥"), HEARTS, false, null);
        var manual = addObjective("manual", ObjectiveCriteria.DUMMY,
            Component.literal("Record").withStyle(ChatFormatting.GOLD), INTEGER, false, BlankFormat.INSTANCE);
        var food = addObjective("hunger", ObjectiveCriteria.FOOD, Component.literal("Food"), INTEGER, false,
            new FixedFormat(Component.literal("Full")));
        var xp = addObjective("experience", ObjectiveCriteria.EXPERIENCE, Component.literal("XP"), INTEGER,
            false, new StyledFormat(Style.EMPTY.withColor(ChatFormatting.GREEN)));
        var deaths = addObjective("deaths", ObjectiveCriteria.DEATH_COUNT, Component.literal("Deaths"), INTEGER, false, null);
        var hidden = addObjective("hidden", ObjectiveCriteria.HEALTH, Component.literal("Hidden"), INTEGER, false, null);
        addObjective("oxygen", ObjectiveCriteria.AIR, Component.literal("Oxygen"), INTEGER, false, null);

        getOrCreatePlayerScore(OWNER, life, true).set(17);
        var record = getOrCreatePlayerScore(ScoreHolder.forNameOnly("Other"), manual);
        record.set(-74);
        record.display(Component.literal("Champion").withStyle(ChatFormatting.AQUA));
        record.numberFormatOverride(new FixedFormat(Component.literal("Best")));
        var count = getOrCreatePlayerScore(OWNER, deaths);
        count.set(2);
        count.display(Component.literal("Fallen"));
        count.numberFormatOverride(new StyledFormat(Style.EMPTY.withBold(true)));
        getOrCreatePlayerScore(OWNER, hidden, true).set(1);

        // Deliberately different from display-slot order, with a shared
        // objective and three color-specific sidebars but no player teams.
        setDisplayObjective(DisplaySlot.TEAM_WHITE, deaths);
        setDisplayObjective(DisplaySlot.TEAM_RED, xp);
        setDisplayObjective(DisplaySlot.TEAM_GOLD, food);
        setDisplayObjective(DisplaySlot.BELOW_NAME, life);
        setDisplayObjective(DisplaySlot.SIDEBAR, manual);
        setDisplayObjective(DisplaySlot.LIST, life);
    }

    private ScoreboardSaveData.Packed save(Path file) throws Exception {
        var packed = new ScoreboardSaveData.Packed(packObjectives(), packPlayerScores(),
            packDisplaySlots(), packPlayerTeams());
        var root = NbtUtils.addCurrentDataVersion(new CompoundTag());
        var tag = ScoreboardSaveData.Packed.CODEC.encodeStart(NbtOps.INSTANCE, packed).getOrThrow();
        root.put("data", tag);
        NbtIo.writeCompressed(root, file);
        return ScoreboardSaveData.Packed.CODEC.parse(NbtOps.INSTANCE, tag).getOrThrow();
    }

    private void alive() {
        forAllObjectives(ObjectiveCriteria.HEALTH, OWNER, s -> s.set(Mth.ceil(8.25F + 4.0F)));
        forAllObjectives(ObjectiveCriteria.FOOD, OWNER, s -> s.set(Mth.ceil(8)));
        forAllObjectives(ObjectiveCriteria.AIR, OWNER, s -> s.set(Mth.ceil(-1)));
        forAllObjectives(ObjectiveCriteria.EXPERIENCE, OWNER, s -> s.set(Mth.ceil(16777217)));
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var dir = Path.of(args[0]);
        var server = mock(MinecraftServer.class);
        var players = mock(PlayerList.class);
        when(server.getPlayerList()).thenReturn(players);
        var seed = new ScoreboardPackets(server);
        seed.seed();
        var board = new ScoreboardPackets(server);
        board.load(seed.save(dir.resolve("seed.dat")));

        var player = mock(ServerPlayer.class);
        var view = mock(CraftPlayer.class);
        var bukkit = mock(CraftScoreboard.class);
        when(bukkit.getHandle()).thenReturn(board);
        when(view.getScoreboard()).thenReturn(bukkit);
        when(player.getBukkitEntity()).thenReturn(view);
        when(players.getPlayers()).thenReturn(List.of(player));
        doCallRealMethod().when(players).updateEntireScoreboard(board, player);
        var protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(
            RegistryFriendlyByteBuf.decorator(RegistryLayer.createRegistryAccess().compositeAccess()));
        var rows = new ArrayList<String>();
        player.connection = mock(ServerGamePacketListenerImpl.class);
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
        var trace = new Capture();
        doAnswer(call -> {
            trace.send(call.getArgument(0));
            return null;
        }).when(player.connection).send(any(Packet.class));
        players.updateEntireScoreboard(board, player);
        trace.phase = "alive";
        board.alive();
        board.alive(); // unchanged scores produce no duplicate packets
        board.save(dir.resolve("alive.dat"));
        trace.phase = "dead";
        board.forAllObjectives(ObjectiveCriteria.DEATH_COUNT, OWNER, ScoreAccess::increment);
        board.save(dir.resolve("dead.dat"));
        trace.phase = "rejoin";
        players.updateEntireScoreboard(board, player);
        Files.write(dir.resolve("packets.tsv"), rows);
    }
}
