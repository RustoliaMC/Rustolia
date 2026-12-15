import com.mojang.brigadier.exceptions.CommandSyntaxException;
import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import java.lang.reflect.InvocationTargetException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.function.Consumer;
import net.minecraft.SharedConstants;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.ServerScoreboard;
import net.minecraft.server.commands.TriggerCommand;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.server.players.PlayerList;
import net.minecraft.world.scores.Objective;
import net.minecraft.world.scores.ScoreAccess;
import net.minecraft.world.scores.ScoreHolder;
import net.minecraft.world.scores.Scoreboard;
import net.minecraft.world.scores.criteria.ObjectiveCriteria;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.scoreboard.CraftScoreboard;
import static net.minecraft.world.scores.DisplaySlot.*;
import static org.mockito.Mockito.*;

/** Capture live ServerScoreboard broadcasts, including edits that send no
 * packet. Only viewer selection and the final network sink are mocked. */
public final class DisplayEdits {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var server = mock(MinecraftServer.class);
        var players = mock(PlayerList.class);
        when(server.getPlayerList()).thenReturn(players);
        var board = new ServerScoreboard(server);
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
        class Capture {
            StringBuilder row;
            void step(String name, Runnable action) {
                row = new StringBuilder(name);
                action.run();
                rows.add(row.toString());
            }
            void send(Packet<? super ClientGamePacketListener> packet) {
                var bytes = Unpooled.buffer();
                try {
                    protocol.codec().encode(bytes, packet);
                    row.append('\t').append(ByteBufUtil.hexDump(bytes));
                } finally {
                    bytes.release();
                }
            }
        }
        var trace = new Capture();
        player.connection = mock(ServerGamePacketListenerImpl.class);
        doAnswer(call -> {
            trace.send(call.getArgument(0));
            return null;
        }).when(player.connection).send(any(Packet.class));

        var ada = ScoreHolder.forNameOnly("Ada");
        var ben = ScoreHolder.forNameOnly("Ben");
        var cam = ScoreHolder.forNameOnly("Cam");
        trace.step("join", () -> players.updateEntireScoreboard(board, player));
        trace.step("hidden", () -> {
            var dummy = ObjectiveCriteria.DUMMY;
            var wins = board.addObjective("wins", dummy, Component.literal("Wins"), dummy.getDefaultRenderType(), false, null);
            var coins = board.addObjective("coins", dummy, Component.literal("Coins"), dummy.getDefaultRenderType(), false, null);
            board.getOrCreatePlayerScore(ada, wins).set(0);
            board.getOrCreatePlayerScore(ben, wins).set(-9);
            board.getOrCreatePlayerScore(ada, coins).set(7);
        });
        var wins = board.getObjective("wins");
        var coins = board.getObjective("coins");
        trace.step("sidebar", () -> board.setDisplayObjective(SIDEBAR, wins));
        trace.step("shared", () -> board.setDisplayObjective(LIST, wins));
        trace.step("replace_shared", () -> board.setDisplayObjective(SIDEBAR, coins));
        trace.step("third", () -> board.setDisplayObjective(BELOW_NAME, wins));
        trace.step("both_tracked", () -> board.setDisplayObjective(BELOW_NAME, coins));
        trace.step("clear_shared", () -> board.setDisplayObjective(BELOW_NAME, null));
        trace.step("unchanged", () -> board.getOrCreatePlayerScore(ada, wins).set(0));
        trace.step("scores", () -> {
            board.getOrCreatePlayerScore(ada, wins).add(6);
            board.getOrCreatePlayerScore(ben, wins).add(-4);
            board.getOrCreatePlayerScore(ben, coins).set(0);
            board.getOrCreatePlayerScore(cam, wins).set(100);
        });
        trace.step("rejoin", () -> players.updateEntireScoreboard(board, player));
        trace.step("single", () -> board.resetSinglePlayerScore(ada, wins));
        trace.step("last", () -> board.resetSinglePlayerScore(cam, wins));
        trace.step("all", () -> board.resetAllPlayerScores(ben));
        trace.step("replace_last", () -> board.setDisplayObjective(SIDEBAR, wins));
        trace.step("clear_list", () -> board.setDisplayObjective(LIST, null));
        trace.step("replace_untracked", () -> board.setDisplayObjective(SIDEBAR, coins));
        trace.step("hidden_single", () -> {
            board.getOrCreatePlayerScore(ada, wins).set(17);
            board.resetSinglePlayerScore(ada, wins);
        });
        trace.step("hidden_last", () -> {
            board.getOrCreatePlayerScore(cam, wins).set(17);
            board.resetSinglePlayerScore(cam, wins);
        });
        trace.step("share_again", () -> board.setDisplayObjective(LIST, coins));
        trace.step("remove_shared", () -> board.removeObjective(coins));
        trace.step("remove_hidden", () -> board.removeObjective(wins));
        trace.step("empty", () -> players.updateEntireScoreboard(board, player));

