import com.mojang.brigadier.CommandDispatcher;
import java.io.*;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.concurrent.TimeUnit;
import net.minecraft.SharedConstants;
import net.minecraft.commands.CommandSourceStack;
import net.minecraft.commands.Commands;
import net.minecraft.commands.arguments.NbtPathArgument;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.UUIDUtil;
import net.minecraft.core.component.DataComponents;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtUtils;
import net.minecraft.nbt.TagParser;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.commands.ListPlayersCommand;
import net.minecraft.server.commands.SaveAllCommand;
import net.minecraft.server.permissions.PermissionProviderCheck;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.enchantment.Enchantments;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.BarrelBlock;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;

public final class ConsoleClient {
    private static final Vec3 SPAWN = new Vec3(40.5, 64, 40.5);
    private static final String A = "ConsoleA", B = "ConsoleB";
    private final Path root;
    private final BufferedReader output;
    private final PrintWriter input;

    private ConsoleClient(Path root, Process server) {
        this.root = root;
        output = server.inputReader(StandardCharsets.UTF_8);
        input = new PrintWriter(server.outputWriter(StandardCharsets.UTF_8), true);
    }

    private static void check(boolean valid, String hint) {
        if (!valid) throw new AssertionError(hint);
    }

    private static void commandNodes() {
        var dispatcher = new CommandDispatcher<CommandSourceStack>();
        ListPlayersCommand.register(dispatcher);
        SaveAllCommand.register(dispatcher);
        var save = dispatcher.getRoot().getChild("save-all");
        var list = dispatcher.getRoot().getChild("list");
        check(save.getRequirement() instanceof PermissionProviderCheck<?> check
            && check.test().equals(Commands.LEVEL_OWNERS), "save-all requires owners");
        check(save.getCommand() != null && save.getChildren().size() == 1
            && save.getChild("flush").getCommand() != null, "save-all grammar");
        check(list.getCommand() != null && list.getChildren().size() == 1
            && list.getChild("uuids").getCommand() != null, "list grammar");
    }

    private void expect(String text) throws IOException {
        String actual = output.readLine();
        check(text.equals(actual), "expected " + text + ", got " + actual);
    }

    private String nameWithUuid(String name) {
        return Component.translatable("commands.list.nameAndId", name,
            Component.translationArg(UUIDUtil.createOfflinePlayerUUID(name))).getString();
    }

    private void list(boolean ids, String... online) throws IOException {
        input.println(ids ? "/list uuids" : "list");
        String names = String.join(", ", ids ? java.util.Arrays.stream(online)
            .map(this::nameWithUuid).toList() : java.util.List.of(online));
        expect(Component.translatable("commands.list.players", online.length, 4, names).getString());
    }

    private void save(boolean flush) throws IOException {
        input.println(flush ? "/save-all flush" : "save-all");
        expect(Component.translatable("commands.save.saving").getString());
        expect(Component.translatable("commands.save.success").getString());
    }

    private void advancement(LocalClient player, LocalClient observer, String id) throws Exception {
        var message = Component.translatable("chat.type.advancement.task", A,
            Component.literal("[").append(Component.translatable("advancements.story." + id + ".title")).append("]"));
        player.message(message.getString());
        observer.message(message.getString());
    }

    private void enchant(LocalClient player, LocalClient observer) throws Exception {
        player.give(36, Items.IRON_PICKAXE, 1);
        advancement(player, observer, "iron_tools");
        player.checkQuiet(490); // Drain the creative slot change before sending stdin.
        input.println("/enchant " + A + " unbreaking 3");
        var name = Component.translatable("enchantment.minecraft.unbreaking").append(" ")
            .append(Component.translatable("enchantment.level.3"));
        expect(Component.translatable("commands.enchant.success.single", name, A).getString());
        var slot = player.next(ClientboundContainerSetSlotPacket.class);
        var levels = slot.getItem().get(DataComponents.ENCHANTMENTS);
        check(slot.getContainerId() == 0 && slot.getSlot() == 36 && slot.getItem().is(Items.IRON_PICKAXE)
            && levels != null && levels.size() == 1 && levels.keySet().stream()
                .anyMatch(key -> key.is(Enchantments.UNBREAKING) && levels.getLevel(key) == 3),
            "console enchant did not update the player's tool");
        input.println("enchant " + A + " unbreaking");
        expect("World command failed: " + Component.translatable("commands.enchant.failed.incompatible",
            Component.translatable("item.minecraft.iron_pickaxe").getString()).getString());
        player.checkQuiet(492);
    }

