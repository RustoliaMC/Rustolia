import com.mojang.brigadier.CommandDispatcher;
import com.mojang.brigadier.StringReader;
import com.mojang.brigadier.arguments.DoubleArgumentType;
import com.mojang.brigadier.arguments.StringArgumentType;
import com.mojang.brigadier.builder.ArgumentBuilder;
import com.mojang.brigadier.context.CommandContext;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import com.mojang.brigadier.tree.ArgumentCommandNode;
import com.mojang.brigadier.tree.CommandNode;
import com.mojang.brigadier.tree.RootCommandNode;
import io.canvasmc.canvas.commands.CanvasCommands;
import io.canvasmc.canvas.subcommands.RegionBarSubCommand;
import io.canvasmc.canvas.world.RegionResourceBar;
import io.netty.buffer.Unpooled;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent.Cause;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Collection;
import java.util.List;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.commands.*;
import net.minecraft.commands.arguments.ComponentArgument;
import net.minecraft.commands.arguments.EntityArgument;
import net.minecraft.commands.arguments.GameModeArgument;
import net.minecraft.commands.arguments.IdentifierArgument;
import net.minecraft.commands.arguments.MessageArgument;
import net.minecraft.commands.arguments.ObjectiveArgument;
import net.minecraft.commands.arguments.ObjectiveCriteriaArgument;
import net.minecraft.commands.arguments.OperationArgument;
import net.minecraft.commands.arguments.ResourceArgument;
import net.minecraft.commands.arguments.ScoreHolderArgument;
import net.minecraft.commands.arguments.ScoreboardSlotArgument;
import net.minecraft.commands.arguments.TeamArgument;
import net.minecraft.commands.arguments.TeamColorArgument;
import net.minecraft.commands.arguments.blocks.BlockStateArgument;
import net.minecraft.commands.arguments.coordinates.BlockPosArgument;
import net.minecraft.commands.arguments.coordinates.Coordinates;
import net.minecraft.commands.arguments.coordinates.RotationArgument;
import net.minecraft.commands.arguments.coordinates.WorldCoordinates;
import net.minecraft.commands.arguments.item.ItemArgument;
import net.minecraft.commands.arguments.selector.EntitySelectorParser;
import net.minecraft.core.BlockPos;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.network.*;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.resources.Identifier;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.commands.*;
import net.minecraft.server.network.ServerCommandSuggestionsProvider;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagLoader;
import net.minecraft.server.permissions.PermissionSet;
import net.minecraft.server.permissions.LevelBasedPermissionSet;
import net.minecraft.util.Mth;
import net.minecraft.world.clock.WorldClocks;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.storage.LevelData;
import net.minecraft.world.phys.Vec2;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.scores.ScoreHolder;
import net.minecraft.world.scores.Scoreboard;
import net.minecraft.world.scores.Team;
import net.minecraft.world.scores.criteria.ObjectiveCriteria;

/** Inspect a filtered command dispatcher. Never execute commands or initialize a server. */
public final class CommandTrace {
    private static final Map<String, Integer> MARKERS = Map.of("minecraft:day", 1000, "minecraft:noon", 6000,
        "minecraft:night", 13000, "minecraft:midnight", 18000);

    private static CommandNode<CommandSourceStack> scoreboardTree(CommandNode<CommandSourceStack> root) {
        var scoreboard = root.createBuilder();
        for (var group : root.getChildren()) {
            var branch = group.createBuilder();
            var implemented = group.getName().equals("objectives")
                ? List.of("list", "add", "remove", "setdisplay")
                : List.of("list", "set", "get", "add", "remove", "reset", "enable", "operation");
            for (var action : group.getChildren()) {
                if (implemented.contains(action.getName())) branch.then(action);
            }
            scoreboard.then(branch);
        }
        return scoreboard.build();
    }

    private static void timeChildren(ArgumentBuilder<CommandSourceStack, ?> branch,
            CommandNode<CommandSourceStack> source, String mode, HolderLookup.Provider lookup, boolean selected) {
        if (!mode.equals("query")) {
            var set = source.getChild("set");
            // The compilation source has no level or live clock manager.
            branch.then(set.createBuilder().then(set.getChild("time"))
                .then(Commands.argument("timemarker", IdentifierArgument.id()).suggests((ctx, builder) -> {
                    var clock = selected ? ResourceArgument.getClock(ctx, "clock").key() : WorldClocks.OVERWORLD;
                    var markers = MARKERS.keySet().stream().filter(id -> clock.equals(WorldClocks.OVERWORLD));
                    return SharedSuggestionProvider.suggestResource(markers.map(Identifier::parse), builder);
                }).executes(c -> 1)));
            for (String verb : List.of("add", "pause", "resume", "rate")) branch.then(source.getChild(verb));
        }
        if (!mode.equals("set")) {
            var query = source.getChild("query");
            var timeline = (ArgumentCommandNode<CommandSourceStack, ?>) query.getChild("timeline");
            var queryBranch = query.createBuilder().then(query.getChild("time"))
                .then(timeline.createBuilder().suggests((ctx, builder) -> {
                    var clock = selected ? ResourceArgument.getClock(ctx, "clock").key() : WorldClocks.OVERWORLD;
                    var timelines = lookup.lookupOrThrow(Registries.TIMELINE).listElements()
                        .filter(entry -> entry.value().clock().is(clock))
                        .map(entry -> entry.key().identifier());
                    return SharedSuggestionProvider.suggestResource(timelines, builder);
                }).then(timeline.getChild("repetition")));
            if (!selected) queryBranch.then(query.getChild("gametime"));
            branch.then(queryBranch);
        }
    }

