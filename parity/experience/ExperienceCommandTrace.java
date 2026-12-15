import java.io.PrintWriter;
import java.nio.file.Path;
import java.util.function.BiConsumer;
import java.util.function.BiPredicate;
import java.util.function.ToIntFunction;
import net.minecraft.SharedConstants;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.commands.ExperienceCommand;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.Entity;
import org.mockito.Answers;
import static org.mockito.Mockito.*;

/** Exercise the registered Type callbacks directly on a detached server player. */
public class ExperienceCommandTrace {
    private record Type(BiConsumer<ServerPlayer, Integer> add, BiPredicate<ServerPlayer, Integer> set,
                        ToIntFunction<ServerPlayer> query) {
        private static Object callback(Object type, String field) throws Exception {
            var f = type.getClass().getDeclaredField(field);
            f.setAccessible(true);
            return f.get(type);
        }

        @SuppressWarnings("unchecked")
        static Type read(String unit) throws Exception {
            var clazz = Class.forName(ExperienceCommand.class.getName() + "$Type");
            var key = clazz.getDeclaredField(unit);
            key.setAccessible(true);
            var type = key.get(null);
            return new Type((BiConsumer<ServerPlayer, Integer>)callback(type, "add"),
                            (BiPredicate<ServerPlayer, Integer>)callback(type, "set"),
                            (ToIntFunction<ServerPlayer>)callback(type, "query"));
        }
    }

    private final PrintWriter out;
    private final Type[] units = {Type.read("POINTS"), Type.read("LEVELS")};
    private final ServerPlayer player;
    private int score, first;

    private ExperienceCommandTrace(PrintWriter out) throws Exception {
        this.out = out;
        // Player.increaseScore uses Entity's shared data; retain its real signed addition.
        var data = mock(SynchedEntityData.class, call -> switch (call.getMethod().getName()) {
            case "get" -> score;
            case "set" -> { score = call.getArgument(1); yield null; }
            default -> Answers.RETURNS_DEFAULTS.answer(call);
        });
        player = mock(ServerPlayer.class, withSettings().stubOnly().defaultAnswer(call -> {
            String method = call.getMethod().getName();
            return switch (method) {
                case "giveExperiencePoints", "setExperiencePoints", "setExperienceLevels",
                     "getXpNeededForNextLevel", "increaseScore", "getScore" -> call.callRealMethod();
                case "giveExperienceLevels" -> {
                    call.callRealMethod();
                    int level = ((ServerPlayer)call.getMock()).experienceLevel;
                    // Tick zero suppresses actual sound I/O. Observe the first eligible step.
                    if (first == 0 && (int)call.getArgument(0) > 0 && level % 5 == 0) first = level;
                    yield null;
                }
                default -> Answers.RETURNS_DEFAULTS.answer(call);
            };
        }));
        var field = Entity.class.getDeclaredField("entityData");
        field.setAccessible(true);
        field.set(player, data);
    }

    private void row(int level, int unit, int action, int amount) {
        player.experienceLevel = level;
        player.experienceProgress = 0.625F;
        player.totalExperience = Integer.MAX_VALUE - 17;
        player.lastSentExp = player.totalExperience;
        score = Integer.MAX_VALUE - 5;
        first = 0;
        var type = units[unit];
        int result = 1;
        boolean accepted = true;
        switch (action) {
            case 0 -> type.add.accept(player, amount);
            case 1 -> accepted = type.set.test(player, amount);
            case 2 -> result = type.query.applyAsInt(player);
            default -> throw new AssertionError();
        }
        out.printf("%d %d %d %d %d %d %d %d %d %d %d %d%n", level, unit, action, amount,
            accepted ? 1 : 0, result, player.experienceLevel, Float.floatToRawIntBits(player.experienceProgress),
            player.totalExperience, score, player.lastSentExp == -1 ? 1 : 0, first);
    }

    private void run() {
        for (int level : new int[]{0, 1, 4, 5, 14, 15, 29, 30, 35, 22000, 238609311, 238609312, 477218607, Integer.MAX_VALUE}) {
            for (int unit = 0; unit < 2; ++unit) {
                row(level, unit, 2, 0);
                for (int amount : new int[]{-10000, -7, -1, 0, 1, 7, 12345}) row(level, unit, 0, amount);
                for (int amount : new int[]{0, 1, level, Integer.MAX_VALUE}) row(level, unit, 1, amount);
            }
            row(level, 1, 0, Integer.MAX_VALUE);
            row(level, 1, 0, Integer.MIN_VALUE);
            player.experienceLevel = level;
            int cost = player.getXpNeededForNextLevel();
            if (cost > 0) {
                row(level, 0, 1, cost - 1);
                row(level, 0, 1, cost);
            }
        }
        row(30, 0, 1, 70); // exactly the current progress, no forced packet
        row(0, 0, 0, Integer.MAX_VALUE);
        row(15, 0, 0, Integer.MIN_VALUE);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var out = new PrintWriter(Path.of(args[0]).toFile())) {
            new ExperienceCommandTrace(out).run();
        }
    }
}