    private void storage() throws Exception {
        String id = "fixture:chest";
        String first = "{obj:{\"a.b\":\"a  b\"},rows:[{n:3},{n:-5}],nums:[I;1,2,3]}";
        String added = "{obj:{k:2s}}";
        var expected = TagParser.parseCompoundFully(first).merge(TagParser.parseCompoundFully(added));
        String changed = Component.translatable("commands.data.storage.modified", id).getString();
        String unchanged = "World command failed: " + Component.translatable("commands.data.merge.failed").getString();
        input.println("data get storage " + id);
        expect(Component.translatable("commands.data.storage.query", id, NbtUtils.toPrettyComponent(new CompoundTag())).getString());
        for (var patch : java.util.List.of(first, added)) {
            input.println("/data merge storage " + id + " " + patch);
            expect(changed);
        }
        input.println("data merge storage " + id + " " + added);
        expect(unchanged);
        String key = "obj.'a.b'";
        input.println("data get storage " + id + " " + key);
        expect(Component.translatable("commands.data.storage.query", id,
            NbtUtils.toPrettyComponent(NbtPathArgument.NbtPath.of(key).get(expected).getFirst())).getString());
        input.println("data get storage " + id + " rows[-1].n 0.5");
        expect(Component.translatable("commands.data.storage.get", "rows[-1].n", id, "0.50", -3).getString());
        for (String path : java.util.List.of("nums[-2]", "rows[].n", "rows[].n")) {
            input.println("data remove storage " + id + " " + path);
            expect(NbtPathArgument.NbtPath.of(path).remove(expected) > 0 ? changed : unchanged);
        }
        input.println("data get storage " + id + " nums");
        expect(Component.translatable("commands.data.storage.query", id, NbtUtils.toPrettyComponent(expected.get("nums"))).getString());
        save(false);
        var contents = nbt(root.resolve("data/fixture/command_storage.dat"))
            .getCompoundOrEmpty("data").getCompoundOrEmpty("contents");
        check(expected.equals(contents.get("chest")), "saved command storage");
    }

    private void teams() throws IOException {
        // Finish before login so the later peer checks start with an empty board.
        var display = Component.translatable("chat.square_brackets", "Console team");
        input.println("/team add Test 'Console team'");
        expect(Component.translatable("commands.team.add.success", display).getString());
        input.println("team join Test");
        expect("World command failed: " + Component.translatable("permissions.requires.entity").getString());
        for (String name : java.util.List.of(B, A)) {
            input.println("team join Test " + name);
            expect(Component.translatable("commands.team.join.success.single", name, display).getString());
        }
        input.println("team list Test");
        expect(Component.translatable("commands.team.list.members.success", display, 2, A + ", " + B).getString());
        input.println("team leave " + A);
        expect(Component.translatable("commands.team.leave.success.single", A).getString());
        input.println("team leave " + A);
        expect(Component.translatable("commands.team.leave.success.multiple", 0).getString());
        input.println("team remove Test");
        expect(Component.translatable("commands.team.remove.success", display).getString());
        input.println("team list");
        expect(Component.translatable("commands.team.list.teams.empty").getString());
    }

    private Path profile(String name) {
        return root.resolve("players/data/" + UUIDUtil.createOfflinePlayerUUID(name) + ".dat");
    }

    static void setViewDistances(BufferedReader output, PrintWriter input) throws IOException {
        for (String type : java.util.List.of("view", "simulation")) {
            input.println("worlddistance " + type + " minecraft:overworld set 2");
            String expected = "Set " + type + " distance of level \"overworld\" to 2";
            String actual = output.readLine();
            check(expected.equals(actual), "expected " + expected + ", got " + actual);
        }
    }

    private static CompoundTag nbt(Path path) throws IOException {
        return NbtIo.readCompressed(path, NbtAccounter.create(1 << 20));
    }

    private void checkProfile(String name, double x, String id, int count, int slot) throws IOException {
        var player = nbt(profile(name));
        check(player.getListOrEmpty("Pos").getDoubleOr(0, -1) == x, "wrong saved position for " + name);
        var tps = player.getCompoundOrEmpty("TpsBar");
        check(!tps.getBooleanOr("enabled", false)
            && tps.getStringOr("placement", "BOSS_BAR").equals(name.equals(B) ? "ACTION_BAR" : "BOSS_BAR"),
            "regionbar placement for " + name + ": " + tps);
        var inv = player.getListOrEmpty("Inventory");
        var stack = inv.getCompoundOrEmpty(0);
        check(inv.size() == 1 && stack.getStringOr("id", "").equals("minecraft:" + id)
            && stack.getIntOr("count", 0) == count && (slot < 0 || stack.getIntOr("Slot", 0) == slot),
            "wrong inventory for " + name + ": " + inv);
    }