    // Clone only the branches implemented by the local creative world. Keep
    // each actual command's requirements, argument types and executable flags.
    private static CommandDispatcher<CommandSourceStack> filter(RootCommandNode<CommandSourceStack> source, String mode, List<String> summonable, HolderLookup.Provider lookup) {
        var dispatcher = new CommandDispatcher<CommandSourceStack>();
        if (mode.equals("empty")) return dispatcher;
        var root = dispatcher.getRoot();
        if (mode.equals("experience")) {
            root.addChild(source.getChild("experience"));
            root.addChild(source.getChild("xp"));
            return dispatcher;
        }
        if (mode.equals("scoreboard")) {
            root.addChild(scoreboardTree(source.getChild(mode)));
            return dispatcher;
        }
        if (mode.equals("bossbar") || mode.equals("trigger") || mode.equals("stopwatch") || mode.equals("difficulty") || mode.equals("team") || mode.equals("clear")
                || mode.equals("spawnpoint") || mode.equals("setworldspawn") || mode.equals("effect") || mode.equals("enchant") || mode.equals("give")) {
            root.addChild(source.getChild(mode));
            return dispatcher;
        }
        if (mode.equals("all")) root.addChild(source.getChild("bossbar"));
        if (mode.equals("all") || mode.equals("regionbar")) {
            // Advertise only the implemented branch of the real Canvas root.
            var canvas = source.getChild("canvas");
            root.addChild(canvas.createBuilder().then(canvas.getChild("regionbar")).build());
            root.addChild(source.getChild("canvas:regionbar"));
            if (mode.equals("regionbar")) {
                root.addChild(source.getChild("regionbar"));
                return dispatcher;
            }
        }
        if (mode.equals("all")) {
            root.addChild(source.getChild("clear"));
            root.addChild(source.getChild("difficulty"));
            root.addChild(source.getChild("effect"));
            root.addChild(source.getChild("enchant"));
            root.addChild(source.getChild("experience"));
            root.addChild(source.getChild("gamemode"));
            // GameRuleMap.keySet has unspecified order. Normalize the
            // unqualified/qualified pairs while keeping actual Java nodes.
            var rules = source.getChild("gamerule");
            var canonical = rules.createBuilder();
            rules.getChildren().stream().map(CommandNode::getName).filter(id -> !id.contains(":")).sorted()
                .forEach(id -> canonical.then(rules.getChild(id)).then(rules.getChild("minecraft:" + id)));
            root.addChild(canonical.build());
            root.addChild(source.getChild("give"));
            root.addChild(source.getChild("help").createBuilder().build());
            root.addChild(source.getChild("list"));
            root.addChild(source.getChild("regionbar"));
            root.addChild(source.getChild("say"));
            root.addChild(scoreboardTree(source.getChild("scoreboard")));
            root.addChild(source.getChild("seed"));
            var block = source.getChild("setblock");
            var pos = block.getChild("pos");
            root.addChild(block.createBuilder().then(pos.createBuilder()
                .then(pos.getChild("block").createBuilder().build())).build());
            root.addChild(source.getChild("setworldspawn"));
        }
        if (mode.equals("all") || mode.equals("travel")) {
            dispatcher.register(Commands.literal("spawn").executes(c -> 1));
            if (mode.equals("all")) {
                root.addChild(source.getChild("spawnpoint"));
                root.addChild(source.getChild("stopwatch"));
                var summon = source.getChild("summon");
                var entity = (ArgumentCommandNode<CommandSourceStack, ?>) summon.getChild("entity");
                root.addChild(summon.createBuilder().then(entity.createBuilder()
                    .suggests((ctx, builder) -> SharedSuggestionProvider.suggestResource(
                        BuiltInRegistries.ENTITY_TYPE.stream().filter(type -> type.isEnabled(FeatureFlags.DEFAULT_FLAGS)
                            && type.canSummon() && summonable.contains(EntityType.getKey(type).toString())),
                        builder, EntityType::getKey, EntityType::getDescription))
                    .then(entity.getChild("pos"))).build());
                root.addChild(source.getChild("team"));
            }
            var teleport = source.getChild("teleport");
            var targets = teleport.getChild("targets");
            var filtered = teleport.createBuilder()
                .then(teleport.getChild("location"))
                .then(teleport.getChild("destination"))
                .then(targets.createBuilder().then(targets.getChild("location").createBuilder())
                    .then(targets.getChild("destination")))
                .build();
            root.addChild(filtered);
            dispatcher.register(Commands.literal("tp").requires(source.getChild("tp").getRequirement()).redirect(filtered));
        }
        if (!mode.equals("travel")) {
            var time = source.getChild("time");
            var filtered = time.createBuilder();
            timeChildren(filtered, time, mode, lookup, false);
            var of = time.getChild("of");
            var clock = of.getChild("clock");
            var selected = clock.createBuilder();
            timeChildren(selected, clock, mode, lookup, true);
            filtered.then(of.createBuilder().then(selected));
            root.addChild(filtered.build());
        }
        if (mode.equals("all")) {
            root.addChild(source.getChild("trigger"));
            root.addChild(source.getChild("weather"));
            root.addChild(source.getChild("xp"));
        }
        return dispatcher;
    }

