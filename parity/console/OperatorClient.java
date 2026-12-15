import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.mojang.brigadier.CommandDispatcher;
import com.mojang.brigadier.arguments.ArgumentType;
import com.mojang.brigadier.builder.ArgumentBuilder;
import com.mojang.brigadier.builder.LiteralArgumentBuilder;
import com.mojang.brigadier.builder.RequiredArgumentBuilder;
import com.mojang.brigadier.tree.CommandNode;
import io.canvasmc.canvas.commands.CanvasCommands;
import io.netty.buffer.Unpooled;
import java.io.*;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.concurrent.TimeUnit;
import java.util.stream.Collectors;
import net.minecraft.SharedConstants;
import net.minecraft.commands.*;
import net.minecraft.core.registries.Registries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.game.*;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.commands.*;
import net.minecraft.server.permissions.*;
import net.minecraft.server.players.NameAndId;
import net.minecraft.server.players.ServerOpList;
import net.minecraft.world.entity.EntityEvent;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.GameType;
import net.minecraft.world.phys.Vec3;

/** Compare the live host to the pinned operator file reader and permission checks.
 * Only inspect Java command registrations. No MinecraftServer runs here. */
public final class OperatorClient {
    private final CommandBuildContext context;
    private final CommandDispatcher<CommandSourceStack> commands = new CommandDispatcher<>();
    private final CommandDispatcher<CommandSourceStack> canvas = new CommandDispatcher<>();
    private static final Set<String> REGION_ROOTS = Set.of("canvas", "canvas:regionbar", "regionbar");
    private final Path ops;
    private final BufferedReader output;
    private final PrintWriter input;
    private final int port;
    private LocalClient first;
    private static final String GUEST = "Visitor";
    private static final List<String> USERS = List.of("Low", "Mod", "Master", "Admin", "Owner", GUEST);
    private static final Vec3 SPAWN = new Vec3(40.5, 64, 40.5);

    private OperatorClient(Path ops, Process server) throws IOException {
        this.ops = ops;
        output = server.inputReader(StandardCharsets.UTF_8);
        input = new PrintWriter(server.outputWriter(StandardCharsets.UTF_8), true);
        port = ConsoleClient.port(output);
        var registries = VanillaRegistries.createWorldLookup();
        context = Commands.createValidationContext(registries);
        CanvasCommands.INSTANCE.build(canvas, context);
        ClearInventoryCommands.register(commands, context);
        DifficultyCommand.register(commands);
        EffectCommands.register(commands, context);
        EnchantCommand.register(commands, context);
        ExperienceCommand.register(commands);
        GameModeCommand.register(commands);
        GameRuleCommand.register(commands, CommandBuildContext.simple(registries, FeatureFlags.DEFAULT_FLAGS));
        GiveCommand.register(commands, context);
        HelpCommand.register(commands);
        ListPlayersCommand.register(commands);
        SayCommand.register(commands);
        SeedCommand.register(commands, true);
        SetBlockCommand.register(commands, context);
        SetSpawnCommand.register(commands);
        SetWorldSpawnCommand.register(commands);
        BossBarCommands.register(commands, context);
        ScoreboardCommand.register(commands, context);
        StopwatchCommand.register(commands);
        SummonCommand.register(commands, context);
        TeamCommand.register(commands, context);
        TeleportCommand.register(commands);
        TimeCommand.register(commands, context);
        TriggerCommand.register(commands);
        WeatherCommand.register(commands);
        var admin = new CommandDispatcher<CommandSourceStack>();
        OpCommand.register(admin);
        DeOpCommands.register(admin);
        for (var root : admin.getRoot().getChildren()) {
            check(root.getRequirement() instanceof PermissionProviderCheck<?> p && p.test().equals(Commands.LEVEL_ADMINS),
                "wrong Java operator requirement");
        }
    }

    private static void check(boolean valid, String hint) {
        if (!valid) throw new AssertionError(hint);
    }

    private static void write(Path ops) throws IOException {
        var list = new JsonArray();
        int[] levels = {-8, 1, 2, 3, 11, 4};
        for (int i = 0; i < USERS.size(); i++) {
            String name = USERS.get(i);
            var user = NameAndId.createOffline(name.equals(GUEST) ? "DifferentUser" : name);
            var entry = new JsonObject();
            // A stale name still grants the authenticated UUID. An identical
            // name on a different UUID must never grant an operator level.
            new NameAndId(user.id(), name.equals("Mod") ? "PreviousMod" : name).appendTo(entry);
            entry.addProperty("level", levels[i]);
            entry.addProperty("bypassesPlayerLimit", name.equals("Owner"));
            list.add(entry);
        }
        Files.writeString(ops, list.toString());
    }

    private PermissionLevel reference(String name) throws IOException {
        var table = new ServerOpList(ops.toFile(), null);
        table.load();
        check(table.canBypassPlayerLimit(NameAndId.createOffline("Owner")), "lost bypass flag");
        var entry = table.get(NameAndId.createOffline(name));
        return entry == null ? PermissionLevel.ALL : entry.permissions().level();
    }

