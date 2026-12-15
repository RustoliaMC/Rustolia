import java.net.Socket;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Instant;
import java.util.BitSet;
import java.util.HashMap;
import java.util.List;
import java.util.Optional;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.NbtUtils;
import net.minecraft.network.chat.ChatType;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.LastSeenMessages;
import net.minecraft.network.chat.contents.TranslatableContents;
import net.minecraft.network.protocol.game.*;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.gamerules.GameRule;
import net.minecraft.world.level.gamerules.GameRuleMap;
import net.minecraft.world.level.gamerules.GameRules;
import net.minecraft.world.phys.Vec3;

public final class RuleClient {
    private static final Vec3 SPAWN = new Vec3(40.5, 64, 40.5);

    private static Path rulesFile(Path root) {
        return GameRuleMap.TYPE.id().withSuffix(".dat").resolveAgainst(root.resolve("data"));
    }

    private static void write(Path root, GameRules rules) throws Exception {
        var tag = new CompoundTag();
        tag.put("data", GameRules.codec(FeatureFlags.DEFAULT_FLAGS).encodeStart(NbtOps.INSTANCE, rules).getOrThrow());
        NbtUtils.addCurrentDataVersion(tag);
        var path = rulesFile(root);
        Files.createDirectories(path.getParent());
        NbtIo.writeCompressed(tag, path);
    }

    private static void compareSave(Path root, GameRules expected) throws Exception {
        var tag = NbtIo.readCompressed(rulesFile(root), NbtAccounter.uncompressedQuota());
        var fields = tag.getCompoundOrEmpty("data");
        var decoded = GameRules.codec(FeatureFlags.DEFAULT_FLAGS).parse(NbtOps.INSTANCE, fields).getOrThrow();
        if (!decoded.rules.equals(expected.rules) || fields.size() != expected.rules.size()) {
            throw new AssertionError("Rust game_rules.dat " + fields + " expected " + expected.rules);
        }
    }

    private static void queryAll(LocalClient peer, GameRules expected) throws Exception {
        var request = new ServerboundClientCommandPacket(ServerboundClientCommandPacket.Action.REQUEST_GAMERULE_VALUES);
        peer.send(peer.server, request);
        var packet = peer.next(ClientboundGameRuleValuesPacket.class);
        var values = new HashMap<ResourceKey<GameRule<?>>,String>();
        expected.availableRules().forEach(rule -> values.put(
            BuiltInRegistries.GAME_RULE.getResourceKey(rule).orElseThrow(), expected.getAsString(rule)));
        if (!values.equals(packet.values()) || values.size() != 58) {
            throw new AssertionError("Game rule values " + packet.values() + " expected " + values);
        }
    }

    private static void feedback(LocalClient peer, String kind, String rule, String value) throws Exception {
        var packet = peer.next(ClientboundSystemChatPacket.class);
        var key = "commands.gamerule." + kind;
        var expected = Component.translatable(key, rule, value).getString();
        if (packet.overlay() || !(packet.content().getContents() instanceof TranslatableContents text)
                || !text.getKey().equals(key) || !expected.equals(packet.content().getString())
                || (packet.content().getStyle().getColor() != null) != kind.equals("not_set")) {
            throw new AssertionError("Expected " + kind + " " + expected + ", got " + packet);
        }
    }

    private static void flag(LocalClient peer, ClientboundGameEventPacket.Type type, boolean enabled) throws Exception {
        var packet = peer.next(ClientboundGameEventPacket.class);
        if (packet.getEvent() != type || packet.getParam() != (enabled ? 1 : 0)) throw new AssertionError("Rule flag");
    }

    private static ServerboundSetGameRulePacket.Entry entry(String key, String value) {
        return new ServerboundSetGameRulePacket.Entry(ResourceKey.create(Registries.GAME_RULE, Identifier.parse(key)), value);
    }

    private static void updateExpected(GameRules rules) {
        rules.set(GameRules.KEEP_INVENTORY, true, null);
        rules.set(GameRules.IMMEDIATE_RESPAWN, true, null);
        rules.set(GameRules.REDUCED_DEBUG_INFO, true, null);
        rules.set(GameRules.LIMITED_CRAFTING, true, null);
        rules.set(GameRules.MAX_SNOW_ACCUMULATION_HEIGHT, 7, null);
        rules.set(GameRules.MOB_GRIEFING, false, null);
        rules.set(GameRules.ADVANCE_TIME, false, null);
    }