    // The compilation source has no MinecraftServer. Supply the saved IDs
    // to the same resource matcher only where StopwatchCommand requests them.
    // Packet trees and argument parses use the unmodified registered nodes.
    private static CommandNode<CommandSourceStack> stopwatchSuggestions(
            CommandNode<CommandSourceStack> node, List<Identifier> ids) {
        var builder = node.createBuilder();
        if (node instanceof ArgumentCommandNode<CommandSourceStack, ?> arg
                && arg.getCustomSuggestions() == StopwatchCommand.SUGGEST_STOPWATCHES) {
            builder = arg.createBuilder().suggests((ctx, out) -> SharedSuggestionProvider.suggestResource(ids, out));
        }
        for (var child : node.getChildren()) builder.then(stopwatchSuggestions(child, ids));
        return builder.build();
    }

    private static StringReader reader(String input) {
        var reader = new StringReader(input);
        if (reader.canRead() && reader.peek() == '/') reader.skip();
        return reader;
    }

    // The compilation source has no scoreboard or roster. Supply fixed
    // names to the same matchers. The caller has two unlocked triggers,
    // one locked and one absent. Other targets have no trigger scores.
    private static CommandNode<CommandSourceStack> nameSuggestions(
            CommandNode<CommandSourceStack> node, List<String> storedNames, List<String> players, CommandBuildContext build) {
        var builder = node.createBuilder();
        if (node instanceof ArgumentCommandNode<CommandSourceStack, ?> arg
                && arg.getCustomSuggestions() == BossBarCommands.SUGGEST_BOSS_BAR) {
            builder = arg.createBuilder().suggests((ctx, out) ->
                SharedSuggestionProvider.suggestResource(storedNames.stream().map(Identifier::parse), out));
        } else if (node instanceof ArgumentCommandNode<CommandSourceStack, ?> arg
                && arg.getType() instanceof ObjectiveArgument && arg.getCustomSuggestions() != null) {
            builder = arg.createBuilder().suggests((ctx, out) -> {
                var nodes = ctx.getNodes();
                if (nodes.getFirst().getNode().getName().equals("trigger")) {
                    return SharedSuggestionProvider.suggest(List.of("Vote", "Round_Ready"), out);
                }
                var target = nodes.get(3).getRange().get(ctx.getInput());
                return SharedSuggestionProvider.suggest(target.equals("@s")
                    ? List.of("Locked", "Missing") : List.of("Vote", "Round_Ready", "Locked", "Missing"), out);
            });
        } else if (node instanceof ArgumentCommandNode<CommandSourceStack, ?> arg
                && (arg.getType() instanceof TeamArgument || arg.getType() instanceof ObjectiveArgument)) {
            builder = arg.createBuilder().suggests((ctx, out) -> SharedSuggestionProvider.suggest(storedNames, out));
        } else if (node instanceof ArgumentCommandNode<CommandSourceStack, ?> arg
                && arg.getType() instanceof ResourceArgument<?> && (arg.getName().equals("effect") || arg.getName().equals("enchantment"))) {
            // The compilation source lacks server.registryAccess(). Supply
            // the vanilla lookup to the same SharedSuggestionProvider call.
            HolderLookup<?> registry = arg.getName().equals("effect")
                ? build.lookupOrThrow(Registries.MOB_EFFECT) : build.lookupOrThrow(Registries.ENCHANTMENT);
            builder = arg.createBuilder().suggests((ctx, out) -> {
                ctx.getSource().suggestRegistryElements(registry,
                    SharedSuggestionProvider.ElementSuggestionType.ELEMENTS, out, value -> true);
                return out.buildFuture();
            });
        } else if (node instanceof ArgumentCommandNode<CommandSourceStack, ?> arg
                && (arg.getType() instanceof EntityArgument || arg.getType() instanceof ScoreHolderArgument)) {
            builder = arg.createBuilder().suggests((ctx, out) -> {
                var input = new StringReader(out.getInput());
                input.setCursor(out.getStart());
                var parser = new EntitySelectorParser(input, true);
                try {
                    parser.parse();
                } catch (CommandSyntaxException incomplete) {
                    // Like EntityArgument, ask the parser for completions on partial input.
                }
                return parser.fillSuggestions(out, names -> SharedSuggestionProvider.suggest(players, names));
            });
        }
        for (var child : node.getChildren()) builder.then(nameSuggestions(child, storedNames, players, build));
        return builder.build();
    }