    private Set<String> expected(PermissionLevel level) {
        var result = new TreeSet<String>();
        result.add("spawn"); // Rustolia's local shortcut
        var permissions = LevelBasedPermissionSet.forLevel(level);
        var source = Commands.createCompilationContext(permissions);
        for (String name : REGION_ROOTS) {
            var node = canvas.getRoot().getChild(name);
            check(node != null && node.canUse(source) == Commands.LEVEL_ADMINS.check(permissions), "Canvas permission " + name);
            if (node.canUse(source)) result.add(name);
        }
        for (var root : commands.getRoot().getChildren()) {
            if (root.getRequirement() instanceof PermissionProviderCheck<?> p) {
                if (p.test().check(permissions)) result.add(root.getName());
            } else {
                check(Set.of("help", "list", "trigger").contains(root.getName()), "unexpected Java root " + root);
                result.add(root.getName());
            }
        }
        return result;
    }

    private void refresh(LocalClient client, PermissionLevel level) throws Exception {
        byte event = switch (level) {
            case ALL -> EntityEvent.PERMISSION_LEVEL_ALL;
            case MODERATORS -> EntityEvent.PERMISSION_LEVEL_MODERATORS;
            case GAMEMASTERS -> EntityEvent.PERMISSION_LEVEL_GAMEMASTERS;
            case ADMINS -> EntityEvent.PERMISSION_LEVEL_ADMINS;
            case OWNERS -> EntityEvent.PERMISSION_LEVEL_OWNERS;
        };
        var permission = client.next(ClientboundEntityEventPacket.class);
        var bytes = new FriendlyByteBuf(Unpooled.buffer());
        try {
            ClientboundEntityEventPacket.STREAM_CODEC.encode(bytes, permission);
            check(bytes.readInt() == client.lastLogin.playerId() && bytes.readByte() == event, "op level " + level);
        } finally {
            bytes.release();
        }
        var tree = client.next(ClientboundCommandsPacket.class);
        var root = tree.getRoot(context, new ClientboundCommandsPacket.NodeBuilder<Object>() {
            public ArgumentBuilder<Object, ?> createLiteral(String id) {
                return LiteralArgumentBuilder.literal(id);
            }
            public ArgumentBuilder<Object, ?> createArgument(String id, ArgumentType<?> type, Identifier suggestions) {
                return RequiredArgumentBuilder.argument(id, type);
            }
            public ArgumentBuilder<Object, ?> configure(ArgumentBuilder<Object, ?> input, boolean executable, boolean restricted) {
                if (input instanceof LiteralArgumentBuilder<?> literal && REGION_ROOTS.contains(literal.getLiteral())) {
                    check(restricted, "unrestricted Canvas node " + literal.getLiteral());
                }
                if (executable) input.executes(ignored -> 1);
                return input;
            }
        });
        var actual = root.getChildren().stream().map(CommandNode::getName).collect(Collectors.toSet());
        check(actual.equals(expected(level)), "tree " + level + ": " + actual + " vs " + expected(level));
    }

    private void exercise(LocalClient client, PermissionLevel level) throws Exception {
        client.send(client.server, new ServerboundCommandSuggestionPacket(277, "/"));
        var choices = client.next(ClientboundCommandSuggestionsPacket.class);
        var values = choices.suggestions().stream().map(item -> item.text()).collect(Collectors.toSet());
        check(choices.id() == 277 && values.equals(expected(level)), "suggestions " + values);
        client.command("help");
        var usage = client.next(ClientboundSystemChatPacket.class).content().getString();
        var roots = usage.lines().map(line -> line.split(" ")[0].substring(1)).collect(Collectors.toSet());
        var help = expected(level);
        help.removeAll(Set.of("canvas", "canvas:regionbar"));
        check(roots.equals(help), "usage " + roots);
        check(usage.lines().filter("/regionbar <tps_bar|ram_bar> [players] [action_bar|boss_bar]"::equals).count()
            == (help.contains("regionbar") ? 1 : 0), "regionbar usage");
        check(usage.lines().filter("/trigger <objective> [add|set <value>]"::equals).count() == 1, "trigger usage");

        if (!help.contains("regionbar")) {
            client.command("regionbar tps_bar @s action_bar");
            client.message("Unknown or incomplete command");
        }
        var req = new ServerboundClientCommandPacket(ServerboundClientCommandPacket.Action.REQUEST_GAMERULE_VALUES);
        if (!expected(level).contains("seed")) {
            for (var text : List.of("seed", "gamemode spectator", "tp ~ ~ ~", "gamerule keep_inventory true",
                    "stopwatch create hidden", "difficulty", "difficulty peaceful", "team list", "team add Hidden",
                    "scoreboard objectives list", "spawnpoint", "setworldspawn", "effect give @s haste", "enchant @s efficiency",
                    "experience add @s 1", "xp query @s points", "clear @s * 0")) {
                client.command(text);
                client.message("Unknown or incomplete command");
            }
            // Direct client packets must obey the same restrictions.
            client.send(client.server, new ServerboundChangeGameModePacket(GameType.SPECTATOR));
            client.send(client.server, req);
            var entry = new ServerboundSetGameRulePacket.Entry(
                ResourceKey.create(Registries.GAME_RULE, Identifier.parse("keep_inventory")), "true");
            client.send(client.server, new ServerboundSetGameRulePacket(List.of(entry)));
            client.send(client.server, new ServerboundCommandSuggestionPacket(200, "/gamemode s"));
            client.send(client.server, new ServerboundCommandSuggestionPacket(201, "/stopwatch r"));
            client.send(client.server, new ServerboundCommandSuggestionPacket(202, "/difficulty h"));
            client.send(client.server, new ServerboundCommandSuggestionPacket(203, "/team j"));
            client.send(client.server, new ServerboundCommandSuggestionPacket(204, "/xp add V"));
            client.send(client.server, new ServerboundCommandSuggestionPacket(205, "/experience q"));
            client.send(client.server, new ServerboundCommandSuggestionPacket(206, "/clear @s st"));
        } else {
            client.command("seed");
            client.message("Seed: [0]");
            client.command("difficulty");
            client.message(Component.translatable("commands.difficulty.query",
                net.minecraft.world.Difficulty.EASY.getDisplayName()).getString());
            client.command("team list");
            client.message(Component.translatable("commands.team.list.teams.empty").getString());
            client.send(client.server, req);
            var rules = client.next(ClientboundGameRuleValuesPacket.class);
            check("false".equals(rules.values().get(ResourceKey.create(Registries.GAME_RULE, Identifier.parse("keep_inventory")))),
                "game rule changed by non-op");
        }
        // Even level four does not grant the local console's commands.
        for (String forbidden : List.of("op Visitor", "deop Owner", "save-all")) {
            client.command(forbidden);
            client.message("Unknown or incomplete command");
        }
        client.checkQuiet(401);
    }

