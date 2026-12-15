import java.nio.file.Path;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.NbtUtils;
import net.minecraft.network.chat.Component;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.Mth;
import net.minecraft.world.scores.DisplaySlot;
import net.minecraft.world.scores.Objective;
import net.minecraft.world.scores.ScoreAccess;
import net.minecraft.world.scores.ScoreHolder;
import net.minecraft.world.scores.Scoreboard;
import net.minecraft.world.scores.ScoreboardSaveData;
import net.minecraft.world.scores.criteria.ObjectiveCriteria;

/** Exercise the live criteria handlers, not a second implementation of Score. */
public class ScoreboardTrace extends Scoreboard {
    private final ScoreHolder owner = ScoreHolder.forNameOnly("Victim");

    private Objective objective(String key, ObjectiveCriteria criteria) {
        return addObjective(key, criteria, Component.literal(key), criteria.getDefaultRenderType(), false, null);
    }

    private void save(Path file) throws Exception {
        var board = new ScoreboardSaveData.Packed(packObjectives(), packPlayerScores(),
            packDisplaySlots(), List.of(getPlayerTeam("existing").pack()));
        var root = NbtUtils.addCurrentDataVersion(new CompoundTag());
        root.put("data", ScoreboardSaveData.Packed.CODEC.encodeStart(NbtOps.INSTANCE, board).getOrThrow());
        NbtIo.writeCompressed(root, file);
    }

    // Follow ServerScoreboard.load at each actual restart in the Rust
    // scenario. A resize can reverse a collision chain on reinsertion.
    private static ScoreboardTrace reopen(Path file) throws Exception {
        var root = NbtIo.readCompressed(file, NbtAccounter.uncompressedQuota());
        var packed = ScoreboardSaveData.Packed.CODEC.parse(NbtOps.INSTANCE, root.get("data")).getOrThrow();
        var live = new ScoreboardTrace();
        packed.objectives().forEach(live::loadObjective);
        packed.scores().forEach(live::loadPlayerScore);
        packed.displaySlots().forEach((slot, name) -> live.setDisplayObjective(slot, live.getObjective(name)));
        packed.teams().forEach(live::loadPlayerTeam);
        return live;
    }

    private void run(Path dir) throws Exception {
        var health = objective("life", ObjectiveCriteria.HEALTH);
        setDisplayObjective(DisplaySlot.SIDEBAR, health);
        objective("hearts", ObjectiveCriteria.HEALTH);
        objective("food", ObjectiveCriteria.FOOD);
        objective("oxygen", ObjectiveCriteria.AIR);
        objective("armor", ObjectiveCriteria.ARMOR);
        objective("experience", ObjectiveCriteria.EXPERIENCE);
        objective("levels", ObjectiveCriteria.LEVEL);
        var deaths = getOrCreatePlayerScore(owner, objective("deaths", ObjectiveCriteria.DEATH_COUNT));
        deaths.set(Integer.MAX_VALUE);
        deaths.unlock();
        deaths.display(Component.literal("Keep this label"));
        getOrCreatePlayerScore(owner, objective("manual", ObjectiveCriteria.DUMMY)).set(74);
        getOrCreatePlayerScore(ScoreHolder.forNameOnly("Other"), health, true).set(17);
        addPlayerToTeam("Other", addPlayerTeam("existing"));
        save(dir.resolve("seed.dat"));
        reopen(dir.resolve("seed.dat")).tick(dir);
    }

    private void tick(Path dir) throws Exception {
        // ServerPlayer.doTick, including health plus absorption and
        // int-to-float conversion of a large experience total.
        forAllObjectives(ObjectiveCriteria.HEALTH, owner, s -> s.set(Mth.ceil(8.25F + 4.0F)));
        forAllObjectives(ObjectiveCriteria.FOOD, owner, s -> s.set(Mth.ceil(8)));
        forAllObjectives(ObjectiveCriteria.AIR, owner, s -> s.set(Mth.ceil(-1)));
        forAllObjectives(ObjectiveCriteria.ARMOR, owner, s -> s.set(Mth.ceil(3)));
        forAllObjectives(ObjectiveCriteria.EXPERIENCE, owner, s -> s.set(Mth.ceil(16777217)));
        forAllObjectives(ObjectiveCriteria.LEVEL, owner, s -> s.set(Mth.ceil(0)));
        save(dir.resolve("alive.dat"));
        forAllObjectives(ObjectiveCriteria.DEATH_COUNT, owner, ScoreAccess::increment);
        save(dir.resolve("dead.dat"));
        var afterRestart = reopen(dir.resolve("dead.dat"));
        afterRestart.forAllObjectives(ObjectiveCriteria.DEATH_COUNT, afterRestart.owner, ScoreAccess::increment);
        afterRestart.save(dir.resolve("reopened.dat"));
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        new ScoreboardTrace().run(Path.of(args[0]));
    }
}