    // Resolve both spawn commands against the same source. Vec2 is pitch, yaw.
    private static String spawnpoint(CommandContext<CommandSourceStack> context, String name, String end) {
        var source = context.getSource().withRotation(new Vec2(-17.5F, 175.25F));
        BlockPos pos;
        try {
            pos = end.equals("pos") || end.equals("rotation")
                ? BlockPosArgument.getSpawnablePos(context, "pos") : BlockPos.containing(source.getPosition());
        } catch (CommandSyntaxException outsideBounds) {
            return "invalid";
        }
        var rotation = end.equals("rotation") ? RotationArgument.getRotation(context, "rotation") : WorldCoordinates.ZERO_ROTATION;
        var angles = rotation.getRotation(source);
        if (name.equals("setworldspawn")) {
            var spawn = LevelData.RespawnData.of(Level.OVERWORLD, pos, angles.y, angles.x);
            return name + " " + pos.getX() + " " + pos.getY() + " " + pos.getZ() + " "
                + Integer.toHexString(Float.floatToRawIntBits(spawn.yaw())) + " "
                + Integer.toHexString(Float.floatToRawIntBits(spawn.pitch()));
        }
        String target = end.equals("spawnpoint") ? "<self>" : context.getNodes().get(1).getRange().get(context.getInput());
        float yaw = Mth.wrapDegrees(angles.y);
        float pitch = Mth.clamp(angles.x, -90.0F, 90.0F);
        return "spawnpoint " + target + " " + pos.getX() + " " + pos.getY() + " " + pos.getZ() + " "
            + Integer.toHexString(Float.floatToRawIntBits(yaw)) + " " + Integer.toHexString(Float.floatToRawIntBits(pitch));
    }

    private static String scoreboard(CommandContext<CommandSourceStack> context) {
        var path = context.getNodes();
        String group = path.get(1).getNode().getName();
        String action = path.get(2).getNode().getName();
        String result = "scoreboard " + group + " " + action;
        for (var arg : path.subList(3, path.size())) {
            String key = arg.getNode().getName();
            result += " " + switch (key) {
                case "objective", "targetObjective", "sourceObjective" -> StringArgumentType.getString(context, key);
                case "criteria" -> ObjectiveCriteriaArgument.getCriteria(context, key).getName();
                case "displayName" -> ComponentArgument.getRawComponent(context, key).getString();
                case "slot" -> ScoreboardSlotArgument.getDisplaySlot(context, key).getSerializedName();
                case "target", "targets", "source", "operation" -> arg.getRange().get(context.getInput());
                case "score" -> context.getArgument(key, Integer.class).toString();
                default -> throw new AssertionError(key);
            };
        }
        return result;
    }

    // Exercise OperationArgument against independent ScoreAccess rows without
    // a server. The region and permission checks live in ScoreboardCommand.
    private static void operations(Path dir) throws Exception {
        var board = new Scoreboard();
        var dummy = ObjectiveCriteria.DUMMY;
        var objective = board.addObjective("points", dummy, net.minecraft.network.chat.Component.literal("points"),
            dummy.getDefaultRenderType(), false, null);
        var a = board.getOrCreatePlayerScore(ScoreHolder.forNameOnly("Alice"), objective);
        var b = board.getOrCreatePlayerScore(ScoreHolder.forNameOnly("Bob"), objective);
        var trace = new StringBuilder();
        int[] values = {Integer.MIN_VALUE, -13, -5, -1, 0, 5, 13, Integer.MAX_VALUE};
        for (var symbol : List.of("=", "+=", "-=", "*=", "/=", "%=", "<", ">", "><")) {
            var operation = OperationArgument.operation().parse(new StringReader(symbol));
            for (int left : values) for (int right : values) {
                a.set(left);
                b.set(right);
                trace.append(symbol).append(' ').append(left).append(' ').append(right).append(' ');
                try {
                    operation.apply(a, b);
                    trace.append(a.get()).append(' ').append(b.get());
                } catch (CommandSyntaxException error) {
                    if (!error.getMessage().equals("Cannot divide by zero")) throw error;
                    trace.append("div0");
                }
                trace.append('\n');
            }
        }
        Files.writeString(dir.resolve("operations"), trace);
    }

    private static String regionbar(CommandContext<CommandSourceStack> context) throws Exception {
        var path = context.getNodes();
        var end = path.getLast().getNode().getName();
        // RegionBarSubCommand parses the bar type in its executor. Invoke
        // that conversion independently without scheduling a player task.
        var parse = RegionBarSubCommand.class.getDeclaredMethod("parse", String.class);
        parse.setAccessible(true);
        String command;
        try {
            command = "regionbar " + parse.invoke(null, StringArgumentType.getString(context, "type"));
        } catch (java.lang.reflect.InvocationTargetException e) {
            if (e.getCause() instanceof CommandSyntaxException) return "invalid";
            throw e;
        }
        if (end.equals("type")) return command;
        var player = path.get(path.size() - (end.equals("players") ? 1 : 2));
        command += " " + player.getRange().get(context.getInput());
        if (end.equals("players")) return command;
        try {
            return command + " " + RegionResourceBar.Placement.valueOf(
                StringArgumentType.getString(context, "placement").toUpperCase(java.util.Locale.ROOT));
        } catch (IllegalArgumentException e) {
            return "invalid";
        }
    }

