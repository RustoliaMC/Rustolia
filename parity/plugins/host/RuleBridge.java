import io.papermc.paper.command.brigadier.CommandSourceStack;
import io.papermc.paper.event.world.WorldDifficultyChangeEvent;
import io.papermc.paper.event.world.WorldGameRuleChangeEvent;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.util.NullOps;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.gamerules.GameRule;
import net.minecraft.world.level.gamerules.GameRules;
import org.bukkit.Difficulty;
import org.bukkit.craftbukkit.CraftGameRule;
import org.bukkit.entity.Player;
import static java.lang.foreign.ValueLayout.*;

/** The Java registry supplies Bukkit identities, legacy wrappers, validation
 * and event objects. Live values and writes belong to Rust. */
final class RuleBridge {
    private final LiveHost host;
    private final List<GameRule<?>> keys = new ArrayList<>();
    private final Map<GameRule<?>, Integer> ids = new HashMap<>();
    private final MethodHandle read, set, difficulty;
    private final ThreadLocal<Difficulty> previous = new ThreadLocal<>();
    private final ThreadLocal<Boolean> settingDifficulty = new ThreadLocal<>();
    private final ThreadLocal<Boolean> settingRule = new ThreadLocal<>();
    final MemorySegment callback, difficultyCallback;

    RuleBridge(LiveHost host, SymbolLookup symbols, Arena arena) throws ReflectiveOperationException {
        this.host = host;
        var linker = Linker.nativeLinker();
        var key = linker.downcallHandle(symbols.findOrThrow("rustolia_live_rule_key"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT));
        read = linker.downcallHandle(symbols.findOrThrow("rustolia_live_rule_read"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT));
        set = linker.downcallHandle(symbols.findOrThrow("rustolia_live_rule_set"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
        difficulty = linker.downcallHandle(symbols.findOrThrow("rustolia_live_difficulty"),
            FunctionDescriptor.of(JAVA_INT));
        // Never assume the enum order matches the registry's iteration order.
        var defaults = new GameRules(FeatureFlags.DEFAULT_FLAGS);
        for (int i = 0; i < defaults.rules.size(); ++i) {
            var name = name(key, i);
            var rule = BuiltInRegistries.GAME_RULE.getValue(Identifier.withDefaultNamespace(name));
            if (rule == null || !defaults.rules.has(rule) || ids.put(rule, i) != null) {
                throw new IllegalStateException("Unrecognized Rust game rule " + name);
            }
            keys.add(rule);
        }
        if (!name(key, keys.size()).isEmpty()) throw new IllegalStateException("Unexpected extra Rust game rule");
        var descriptor = FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_INT);
        var method = MethodHandles.lookup().findVirtual(RuleBridge.class, "dispatch", descriptor.toMethodType());
        callback = linker.upcallStub(method.bindTo(this), descriptor, arena);
        var change = FunctionDescriptor.ofVoid(JAVA_INT, JAVA_INT, JAVA_INT);
        var notify = MethodHandles.lookup().findVirtual(RuleBridge.class, "difficultyChanged", change.toMethodType());
        difficultyCallback = linker.upcallStub(notify.bindTo(this), change, arena);
    }

    private static String name(MethodHandle key, int index) {
        try {
            var builder = new StringBuilder();
            for (int offset = 0; offset < 128; offset += 8) {
                long word = (long) key.invokeExact(index, offset);
                for (int shift = 56; shift >= 0; shift -= 8) {
                    char c = (char) ((word >>> shift) & 255);
                    if (c == 0) return builder.toString();
                    builder.append(c);
                }
            }
            throw new IllegalStateException("Invalid game rule key");
        } catch (Throwable ex) {
            throw new IllegalStateException(ex);
        }
    }

    private long dispatch(int sender, int index, int value) {
        if (!host.scheduler.enter()) return Long.MIN_VALUE;
        try {
            if (!host.scheduler.isGlobal()) throw new IllegalStateException("Off-owner game rule event");
            var rule = keys.get(index & 0xffff);
            var actor = sender < 0 ? null : host.onlinePlayers().stream()
                .filter(p -> p.getEntityId() == sender).findFirst().orElse(null);
            if (sender >= 0 && actor == null) return Long.MIN_VALUE;
            if (!PaperExtraEvents.listening(WorldGameRuleChangeEvent.getHandlerList())) return value;
            var world = host.worlds.world(index >>> 16);
            var event = PaperExtraEvents.worldGameRuleChange(host.manager, world,
                sender < 0 && !Boolean.TRUE.equals(settingRule.get()) ? org.bukkit.Bukkit.getConsoleSender() : actor,
                CraftGameRule.minecraftToBukkit(rule), decode(rule, value).toString());
            if (event == null) return value;
            if (event.isCancelled()) return Long.MIN_VALUE;
            return encode(rule.deserialize(event.getValue()).getOrThrow());
        } catch (Throwable ex) {
            host.failure.compareAndSet(null, ex);
            return Long.MIN_VALUE;
        } finally {
            host.scheduler.leave();
        }
    }

    private static Difficulty decodeDifficulty(int id) {
        var level = Difficulty.getByValue(id);
        if (level == null) throw new IllegalStateException("Unavailable difficulty " + id);
        return level;
    }

    private CommandSourceStack commandSource(Player actor) {
        var sender = actor == null ? org.bukkit.Bukkit.getConsoleSender() : actor;
        var location = actor == null ? host.blocks.world.getSpawnLocation() : actor.getLocation();
        return RustWorld.adapter(CommandSourceStack.class, (proxy, method, args) -> switch (method.getName()) {
            case "getSender" -> sender;
            case "getExecutor" -> actor;
            case "getLocation" -> location.clone();
            case "getPlayerOrThrow" -> {
                if (actor == null) throw net.minecraft.commands.CommandSourceStack.ERROR_NOT_PLAYER.create();
                yield actor;
            }
            case "getEntityOrThrow" -> {
                if (actor == null) throw net.minecraft.commands.CommandSourceStack.ERROR_NOT_ENTITY.create();
                yield actor;
            }
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }

    private void difficultyChanged(int sender, int old, int requested) {
        if (!host.scheduler.enter()) return;
        var outer = previous.get();
        try {
            if (!host.scheduler.isGlobal()) throw new IllegalStateException("Off-owner difficulty event");
            var actor = sender == -1 ? null : host.onlinePlayers().stream()
                .filter(p -> p.getEntityId() == sender).findFirst().orElseThrow();
            previous.set(decodeDifficulty(old));
            host.manager.callEvent(new WorldDifficultyChangeEvent(host.blocks.world,
                Boolean.TRUE.equals(settingDifficulty.get()) ? null : commandSource(actor),
                decodeDifficulty(requested)));
        } catch (Throwable ex) {
            host.failure.compareAndSet(null, ex);
        } finally {
            if (outer == null) previous.remove();
            else previous.set(outer);
            host.scheduler.leave();
        }
    }

    private static int encode(Object value) {
        return value instanceof Boolean b ? (b ? 1 : 0) : (Integer) value;
    }

    private static Object decode(GameRule<?> rule, int value) {
        if (rule.valueClass() == Boolean.class) return value != 0;
        return value;
    }

    private Object current(int dimension, GameRule<?> rule) throws Throwable {
        var index = ids.get(rule);
        if (index == null) throw new IllegalArgumentException("Unavailable game rule " + rule);
        long encoded = (long) read.invokeExact((dimension << 16) | index);
        if (encoded == Long.MIN_VALUE) throw new IllegalStateException("Game rule store is closed");
        return decode(rule, Math.toIntExact(encoded));
    }

    @SuppressWarnings({"unchecked", "rawtypes", "deprecation"})
    Object invoke(RustWorld world, int dimension, Method method, Object[] args) throws Throwable {
        var op = method.getName();
        if (op.equals("getDifficulty")) {
            var old = previous.get();
            if (old != null) return old;
            return world.isLive() ? decodeDifficulty((int) difficulty.invokeExact()) : world.fixtureDifficulty();
        }
        if (op.equals("setDifficulty")) {
            var level = (Difficulty) args[0];
            if (level == null) throw new IllegalArgumentException("Difficulty is required");
            var outer = settingDifficulty.get();
            settingDifficulty.set(true);
            try {
                int status = host.api.setDifficulty(dimension, level.getValue());
                if (!world.isLive()) {
                    world.fixtureDifficulty(level);
                    return null;
                }
                if (status == -2) throw new IllegalStateException("Difficulty changes require the global region owner");
                if (status != 0) throw new UnsupportedOperationException("Difficulty changes are unavailable");
            } finally {
                if (outer == null) settingDifficulty.remove();
                else settingDifficulty.set(outer);
            }
            return null;
        }
        if (op.equals("getGameRules")) return keys.stream().map(GameRule::id).toArray(String[]::new);
        boolean writing = op.startsWith("set");
        if (writing && !host.scheduler.isGlobal()) {
            throw new IllegalStateException("Cannot modify server settings off of the global region");
        }
        if (op.equals("getPVP")) return current(dimension, GameRules.PVP);
        if (op.equals("setPVP")) {
            apply(dimension, GameRules.PVP, args[0]);
            return null;
        }

        boolean legacy = method.getParameterTypes()[0] == String.class;
        if (args[0] == null) {
            if (op.equals("setGameRuleValue")) return false;
            if (legacy && op.equals("getGameRuleValue")) return null;
            throw new IllegalArgumentException("GameRule cannot be null");
        }
        if (op.equals("isGameRule") && args[0].equals("")) throw new IllegalArgumentException("Empty rule");
        @SuppressWarnings("removal")
        org.bukkit.GameRule bukkit = legacy
            ? org.bukkit.GameRule.getByName((String) args[0]) : (org.bukkit.GameRule) args[0];
        if (bukkit == null) {
            if (writing || op.equals("isGameRule")) return false;
            throw new IllegalArgumentException("Unknown game rule " + args[0]);
        }
        GameRule rule = CraftGameRule.bukkitToMinecraft(bukkit);
        if (op.equals("isGameRule")) return ids.containsKey(rule);
        if (op.equals("getGameRuleDefault")) return bukkit.getDefaultValue();
        if (!writing) {
            var value = current(dimension, rule);
            return legacy ? value.toString() : CraftGameRule.shimLegacyValue(value, bukkit);
        }

        if (!ids.containsKey(rule)) return false;
        Object value = args[1];
        if (legacy) {
            if (value == null) return false;
            value = rule.deserialize((String) value).getOrThrow();
        } else if (value == null) {
            throw new IllegalArgumentException("GameRule value cannot be null");
        } else if (bukkit instanceof CraftGameRule.LegacyGameRuleWrapper wrapper) {
            value = wrapper.getFromLegacyToModern().apply(value);
        }
        if (!rule.valueClass().isInstance(value)) throw new IllegalArgumentException("Incorrect value type");
        var result = rule.valueCodec().encodeStart(NullOps.INSTANCE, value);
        if (result.isError()) throw new IllegalArgumentException("Invalid value " + value);
        return apply(dimension, rule, value);
    }

    private boolean apply(int dimension, GameRule<?> rule, Object value) throws Throwable {
        // The native setter calls back synchronously before committing. Mark
        // this invocation so its event has the null sender specified for API writes.
        var outer = settingRule.get();
        settingRule.set(true);
        try {
            int result = (int) set.invokeExact((dimension << 16) | ids.get(rule), encode(value));
            if (result < 0) throw new IllegalStateException("Game rule write rejected");
            return result == 1;
        } finally {
            if (outer == null) settingRule.remove();
            else settingRule.set(outer);
        }
    }
}