    private static void checkLogin(LocalClient peer, boolean changed) {
        var packet = peer.lastLogin;
        if (packet.showDeathScreen() == changed || packet.reducedDebugInfo() != changed
            || packet.doLimitedCrafting() != changed) throw new AssertionError("Login flags " + packet);
    }

    private static void first(int port, Path state) throws Exception {
        var expected = new GameRules(FeatureFlags.DEFAULT_FLAGS);
        write(state.resolve("defaults"), expected);
        try (var first = new Socket(); var second = new Socket()) {
            var a = new LocalClient(first, port, "RuleA", null);
            var initialA = a.join(SPAWN);
            a.initialView(false);
            var b = new LocalClient(second, port, "RuleB", a);
            var initialB = b.join(SPAWN);
            b.initialView(false);
            a.accept(initialA);
            b.accept(initialB);
            a.checkTabEntry(b);
            a.checkSpawn(b);
            b.checkTabEntry(a);
            b.checkSpawn(a);
            checkLogin(a, false);
            checkLogin(b, false);
            queryAll(a, expected);

            // Verify the standalone unsigned fallback without a JVM callback.
            a.send(a.server, new ServerboundChatPacket("hello 🌿", Instant.EPOCH, 0, Optional.empty(),
                new LastSeenMessages.Update(0, new BitSet(), (byte) 0)));
            a.unsignedChat("RuleA", ChatType.CHAT, "hello 🌿", "<RuleA> hello 🌿");
            b.unsignedChat("RuleA", ChatType.CHAT, "hello 🌿", "<RuleA> hello 🌿");

            a.command("gamerule keep_inventory");
            feedback(a, "query", "keep_inventory", "false");
            a.command("gamerule minecraft:keep_inventory true");
            feedback(a, "set", "keep_inventory", "true");
            b.command("gamerule keep_inventory true");
            feedback(b, "not_set", "keep_inventory", "true");

            a.command("gamerule immediate_respawn true");
            flag(a, ClientboundGameEventPacket.IMMEDIATE_RESPAWN, true);
            feedback(a, "set", "immediate_respawn", "true");
            flag(b, ClientboundGameEventPacket.IMMEDIATE_RESPAWN, true);

            b.send(b.server, new ServerboundSetGameRulePacket(List.of(
                entry("reduced_debug_info", "true"), entry("limited_crafting", "true"),
                entry("random_tick_speed", "-2"), entry("unknown", "no"),
                entry("max_snow_accumulation_height", "7"), entry("max_snow_accumulation_height", "9"),
                entry("mob_griefing", "false"))));
            for (var peer : List.of(a, b)) {
                if (peer.next(ClientboundEntityEventPacket.class).getEventId() != 22) throw new AssertionError("Debug on");
                flag(peer, ClientboundGameEventPacket.LIMITED_CRAFTING, true);
            }
            a.command("gamerule send_command_feedback false");
            a.command("gamerule block_drops");
            a.checkQuiet(400);
            a.command("gamerule send_command_feedback true");
            feedback(a, "set", "send_command_feedback", "true");
            a.expectedClockRate = b.expectedClockRate = 0.0f;
            a.command("gamerule advance_time false");
            feedback(a, "set", "advance_time", "false");
            a.command("time set 13000");
            a.message("Set the time to 13000");
            b.command("time query time");
            b.message("The time is 13000");
            updateExpected(expected);
            queryAll(a, expected);
            queryAll(b, expected);
            write(state.resolve("expected"), expected);
        }
    }

    private static void restart(int port, Path state) throws Exception {
        var expected = new GameRules(FeatureFlags.DEFAULT_FLAGS);
        updateExpected(expected);
        compareSave(state.resolve("world"), expected);
        try (var socket = new Socket()) {
            var peer = new LocalClient(socket, port, "RuleA", null);
            peer.expectedClockRate = 0.0f;
            peer.accept(peer.join(SPAWN));
            peer.initialView(false);
            checkLogin(peer, true);
            queryAll(peer, expected);
            peer.command("time query time");
            peer.message("The time is 13000");
            peer.command("gamerule immediate_respawn false");
            flag(peer, ClientboundGameEventPacket.IMMEDIATE_RESPAWN, false);
            feedback(peer, "set", "immediate_respawn", "false");
            peer.expectedClockRate = 1.0f;
            peer.command("gamerule advance_time true");
            feedback(peer, "set", "advance_time", "true");
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        int port = Integer.parseInt(args[0]);
        var root = Path.of(args[1]);
        if (args[2].equals("first")) first(port, root);
        else restart(port, root);
        Bootstrap.realStdoutPrintln("RULES VERIFIED " + args[2]);
    }
}