    private void operator(String name, boolean grant, boolean changed) throws IOException {
        String command = grant ? "op" : "deop";
        input.println("/" + command + " " + name);
        String key = "commands." + command + (changed ? ".success" : ".failed");
        String actual = output.readLine();
        check(Component.translatable(key, name).getString().equals(actual), "operator feedback " + actual);
    }

    private void visit(String name) throws Exception {
        try (Socket socket = new Socket()) {
            var client = new LocalClient(socket, port, name, first);
            if (first == null) first = client;
            client.lastLogin = client.next(ClientboundLoginPacket.class);
            client.initialState(GameType.CREATIVE);
            var level = reference(name);
            refresh(client, level);
            var teleport = client.checkPosition(SPAWN);
            client.initialView(false);
            client.accept(teleport);
            exercise(client, level);
            if (name.equals(GUEST)) {
                operator(name, true, true);
                level = reference(name);
                check(level == PermissionLevel.ADMINS, "op-permission-level");
                refresh(client, level);
                operator(name, true, false);
                exercise(client, level);
                client.switchMode(GameType.SURVIVAL, "Survival", false);
                client.switchMode(GameType.CREATIVE, "Creative", true);
                operator(name, false, true);
                check(reference(name) == PermissionLevel.ALL, "deop file");
                refresh(client, PermissionLevel.ALL);
                operator(name, false, false);
                exercise(client, PermissionLevel.ALL);
            }
        }
        long end = System.nanoTime() + TimeUnit.SECONDS.toNanos(5);
        do {
            input.println("list");
            String line = output.readLine();
            if (Component.translatable("commands.list.players", 0, 4, "").getString().equals(line)) return;
            check(line != null && line.endsWith(name), "disconnect " + line);
            Thread.sleep(10);
        } while (System.nanoTime() < end);
        throw new AssertionError("player did not leave");
    }

    public static void main(String[] args) throws Exception {
        var errors = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, error) -> error.printStackTrace(errors));
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Path config = Files.createDirectory(Path.of(args[2]).resolve("config-root"));
        Path ops = config.resolve("ops.json");
        write(ops);
        Files.writeString(Files.createDirectory(config.resolve("config")).resolve("canvas-server.yml"),
            "server-mod-name: Rustolia\n");
        // Visitor runs three permission checks (50 commands) in one burst. Commands issued
        // while an operator still count toward the throttle after deop.
        Files.writeString(config.resolve("server.properties"), "online-mode=false\ngamemode=creative\nop-permission-level=3\n"
            + "command-spam-threshold-seconds=55\n");
        var process = new ProcessBuilder(args[0], "play", Path.of(args[2]).resolve("world").toString(), "0", config.toString())
            .directory(new File(args[1])).redirectErrorStream(true).start();
        try {
            var test = new OperatorClient(ops, process);
            for (String name : USERS) test.visit(name);
            test.operator("OfflineGrant", true, true);
            check(test.reference("OfflineGrant") == PermissionLevel.ADMINS, "offline UUID");
            test.input.println("stop");
            check(process.waitFor(15, TimeUnit.SECONDS) && process.exitValue() == 0, "shutdown");
        } finally {
            if (process.isAlive()) process.destroyForcibly().waitFor();
        }
        Bootstrap.realStdoutPrintln("TRACE operator levels verified");
    }
}