        trace.step("vote", () -> {
            var criterion = ObjectiveCriteria.TRIGGER;
            var vote = board.addObjective("vote", criterion, Component.literal("Vote"),
                criterion.getDefaultRenderType(), false, null);
            board.setDisplayObjective(SIDEBAR, vote);
        });
        var vote = board.getObjective("vote");
        var states = new ArrayList<String>();
        var getScore = TriggerCommand.class.getDeclaredMethod(
            "getScore", Scoreboard.class, ScoreHolder.class, Objective.class);
        getScore.setAccessible(true);
        class Trigger {
            void step(String name, Runnable action) {
                trace.step(name, action);
                var info = board.getPlayerScoreInfo(ada, vote);
                states.add(name + "\t" + (info == null ? "-" : info.value()) + "\t" + (info != null && !info.isLocked()));
            }

            // Run the score operations inside Canvas' scheduling callbacks
            // without a server thread. Enabling uses ScoreboardCommand's
            // conditional unlock. TriggerCommand.getScore checks and locks.
            void enable() {
                var score = board.getOrCreatePlayerScore(ada, vote);
                if (score.locked()) score.unlock();
            }

            void activate(Consumer<ScoreAccess> change) {
                try {
                    var score = (ScoreAccess) getScore.invoke(null, board, ada, vote);
                    if (change == null) throw new AssertionError("unprimed trigger accepted");
                    change.accept(score);
                } catch (InvocationTargetException error) {
                    if (change != null || !(error.getCause() instanceof CommandSyntaxException)) {
                        throw new AssertionError(error);
                    }
                } catch (IllegalAccessException error) {
                    throw new AssertionError(error);
                }
            }
        }
        var trigger = new Trigger();
        trigger.step("missing", () -> trigger.activate(null));
        trigger.step("enable", trigger::enable);
        trigger.step("already_enabled", trigger::enable);
        trigger.step("simple", () -> trigger.activate(score -> score.add(1)));
        trigger.step("relocked", () -> trigger.activate(null));
        trigger.step("reenable", trigger::enable);
        trigger.step("same_value", () -> trigger.activate(score -> score.set(1)));
        trigger.step("enable_add", trigger::enable);
        trigger.step("negative_add", () -> trigger.activate(score -> score.add(-7)));
        trigger.step("enable_set", trigger::enable);
        trigger.step("primed_join", () -> players.updateEntireScoreboard(board, player));
        trigger.step("negative_set", () -> trigger.activate(score -> score.set(-20)));
        trigger.step("locked_join", () -> players.updateEntireScoreboard(board, player));
        trace.step("remove_vote", () -> board.removeObjective(vote));
        Files.write(Path.of(args[0], "trigger.tsv"), states);
        Files.write(Path.of(args[0], "edits.tsv"), rows);
    }
}