    private static String bossbar(CommandContext<CommandSourceStack> context) {
        var path = context.getNodes();
        String action = path.get(1).getNode().getName();
        if (action.equals("list")) return "bossbar list";
        String command = "bossbar " + action + " " + IdentifierArgument.getId(context, "id");
        if (action.equals("remove")) return command;
        if (action.equals("add")) return command + " " + ComponentArgument.getRawComponent(context, "name").getString();
        String field = path.get(3).getNode().getName();
        command += " " + field;
        if (path.size() == 4) return command;
        return command + " " + switch (field) {
            case "name" -> ComponentArgument.getRawComponent(context, "name").getString();
            case "color", "style" -> path.getLast().getNode().getName();
            case "max", "value" -> context.getArgument(field, Integer.class).toString();
            case "visible" -> context.getArgument(field, Boolean.class).toString();
            case "players" -> path.getLast().getRange().get(context.getInput());
            default -> throw new AssertionError(field);
        };
    }

    private static String team(CommandContext<CommandSourceStack> context) {
        var path = context.getNodes();
        String action = path.get(1).getNode().getName();
        String end = path.getLast().getNode().getName();
        String command = "team " + action;
        if (path.size() == 2) return command;
        if (!action.equals("leave")) command += " " + StringArgumentType.getString(context, "team");
        if (end.equals("team")) return command;
        // Resolving a ScoreHolder requires a live server. Keep its parsed
        // range, just as the Rust dispatcher does before player lookup.
        if (end.equals("members")) return command + " " + path.getLast().getRange().get(context.getInput());
        if (action.equals("add")) return command + " " + ComponentArgument.getRawComponent(context, "displayName").getString();
        String option = path.get(3).getNode().getName();
        String value = switch (option) {
            case "displayName", "prefix", "suffix" -> ComponentArgument.getRawComponent(context, option).getString();
            case "color" -> end.equals("reset") ? "reset" : Integer.toString(TeamColorArgument.getTeamColor(context, "value").ordinal());
            case "friendlyFire", "seeFriendlyInvisibles" -> context.getArgument("allowed", Boolean.class).toString();
            case "nametagVisibility", "deathMessageVisibility" -> Integer.toString(
                java.util.Arrays.stream(Team.Visibility.values()).filter(v -> v.name.equals(end)).findFirst().orElseThrow().id);
            case "collisionRule" -> Integer.toString(
                java.util.Arrays.stream(Team.CollisionRule.values()).filter(v -> v.name.equals(end)).findFirst().orElseThrow().id);
            default -> throw new AssertionError(option);
        };
        return command + " " + option + " " + value;
    }

    // The validation context fabricates empty tags for unknown names. Use
    // the vanilla pack's actual item tag lookup for ItemPredicateArgument.
    private static CommandBuildContext itemContext() throws Exception {
        var registries = RegistryLayer.createRegistryAccess().getLayer(RegistryLayer.STATIC);
        try (var resources = new MultiPackResourceManager(PackType.SERVER_DATA,
                List.of(ServerPacksSource.createVanillaPackSource().fullResources()))) {
            var tags = TagLoader.loadTagsForExistingRegistries(resources, registries, Cause.INITIAL);
            var lookup = HolderLookup.Provider.create(TagLoader.buildUpdatedLookups(registries, tags).stream());
            return CommandBuildContext.simple(lookup, FeatureFlags.DEFAULT_FLAGS);
        }
    }