    private void checkWorld() throws IOException {
        var rules = nbt(root.resolve("data/minecraft/game_rules.dat")).getCompoundOrEmpty("data");
        check(rules.getBooleanOr("minecraft:keep_inventory", false), "missing game rule");
        var clocks = nbt(root.resolve("data/minecraft/world_clocks.dat"));
        check(clocks.getLongOr("rustolia:game_time", 0) > 0
            && clocks.getCompoundOrEmpty("data").getCompoundOrEmpty("minecraft:overworld")
                .getLongOr("total_ticks", 0) >= 47000, "wrong world clock");
        var items = nbt(root.resolve("rustolia.items.dat")).getListOrEmpty("Entities");
        var diamond = items.getCompoundOrEmpty(0).getCompoundOrEmpty("Item");
        check(items.size() == 1 && diamond.getStringOr("id", "").equals("minecraft:diamond")
            && diamond.getIntOr("count", 0) == 13, "ground snapshot");
    }

    static int port(BufferedReader output) throws IOException {
        String line;
        while ((line = output.readLine()) != null && !line.startsWith("Rustolia 26.3 |")) {
            Bootstrap.realStdoutPrintln("Host: " + line);
        }
        check(line != null, "no host address");
        return Integer.parseInt(line.split(" \\| ")[2].split(":")[1]);
    }

