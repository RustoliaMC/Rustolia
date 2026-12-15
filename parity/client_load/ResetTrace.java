import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.network.syncher.EntityDataAccessor;
import net.minecraft.network.syncher.SyncedDataHolder;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.player.Player;
import static org.mockito.Mockito.*;

/** Run the pinned reset and experience methods with no world or connection.
 * Supply just the score entry of the player's real synchronized data.
 * Non-XP calls such as clearing active effects are Mockito stubs. */
public class ResetTrace {
    @SuppressWarnings("unchecked")
    private static ServerPlayer player() throws Exception {
        var player = mock(ServerPlayer.class);
        var key = Player.class.getDeclaredField("DATA_SCORE_ID");
        key.setAccessible(true);
        var score = (EntityDataAccessor<Integer>) key.get(null);
        var items = new SynchedEntityData.DataItem<?>[score.id() + 1];
        items[score.id()] = new SynchedEntityData.DataItem<>(score, 0);
        var constructor = SynchedEntityData.class.getDeclaredConstructor(
            SyncedDataHolder.class, SynchedEntityData.DataItem[].class);
        constructor.setAccessible(true);
        var field = Entity.class.getDeclaredField("entityData");
        field.setAccessible(true);
        field.set(player, constructor.newInstance(player, items));
        doCallRealMethod().when(player).setScore(anyInt());
        doCallRealMethod().when(player).getScore();
        doCallRealMethod().when(player).increaseScore(anyInt());
        doCallRealMethod().when(player).getXpNeededForNextLevel();
        doCallRealMethod().when(player).giveExperienceLevels(anyInt());
        doCallRealMethod().when(player).giveExperiencePoints(anyInt());
        doCallRealMethod().when(player).reset();
        return player;
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var root = Path.of(args[0]);
        var player = player();
        try (var out = Files.newBufferedWriter(root.resolve("after"))) {
            for (String line : Files.readAllLines(root.resolve("before"))) {
                var fields = line.split(" ");
                player.experienceLevel = Integer.parseInt(fields[0]);
                player.totalExperience = Integer.parseInt(fields[1]);
                player.experienceProgress = Float.intBitsToFloat(Integer.parseInt(fields[2]));
                player.setScore(Integer.parseInt(fields[3]));
                player.enchantmentSeed = Integer.parseInt(fields[4]);
                player.keepLevel = Boolean.parseBoolean(fields[5]);
                player.newLevel = Integer.parseInt(fields[6]);
                player.newTotalExp = Integer.parseInt(fields[7]);
                player.newExp = Integer.parseInt(fields[8]);
                player.reset();
                out.write(player.experienceLevel + " " + player.totalExperience + " "
                    + Float.floatToRawIntBits(player.experienceProgress) + " " + player.getScore() + " "
                    + player.enchantmentSeed + " " + player.keepLevel + " " + player.newLevel + " "
                    + player.newTotalExp + " " + player.newExp);
                out.newLine();
            }
        }
    }
}