    private static String parse(CommandDispatcher<CommandSourceStack> dispatcher, CommandSourceStack source, String input) throws Exception {
        var parsed = dispatcher.parse(reader(input), source);
        var last = parsed.getContext().getLastChild();
        if (parsed.getReader().canRead() || last.getCommand() == null) return "invalid";
        var context = last.build(input);
        String name = parsed.getContext().getNodes().getFirst().getNode().getName();
        String end = last.getNodes().getLast().getNode().getName();
        return switch (name) {
            case "canvas", "canvas:regionbar", "regionbar" -> regionbar(context);
            case "bossbar" -> bossbar(context);
            case "give" -> {
                String target = context.getNodes().get(1).getRange().get(input);
                var item = ItemArgument.getItem(context, "item");
                if (!item.components().isEmpty()) throw new AssertionError("Expected default /give item components");
                int count = end.equals("count") ? context.getArgument("count", Integer.class) : 1;
                // GiveCommand applies this separate limit after Brigadier has
                // accepted the count, before scheduling any player writes.
                var prototype = item.createItemStack(1);
                if (count > prototype.getMaxStackSize() * GiveCommand.MAX_ALLOWED_ITEMSTACKS) yield "invalid";
                yield "give " + target + " " + item.item().getRegisteredName() + " " + count;
            }
            case "clear" -> {
                var path = context.getNodes();
                String target = path.size() > 1 ? path.get(1).getRange().get(input) : "@s";
                // The parsed predicate is opaque. Keep its validated token
                // for the supported exact-item, tag and wildcard forms.
                String item = path.size() > 2 ? path.get(2).getRange().get(input) : "*";
                if (item.endsWith("[]")) item = item.substring(0, item.length() - 2);
                if (item.startsWith("#")) item = "#" + Identifier.parse(item.substring(1));
                else if (!item.equals("*")) item = Identifier.parse(item).toString();
                int max = end.equals("maxCount") ? context.getArgument("maxCount", Integer.class) : -1;
                yield "clear " + target + " " + item + " " + max;
            }
            case "experience", "xp" -> {
                // Redirected contexts start at the action, skipping the alias.
                var path = context.getNodes();
                int first = name.equals("xp") ? 0 : 1;
                String action = path.get(first).getNode().getName();
                String target = path.get(first + 1).getRange().get(context.getInput());
                String amount = action.equals("query") ? "" : " " + context.getArgument("amount", Integer.class);
                String unit = end.equals("amount") ? "points" : end;
                yield "experience " + action + " " + target + amount + " " + unit;
            }
            case "effect" -> {
                var path = context.getNodes();
                String target = path.size() > 2 ? path.get(2).getRange().get(input) : "@s";
                if (path.size() < 4) yield "effect clear " + target;
                var holder = ResourceArgument.getMobEffect(context, "effect");
                var effect = holder.key().identifier();
                if (path.get(1).getNode().getName().equals("clear")) yield "effect clear " + target + " " + effect;
                Integer seconds = null;
                if (path.size() > 4) seconds = path.get(4).getNode().getName().equals("infinite")
                    ? -1 : context.getArgument("seconds", Integer.class);
                int amplifier = path.size() > 5 ? context.getArgument("amplifier", Integer.class) : 0;
                boolean hidden = end.equals("hideParticles") && context.getArgument("hideParticles", Boolean.class);
                var duration = EffectCommands.class.getDeclaredMethod("computeDurationInTicks",
                    Integer.class, net.minecraft.world.effect.MobEffect.class);
                duration.setAccessible(true);
                int ticks = (Integer) duration.invoke(null, seconds, holder.value());
                yield "effect give " + target + " " + effect + " " + (seconds == null ? "default" : seconds)
                    + " " + amplifier + " " + hidden + " " + ticks;
            }
            case "enchant" -> {
                var target = context.getNodes().get(1).getRange().get(context.getInput());
                var enchantment = ResourceArgument.getEnchantment(context, "enchantment").key().identifier();
                int level = end.equals("level") ? context.getArgument("level", Integer.class) : 1;
                yield "enchant " + target + " " + enchantment + " " + level;
            }
            case "scoreboard" -> scoreboard(context);
            case "trigger" -> {
                String objective = StringArgumentType.getString(context, "objective");
                yield "trigger " + objective + (end.equals("objective") ? ""
                    : " " + context.getNodes().get(2).getNode().getName() + " " + context.getArgument("value", Integer.class));
            }
            case "spawnpoint", "setworldspawn" -> spawnpoint(context, name, end);
            case "team" -> team(context);
            case "difficulty" -> name.equals(end) ? name : name + " " + end;
            case "teleport", "tp" -> {
                if (end.equals("destination")) {
                    var nodes = context.getNodes();
                    String destination = nodes.getLast().getRange().get(input);
                    String target = nodes.stream().filter(node -> node.getNode().getName().equals("targets"))
                        .findFirst().map(node -> node.getRange().get(input) + " ").orElse("");
                    yield "tp " + target + destination;
                }
                var pos = context.getArgument("location", Coordinates.class).getPosition(source);
                String target = context.getNodes().stream().filter(node -> node.getNode().getName().equals("targets"))
                    .findFirst().map(node -> node.getRange().get(input) + " ").orElse("");
                yield "tp " + target + pos.x + " " + pos.y + " " + pos.z;
            }
            case "summon" -> {
                var entity = ResourceArgument.getSummonableEntityType(context, "entity").key().identifier();
                var pos = end.equals("entity") ? source.getPosition() : context.getArgument("pos", Coordinates.class).getPosition(source);
                yield "summon " + entity + " " + pos.x + " " + pos.y + " " + pos.z;
            }
            case "stopwatch" -> {
                String action = last.getNodes().get(1).getNode().getName();
                var id = IdentifierArgument.getId(context, "id");
                double scale = end.equals("scale") ? DoubleArgumentType.getDouble(context, "scale") : 1.0;
                yield "stopwatch " + action + " " + id
                    + (action.equals("query") ? " " + Long.toHexString(Double.doubleToRawLongBits(scale)) : "");
            }
            case "setblock" -> {
                var pos = BlockPosArgument.getBlockPos(context, "pos");
                var state = BlockStateArgument.getBlock(context, "block").getState();
                yield "setblock " + pos.getX() + " " + pos.getY() + " " + pos.getZ() + " " + Block.getId(state);
            }
            case "say" -> "say " + context.getArgument("message", MessageArgument.Message.class).text();
            case "list" -> end.equals("uuids") ? "list uuids" : "list";
            case "gamemode" -> "gamemode " + GameModeArgument.getGameMode(context, "gamemode").getName()
                + (end.equals("target") ? " " + context.getNodes().getLast().getRange().get(input) : "");
            case "gamerule" -> {
                var id = Identifier.parse(last.getNodes().get(1).getNode().getName()).toShortString();
                yield "gamerule " + id + (end.equals("value") ? " " + context.getArgument("value", Object.class) : "");
            }
            case "time" -> {
                boolean selected = last.getNodes().get(1).getNode().getName().equals("of");
                String prefix = selected ? "of " + ResourceArgument.getClock(context, "clock").getRegisteredName() + " " : "";
                String verb = last.getNodes().get(selected ? 3 : 1).getNode().getName();
                yield prefix + switch (verb) {
                    case "query" -> {
                        if (end.equals("time") || end.equals("gametime")) yield "query " + end;
                        var id = ResourceArgument.getTimeline(context, "timeline").getRegisteredName();
                        if (!selected && id.equals("minecraft:day")) {
                            yield end.equals("repetition") ? "query repetition" : "query day";
                        }
                        yield "query " + id + (end.equals("repetition") ? " repetition" : "");
                    }
                    case "add" -> "add " + context.getArgument("time", Integer.class);
                    case "rate" -> "rate " + context.getArgument("rate", Float.class);
                    case "set" -> {
                        if (end.equals("time")) yield "set " + context.getArgument("time", Integer.class);
                        String id = IdentifierArgument.getId(context, "timemarker").toString();
                        if (id.matches("minecraft:-[0-9]+(\\.[0-9]+)?[dst]?")) yield "invalid";
                        Integer ticks = selected ? null : MARKERS.get(id);
                        yield ticks == null ? "marker " + id : "set " + ticks;
                    }
                    default -> verb;
                };
            }
            default -> name;
        };
    }