    private void visit() throws Exception {
        int port = port(output);
        setViewDistances(output, input);
        list(false);
        input.println("save-all bad");
        expect("list [uuids] | kick <targets> [reason] | transfer <hostname> [port] [players] | say <message> | status | version | setidletimeout <minutes> | save-on | save-off | save-all [flush] | stop");
        expect("tick query [target] | tick rate <tps> | tick pause|play|walk <target> | tick sprint <ticks> <target>");
        expect("target = global | server | <block-x> <block-z> | chunk <x> <z>");
        expect(String.join(" | ",
            "gamemode <mode> <targets>",
            "defaultgamemode <mode>",
            "place <feature|jigsaw|structure|template> ...",
            "particle <name> [pos] [delta speed count] [force|normal] [viewers]",
            "random <value|roll|reset> ...",
            "worldborder <get|set|add|center|damage|warning> ...",
            "tag <targets> <add|remove|list> [name]",
            "kill [targets]",
            "posteffect <add|remove|list|clear> <players> [posteffect]",
            "waypoint <list|modify> ...",
            "ride <target> <mount <vehicle>|dismount>",
            "rotate <target> <yaw pitch|facing ...>",
            "spectate <target> <player>",
            "swing <targets> [mainhand|offhand] [animation] [duration]",
            "damage <target> <amount> [damageType] [at <location>|by <entity> [from <cause>]]",
            "difficulty [peaceful|easy|normal|hard]",
            "summon <entity> [x y z [nbt]]",
            "tp <player> <destination|x y z>",
            "execute [as <player>|at <player>|in <dimension>] ... run <tp|spawnpoint|setworldspawn|forceload|fill|fillbiome|clone> ...",
            "spawnpoint <player|@a> [x y z [yaw pitch]]",
            "setworldspawn [x y z [yaw pitch]]",
            "clone [from <dimension>] <begin> <end> [to <dimension>] <destination> [strict] [replace|masked|filtered <filter>] [force|move|normal]",
            "fill <from> <to> <block> [replace [filter]|keep|outline|hollow|strict]",
            "fillbiome <from> <to> <biome> [replace <filter>]",
            "forceload <add|remove|query> [x z [x z]]",
            "forceload remove all",
            "spreadplayers <x> <z> <spreadDistance> <maxRange> [under <maxHeight>] <respectTeams> <targets>",
            "effect <give|clear> <player|@a> ...",
            "enchant <player> <enchantment> [level]",
            "experience <add|set|query> <player> ...",
            "xp <add|set|query> <player> ...",
            "clear <player> [item] [maxCount]",
            "give <player> <item> [count]",
            "seed",
            "locate structure <structure>",
            "locate biome <biome>",
            "time query <time|gametime|day>",
            "time set <time>",
            "stopwatch <create|query|restart|remove> <id> [scale]",
            "team <list|add|remove|join|leave|modify> ...",
            "bossbar <add|remove|list|set|get> ...",
            "scoreboard <objectives|players> ...",
            "regionbar <tps_bar|ram_bar> <players> [action_bar|boss_bar]",
            "trigger <objective> [add|set <value>]",
            "gamerule <rule> [value]",
            "weather <clear|rain|thunder> [duration]"));
        expect("data get <entity|block|storage> <target> [path] [scale] | data merge <entity|block|storage> <target> <compound> | data remove <entity|block|storage> <target> <path> | data modify <entity|block|storage> <target> <path> <set|merge|append|prepend|insert index> <value tag|from source [path]|string source [path] [start] [end]>");
        expect("item <replace|fill|override|modify> <entity|block> <target> <slots> <with item [count]|from source slots [modifier]|modifier>");
        expect("loot <give|insert|replace|spawn> <target> ... <fish|loot|kill|mine> ...");
        expect("attribute <target> <attribute> <get [scale]|base get [scale]|base set value|base reset|modifier add id value operation|modifier remove id|modifier value get id [scale]>");
        expect("reload-config | datapack list [enabled] | datapack reload");
        expect("workers <count> | profiler (spark)");
        expect("recipe <give|take> <player|@a> <recipe|*>");
        expect("playsound <sound> <source> <targets> [x y z] [volume] [pitch] [minVolume]");
        expect("stopsound <targets> [source|*] [sound]");
        expect("msg|tell|w <player|@a> <message>");
        expect("tellraw <player|@a> <message>");
        expect("title <player|@a> <clear|reset|title|subtitle|actionbar|times> ...");
        expect("advancement <grant|revoke> <player|@a> <only|from|until|through|everything> [advancement] [criterion]");
        check(!Files.exists(root.resolve("data/minecraft/world_clocks.dat")), "bad syntax wrote state");
        input.println("trigger Votes");
        expect("World command failed: " + Component.translatable("permissions.requires.player").getString());
        var easy = net.minecraft.world.Difficulty.EASY.getDisplayName();
        var normal = net.minecraft.world.Difficulty.NORMAL.getDisplayName();
        input.println("/difficulty");
        expect(Component.translatable("commands.difficulty.query", easy).getString());
        input.println("difficulty normal");
        expect(Component.translatable("commands.difficulty.success", normal).getString());
        input.println("difficulty normal");
        expect("World command failed: " + Component.translatable("commands.difficulty.failure", normal).getString());
        input.println("difficulty easy");
        expect(Component.translatable("commands.difficulty.success", easy).getString());
        teams();
        storage();
        input.println("stopwatch create console");
        expect(Component.translatable("commands.stopwatch.create.success", "minecraft:console").getString());
        input.println("/stopwatch restart console");
        expect(Component.translatable("commands.stopwatch.restart.success", "minecraft:console").getString());
        save(false);
        nbt(root.resolve("data/minecraft/world_clocks.dat"));
        var watches = nbt(root.resolve("data/minecraft/stopwatches.dat"))
            .getCompoundOrEmpty("data").getCompoundOrEmpty("stopwatches");
        check(watches.getLongOr("minecraft:console", -1) >= 0, "missing console stopwatch");
        input.println("stopwatch remove console");
        expect(Component.translatable("commands.stopwatch.remove.success", "minecraft:console").getString());
        try (Socket first = new Socket(); Socket second = new Socket()) {
            var a = new LocalClient(first, port, A, null);
            var ta = a.join(SPAWN);
            a.initialView(false);
            var b = new LocalClient(second, port, B, a);
            var tb = b.join(SPAWN);
            b.initialView(false);
            list(true); // no acknowledged poses yet
            save(true);
            check(!Files.exists(profile(A)) && !Files.exists(profile(B)), "saved unconfirmed pose");
            a.accept(ta);
            b.accept(tb);
            a.checkTabEntry(b);
            a.checkSpawn(b);
            b.checkTabEntry(a);
            b.checkSpawn(a);
            list(false, A, B);
            list(true, A, B);

            b.travel("tp 1576.5 64 40.5", new Vec3(1576.5, 64, 40.5), 2, 98, a);
            a.checkRemoval(b);
            input.println("regionbar tps_bar " + B + " action_bar");
            expect("Set TPS_BAR bar placement for " + B + " to action_bar");
            a.command("save-all flush");
            a.message("Unknown or incomplete command");
            check(!Files.exists(profile(A)), "a player checkpointed the server");
            a.command("gamerule keep_inventory true");
            check(a.next(ClientboundSystemChatPacket.class).content().getString().contains("keep_inventory"), "rule");
            a.command("time set 47000");
            a.message("Set the time to 47000");

            enchant(a, b);
            input.println("clear " + A + " iron_pickaxe 0");
            expect(Component.translatable("commands.clear.test.single", 1, A).getString());
            a.checkQuiet(494);
            a.give(36, Items.DIAMOND, 13);
            advancement(a, b, "mine_diamond");
            a.send(a.server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.DROP_ALL_ITEMS,
                BlockPos.ZERO, Direction.DOWN, 0));
            check(a.next(ClientboundSetPlayerInventoryPacket.class).contents().isEmpty(), "drop");
            a.itemSpawn(Items.DIAMOND, 13);
            a.give(9, Items.IRON_INGOT, 5);
            advancement(a, b, "smelt_iron");
            a.checkQuiet(502);
            b.give(9, Items.EMERALD, 4);
            b.click(0, -1, 9, 0, ContainerInput.PICKUP);
            var inv = b.next(ClientboundContainerSetContentPacket.class);
            check(inv.carriedItem().getCount() == 4, "empty cursor");

            // Force one player save to fail, without overwriting any file.
            Files.createDirectory(profile(A));
            input.println("/save-all");
            expect(Component.translatable("commands.save.saving").getString());
            check(output.readLine().startsWith("Saving failed:"), "reported false save success");
            Files.delete(profile(A));
            a.checkQuiet(511);
            b.checkQuiet(514);
            save(false);
            checkWorld();
            checkProfile(A, 40.5, "iron_ingot", 5, 9);
            checkProfile(B, 1576.5, "emerald", 4, -1);
            b.click(0, inv.stateId(), 10, 0, ContainerInput.PICKUP);
            var correction = b.next(ClientboundContainerSetSlotPacket.class);
            check(correction.getSlot() == 10 && correction.getItem().getCount() == 4, "checkpoint disturbed cursor");

            // A stream of edits can cross a save request on either side of a
            // packet boundary. Subsequent packets must continue to complete.
            for (int i = 0; i < 8; ++i) {
                a.command("setblock 42 64 40 " + ((i & 1) == 0 ? "stone" : "gold_block"));
            }
            save(true);
            for (int i = 0; i < 8; ++i) {
                a.checkUpdate(new BlockPos(42, 64, 40), (i & 1) == 0 ? Blocks.STONE : Blocks.GOLD_BLOCK);
                a.message("Changed the block at 42, 64, 40");
            }
            a.give(9, Items.IRON_INGOT, 8);
            a.checkQuiet(520);
            // Opening is owner-ticked and dirty. It has no immediate Anvil
            // write. The Rust half inspects the snapshot before close.
            var barrel = new BlockPos(42, 64, 41);
            a.command("setblock 42 64 41 barrel");
            a.checkUpdate(barrel, Blocks.BARREL);
            a.message("Changed the block at 42, 64, 41");
            var hit = new BlockHitResult(Vec3.atCenterOf(barrel), Direction.WEST, barrel, false);
            a.send(a.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 3));
            var open = a.next(ClientboundOpenScreenPacket.class);
            a.next(ClientboundContainerSetContentPacket.class);
            var opened = a.next(ClientboundBlockUpdatePacket.class);
            check(opened.getPos().equals(barrel) && opened.getBlockState().getValue(BarrelBlock.OPEN), "opening barrel");
            a.checkBlockAck(3);
            save(true);
            checkProfile(A, 40.5, "iron_ingot", 8, 9);
            checkProfile(B, 1576.5, "emerald", 4, 10);
            checkWorld();
            Files.copy(root.resolve("r.0.0.mca"), root.getParent().resolve("r.0.0.mca"));
            a.send(a.server, new ServerboundContainerClosePacket(open.getContainerId()));
            var closed = a.next(ClientboundBlockUpdatePacket.class);
            check(closed.getPos().equals(barrel) && !closed.getBlockState().getValue(BarrelBlock.OPEN), "closing barrel");
            list(false, A, B);
            a.checkQuiet(530);
            b.checkQuiet(535);
        }
        input.println("/stop");
    }

    public static void main(String[] args) throws Exception {
        var errors = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, error) -> error.printStackTrace(errors));
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        commandNodes();
        Path root = Path.of(args[2]).resolve("world");
        var process = new ProcessBuilder(args[0], "play", root.toString(), "0")
            .directory(new File(args[1])).redirectErrorStream(true).start();
        try {
            new ConsoleClient(root, process).visit();
            check(process.waitFor(15, TimeUnit.SECONDS) && process.exitValue() == 0, "shutdown");
        } finally {
            if (process.isAlive()) process.destroyForcibly().waitFor();
        }
        Bootstrap.realStdoutPrintln("TRACE console checkpoints verified");
    }
}