    private static <T extends PacketListener> byte[] encode(ProtocolInfo<T> protocol, Packet<? super T> packet) {
        var bytes = Unpooled.buffer();
        try {
            protocol.codec().encode(bytes, packet);
            var raw = new byte[bytes.readableBytes()];
            bytes.getBytes(bytes.readerIndex(), raw);
            var decoded = protocol.codec().decode(bytes);
            if (bytes.isReadable() || !packet.type().equals(decoded.type())) throw new AssertionError(packet.type());
            if (packet instanceof ServerboundChatCommandPacket || packet instanceof ServerboundCommandSuggestionPacket) {
                if (!packet.equals(decoded)) throw new AssertionError("Serverbound round trip failed");
            }
            return raw;
        } finally {
            bytes.release();
        }
    }

    @SuppressWarnings("unchecked")
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var lookup = VanillaRegistries.createWorldLookup();
        BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(lookup).forEach(entry -> entry.apply());
        var context = Commands.createValidationContext(lookup);
        var source = new CommandSourceStack(CommandSource.NULL, new Vec3(40.5, 64, 40.5), Vec2.ZERO,
                null, PermissionSet.ALL_PERMISSIONS, Component.empty(), null) {
            @Override
            public Collection<String> getOnlinePlayerNames() {
                return List.of();
            }
        };
        var vanilla = new CommandDispatcher<CommandSourceStack>();
        var items = itemContext();
        BossBarCommands.register(vanilla, context);
        CanvasCommands.INSTANCE.build(vanilla, context);
        ClearInventoryCommands.register(vanilla, items);
        DifficultyCommand.register(vanilla);
        EffectCommands.register(vanilla, context);
        EnchantCommand.register(vanilla, context);
        ExperienceCommand.register(vanilla);
        GameModeCommand.register(vanilla);
        GameRuleCommand.register(vanilla, CommandBuildContext.simple(VanillaRegistries.createWorldLookup(),
            net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS));
        GiveCommand.register(vanilla, items);
        HelpCommand.register(vanilla);
        ListPlayersCommand.register(vanilla);
        SayCommand.register(vanilla);
        ScoreboardCommand.register(vanilla, context);
        SeedCommand.register(vanilla, true);
        SetBlockCommand.register(vanilla, context);
        SetSpawnCommand.register(vanilla);
        SetWorldSpawnCommand.register(vanilla);
        StopwatchCommand.register(vanilla);
        SummonCommand.register(vanilla, context);
        TeamCommand.register(vanilla, context);
        TeleportCommand.register(vanilla);
        TimeCommand.register(vanilla, context);
        TriggerCommand.register(vanilla);
        WeatherCommand.register(vanilla);
        var dir = Path.of(args[0]);
        var summonable = Files.readAllLines(dir.resolve("summonable"));
        var dispatcher = filter(vanilla.getRoot(), "all", summonable, lookup);
        var guest = Commands.createCompilationContext(PermissionSet.NO_PERMISSIONS);
        var gamemaster = Commands.createCompilationContext(LevelBasedPermissionSet.GAMEMASTER);
        var admin = Commands.createCompilationContext(LevelBasedPermissionSet.ADMIN);
        for (var node : filter(vanilla.getRoot(), "regionbar", summonable, lookup).getRoot().getChildren()) {
            if (node.canUse(guest) || node.canUse(gamemaster) || !node.canUse(admin)) {
                throw new AssertionError("Unexpected Canvas permission for " + node.getName());
            }
        }
        if (dispatcher.getRoot().getChild("bossbar").canUse(guest)) throw new AssertionError("Guest bossbar permission");
        var effect = dispatcher.getRoot().getChild("effect");
        if (effect.canUse(guest) || !effect.canUse(gamemaster)) throw new AssertionError("Unexpected effect permission");
        if (!dispatcher.getRoot().getChild("trigger").canUse(guest)
                || dispatcher.getRoot().getChild("scoreboard").canUse(guest)) {
            throw new AssertionError("Unexpected guest trigger permissions");
        }
        var field = Commands.class.getDeclaredField("COMMAND_NODE_INSPECTOR");
        field.setAccessible(true);
        var inspector = (ClientboundCommandsPacket.NodeInspector<CommandSourceStack>) field.get(null);
        var decorator = RegistryFriendlyByteBuf.decorator(RegistryLayer.createRegistryAccess().compositeAccess());
        var client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(decorator);
        var server = GameProtocols.SERVERBOUND_TEMPLATE.bind(decorator, new GameProtocols.Context() {
            public boolean hasInfiniteMaterials() { return true; }
            public boolean canUseCommandBlocks() { return false; }
        });
        operations(dir);
        for (String mode : List.of("all", "travel", "empty", "set", "query", "bossbar", "regionbar", "stopwatch", "difficulty", "team",
                "spawnpoint", "scoreboard", "trigger", "setworldspawn", "effect", "enchant", "experience", "clear", "give")) {
            var packet = new ClientboundCommandsPacket(filter(vanilla.getRoot(), mode, summonable, lookup).getRoot(), inspector);
            Files.write(dir.resolve("tree_" + mode), encode(client, packet));
        }
        int i = 0;
        for (String input : Files.readAllLines(dir.resolve("parse"))) {
            var raw = encode(server, new ServerboundChatCommandPacket(input));
            if (raw[0] != 7) throw new AssertionError("Command ID");
            Files.writeString(dir.resolve("parse_" + i++), parse(dispatcher, source, input));
        }
        var stopwatch = new CommandDispatcher<CommandSourceStack>();
        var ids = Files.readAllLines(dir.resolve("stopwatches")).stream().map(Identifier::parse).toList();
        stopwatch.getRoot().addChild(stopwatchSuggestions(vanilla.getRoot().getChild("stopwatch"), ids));
        var names = new CommandDispatcher<CommandSourceStack>();
        var teams = Files.readAllLines(dir.resolve("teams"));
        var players = Files.readAllLines(dir.resolve("players"));
        var bars = Files.readAllLines(dir.resolve("bossbars"));
        names.getRoot().addChild(nameSuggestions(vanilla.getRoot().getChild("bossbar"), bars, players, context));
        for (var node : filter(vanilla.getRoot(), "regionbar", summonable, lookup).getRoot().getChildren()) {
            names.getRoot().addChild(nameSuggestions(node, List.of(), players, context));
        }
        for (String name : List.of("team", "spawnpoint", "effect", "enchant", "experience", "clear", "give")) {
            names.getRoot().addChild(nameSuggestions(vanilla.getRoot().getChild(name), teams, players, context));
        }
        // Redirect to the copy that supplies the same online player names.
        names.register(Commands.literal("xp").requires(vanilla.getRoot().getChild("xp").getRequirement())
            .redirect(names.getRoot().getChild("experience")));
        var objectives = Files.readAllLines(dir.resolve("objectives"));
        for (String name : List.of("scoreboard", "trigger")) {
            names.getRoot().addChild(nameSuggestions(dispatcher.getRoot().getChild(name), objectives, players, context));
        }
        i = 0;
        for (String input : Files.readAllLines(dir.resolve("suggest"))) {
            int id = i == 0 ? -1 : 500 + i;
            var raw = encode(server, new ServerboundCommandSuggestionPacket(id, input));
            if (raw[0] != 15) throw new AssertionError("Suggestion request ID");
            var reader = reader(input);
            String body = reader.getRemaining();
            var commands = body.startsWith("stopwatch ") ? stopwatch
                : body.startsWith("bossbar ") || body.startsWith("team ") || body.startsWith("spawnpoint ") || body.startsWith("scoreboard ")
                    || body.startsWith("regionbar ") || body.startsWith("canvas ") || body.startsWith("canvas:regionbar ")
                    || body.startsWith("effect ") || body.startsWith("enchant ") || body.startsWith("experience ") || body.startsWith("xp ")
                    || body.startsWith("clear ") || body.startsWith("give ") || body.startsWith("trigger ")
                    ? names : dispatcher;
            var parsed = commands.parse(reader, source);
            var suggestions = ServerCommandSuggestionsProvider.limitSuggestionCount(commands.getCompletionSuggestions(parsed).join());
            var response = new ClientboundCommandSuggestionsPacket(id, suggestions);
            Files.write(dir.resolve("suggest_" + i++), encode(client, response));
        }
    }
}
