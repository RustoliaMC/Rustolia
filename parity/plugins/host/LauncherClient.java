import com.mojang.brigadier.arguments.ArgumentType;
import com.mojang.brigadier.builder.ArgumentBuilder;
import com.mojang.brigadier.builder.LiteralArgumentBuilder;
import com.mojang.brigadier.builder.RequiredArgumentBuilder;
import java.net.Socket;
import java.util.List;
import net.minecraft.commands.CommandBuildContext;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.common.ClientboundKeepAlivePacket;
import net.minecraft.network.protocol.common.ServerboundKeepAlivePacket;
import net.minecraft.network.protocol.game.ClientboundAddEntityPacket;
import net.minecraft.network.protocol.game.ClientboundBlockChangedAckPacket;
import net.minecraft.network.protocol.game.ClientboundBlockUpdatePacket;
import net.minecraft.network.protocol.game.ClientboundCommandsPacket;
import net.minecraft.network.protocol.game.ClientboundChangeDifficultyPacket;
import net.minecraft.network.protocol.game.ClientboundBundleDelimiterPacket;
import net.minecraft.network.protocol.game.ClientboundContainerSetContentPacket;
import net.minecraft.network.protocol.game.ClientboundDamageEventPacket;
import net.minecraft.network.protocol.game.ClientboundEntityEventPacket;
import net.minecraft.network.protocol.game.ClientboundGameRuleValuesPacket;
import net.minecraft.network.protocol.game.ClientboundLevelEventPacket;
import net.minecraft.network.protocol.game.ClientboundPlayerAbilitiesPacket;
import net.minecraft.network.protocol.game.ClientboundSetHeldSlotPacket;
import net.minecraft.network.protocol.game.ClientboundSetHealthPacket;
import net.minecraft.network.protocol.game.ClientboundSetPlayerInventoryPacket;
import net.minecraft.network.protocol.game.ClientboundSetTimePacket;
import net.minecraft.network.protocol.game.ClientboundSoundPacket;
import net.minecraft.network.protocol.game.ClientboundSoundEntityPacket;
import net.minecraft.network.protocol.game.ClientboundSwingAnimationPacket;
import net.minecraft.network.protocol.game.ServerboundClientCommandPacket;
import net.minecraft.network.protocol.game.ServerboundInteractPacket;
import net.minecraft.network.protocol.game.ServerboundSetGameRulePacket;
import net.minecraft.network.protocol.game.ServerboundSetCarriedItemPacket;
import net.minecraft.network.protocol.game.ServerboundChangeGameModePacket;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.ResourceKey;
import net.minecraft.world.level.GameType;
import net.minecraft.world.Difficulty;
import net.minecraft.network.protocol.game.ClientboundCommandSuggestionsPacket;
import net.minecraft.network.protocol.game.ClientboundSystemChatPacket;
import net.minecraft.network.protocol.game.ServerboundCommandSuggestionPacket;
import net.minecraft.resources.Identifier;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.SharedConstants;
import net.minecraft.core.Direction;
import net.minecraft.network.protocol.game.ServerboundPlayerActionPacket;
import net.minecraft.network.protocol.game.ServerboundMovePlayerPacket;
import net.minecraft.network.protocol.game.ServerboundPlayerInputPacket;
import net.minecraft.network.protocol.game.ServerboundPlayerAbilitiesPacket;
import net.minecraft.network.protocol.game.ServerboundUseItemOnPacket;
import net.minecraft.network.protocol.game.ServerboundUseItemPacket;
import net.minecraft.core.BlockPos;
import net.minecraft.core.component.DataComponentPatch;
import net.minecraft.core.component.DataComponents;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.entity.player.Abilities;
import net.minecraft.world.entity.player.Input;
import net.minecraft.server.Bootstrap;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.BambooStalkBlock;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.properties.BambooLeaves;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;

/** Separate client process. It never sees the host's managers, plugins or native library. */
public final class LauncherClient {
    private static void commands(LocalClient client) throws Exception {
        var tree = client.next(ClientboundCommandsPacket.class);
        var context = CommandBuildContext.simple(VanillaRegistries.createWorldLookup(), FeatureFlags.DEFAULT_FLAGS);
        var root = tree.getRoot(context, new ClientboundCommandsPacket.NodeBuilder<Object>() {
            public ArgumentBuilder<Object, ?> createLiteral(String id) {
                return LiteralArgumentBuilder.literal(id);
            }

            public ArgumentBuilder<Object, ?> createArgument(String id, ArgumentType<?> type, Identifier suggestions) {
                if (id.equals("args") && !"minecraft:ask_server".equals(String.valueOf(suggestions))) {
                    throw new AssertionError("Missing server completions");
                }
                return RequiredArgumentBuilder.argument(id, type);
            }

            public ArgumentBuilder<Object, ?> configure(ArgumentBuilder<Object, ?> input, boolean executable, boolean restricted) {
                if (executable) input.executes(ignored -> 1);
                return input;
            }
        });
        for (String label : List.of("garden", "plot", "gardenguard:garden", "gardenguard:stopwatch", "gardenguard:difficulty")) {
            var node = root.getChild(label);
            if (node == null || node.getCommand() == null || node.getChild("args") == null) {
                throw new AssertionError("Missing command " + label);
            }
        }
        if (root.getChild("gardenadmin") != null || root.getChild("gardenguard:gardenadmin") != null) {
            throw new AssertionError("Unauthorized command visible");
        }
        // GardenGuard declares a conflicting alias. Only the qualified alias
        // may reach the plugin, including during argument completion.
        var stopwatch = root.getChild("stopwatch");
        if (stopwatch == null || stopwatch.getChild("args") != null || stopwatch.getCommand() != null) {
            throw new AssertionError("Plugin alias replaced native stopwatch");
        }
        for (var action : List.of("create", "query", "restart", "remove")) {
            var node = stopwatch.getChild(action);
            if (node == null || node.getChild("id") == null) throw new AssertionError("Missing stopwatch " + action);
        }
        var difficulty = root.getChild("difficulty");
        if (difficulty == null || difficulty.getChild("args") != null || difficulty.getCommand() == null) {
            throw new AssertionError("Plugin alias replaced native difficulty");
        }
        for (var level : Difficulty.values()) {
            var node = difficulty.getChild(level.getSerializedName());
            if (node == null || node.getCommand() == null) throw new AssertionError("Missing difficulty " + level);
        }
        client.send(client.server, new ServerboundCommandSuggestionPacket(711, "/stopwatch qu"));
        var nativeArgs = client.next(ClientboundCommandSuggestionsPacket.class);
        if (nativeArgs.id() != 711 || nativeArgs.start() != 11 || nativeArgs.length() != 2
            || nativeArgs.suggestions().size() != 1 || !nativeArgs.suggestions().getFirst().text().equals("query")) {
            throw new AssertionError("Wrong native stopwatch completion " + nativeArgs);
        }
        client.send(client.server, new ServerboundCommandSuggestionPacket(712, "/ga"));
        var labels = client.next(ClientboundCommandSuggestionsPacket.class);
        var names = labels.suggestions().stream().map(s -> s.text()).toList();
        if (labels.id() != 712 || labels.start() != 1 || labels.length() != 2
            || !names.containsAll(List.of("garden", "gamemode")) || names.stream().anyMatch(s -> s.contains("admin"))) {
            throw new AssertionError("Incorrect plugin roots " + names);
        }
        client.send(client.server, new ServerboundCommandSuggestionPacket(713, "/garden st"));
        var args = client.next(ClientboundCommandSuggestionsPacket.class);
        if (args.id() != 713 || args.start() != 8 || args.length() != 2 || args.suggestions().size() != 1
            || !args.suggestions().getFirst().text().equals("status")) {
            throw new AssertionError("Incorrect plugin completion " + args);
        }
        client.send(client.server, new ServerboundCommandSuggestionPacket(714, "/gardenadmin "));
        client.checkQuiet(20);
        client.command("plot status");
        client.message("Garden plot true true true false");
        client.command("gardenguard:garden echo 🪴 café");
        client.message("🪴 café");
        client.command("gardenguard:stopwatch echo alias");
        client.message("alias");
        client.command("garden");
        client.message("/garden <status|echo|inputs|path|inspect>");
        client.command("gardenadmin");
        client.message("You do not have permission to use this command");
        client.command("help");
        var help = client.next(ClientboundSystemChatPacket.class).content().getString().lines().toList();
        if (!help.containsAll(List.of("/garden <status|echo|inputs|path|inspect>",
                "/clear [@s|player] [item|#tag|*] [maxCount]", "/difficulty [peaceful|easy|normal|hard]", "/spawn",
                "/spawnpoint [targets] [<x> <y> <z>] [<yaw> <pitch>]", "/stopwatch <create|query|restart|remove> <id> [scale]"))
            || help.stream().anyMatch(line -> line.startsWith("/gardenadmin"))) {
            throw new AssertionError("Incorrect plugin help " + help);
        }
        client.command("difficulty");
        client.message(net.minecraft.network.chat.Component.translatable("commands.difficulty.query",
            Difficulty.EASY.getDisplayName()).getString());
        var previous = Difficulty.EASY;
        for (var level : List.of(Difficulty.NORMAL, Difficulty.EASY)) {
            client.command("difficulty " + level.getSerializedName());
            var change = client.next(ClientboundChangeDifficultyPacket.class);
            if (change.difficulty() != level || change.locked()) throw new AssertionError("Wrong difficulty " + change);
            client.message(net.minecraft.network.chat.Component.translatable("commands.difficulty.success",
                level.getDisplayName()).getString());
            client.command("gardenguard:difficulty difficulty");
            client.message("Difficulty " + previous.name() + " to " + level.name() + " now " + level.name());
            previous = level;
        }
    }

    private static void controls(LocalClient client) throws Exception {
        client.command("orchard");
        client.message("Orchard");
        client.command("seed");
        client.message("Seed hidden");

        client.send(client.server, new ServerboundSetCarriedItemPacket(1));
        client.send(client.server, new ServerboundSetCarriedItemPacket(8));
        if (client.next(ClientboundSetHeldSlotPacket.class).slot() != 1) throw new AssertionError("Incorrect slot correction");
        client.command("garden inspect");
        client.message("Inspect 1 AIR 0 AIR -1 AIR AIR 0 true");
        client.message("Life 20.0 20.0 20 5.0 0.0 0.0 0 0 0.0 7 false");
        client.send(client.server, new ServerboundSetCarriedItemPacket(0));
        client.command("gamemode spectator");
        client.message("Mode denied COMMAND from CREATIVE");
        client.send(client.server, new ServerboundChangeGameModePacket(GameType.SPECTATOR));
        client.message("Mode denied GAMEMODE_SWITCHER from CREATIVE");

        // Canvas reports the original requested value in command feedback,
        // even when the listener changes or cancels it. Check actual state too.
        client.command("gamerule random_tick_speed 12");
        client.message(net.minecraft.network.chat.Component.translatable("commands.gamerule.set",
            "random_tick_speed", "12").getString());
        client.command("gamerule block_drops false");
        client.message(net.minecraft.network.chat.Component.translatable("commands.gamerule.set",
            "block_drops", "false").getString());
        var speed = ResourceKey.create(Registries.GAME_RULE, Identifier.withDefaultNamespace("random_tick_speed"));
        var drops = ResourceKey.create(Registries.GAME_RULE, Identifier.withDefaultNamespace("block_drops"));
        var request = new ServerboundClientCommandPacket(ServerboundClientCommandPacket.Action.REQUEST_GAMERULE_VALUES);
        for (int i = 0; i < 2; ++i) {
            if (i == 1) client.send(client.server, new ServerboundSetGameRulePacket(List.of(
                new ServerboundSetGameRulePacket.Entry(speed, "18"),
                new ServerboundSetGameRulePacket.Entry(drops, "false"))));
            client.send(client.server, request);
            var values = client.next(ClientboundGameRuleValuesPacket.class).values();
            if (!"5".equals(values.get(speed)) || !"true".equals(values.get(drops))) {
                throw new AssertionError("Plugin event did not affect live rules " + values);
            }
        }
    }

    private static void movement(LocalClient client) throws Exception {
        client.command("garden inputs");
        client.message("Guard true STANDING false false false air 300 frozen 0");
        var keys = new ServerboundPlayerInputPacket(new Input(true, false, true, false, true, true, true));
        var other = new ServerboundPlayerInputPacket(new Input(false, true, false, true, false, true, false));
        var release = new ServerboundPlayerInputPacket(Input.EMPTY);
        client.send(client.server, keys);
        client.message("Input . -> WAJCR.");
        client.message("Sneak false -> true");
        // A veto affects the sneaking flag but preserves the raw keys.
        // Identical input emits nothing. Changing other keys leaves shift alone.
        client.send(client.server, keys);
        client.send(client.server, other);
        client.message("Input WAJCR. -> SDC.");
        client.send(client.server, release);
        client.message("Input SDC. -> .");
        client.message("Sneak false -> false");
        client.sprintAction(true);
        client.message("Sprint false -> true");
        client.sprintAction(false);
        client.message("Sprint false -> false");
        var flight = new Abilities();
        GameType.CREATIVE.updatePlayerAbilities(flight);
        // No event for a redundant request. A veto sends the old abilities.
        client.send(client.server, new ServerboundPlayerAbilitiesPacket(flight));
        flight.flying = true;
        client.send(client.server, new ServerboundPlayerAbilitiesPacket(flight));
        var correction = client.next(ClientboundPlayerAbilitiesPacket.class);
        if (correction.isFlying() || !correction.canFly() || !correction.canInstabuild()) {
            throw new AssertionError("Incorrect flight correction");
        }
        client.message("Flight false -> true");
        client.command("garden inputs");
        client.message("Guard false STANDING false false false air 300 frozen 0");
        if (client.sharedFlags != 0) throw new AssertionError("Vetoed flags visible");

        // Reapply both changes without veto. The next callbacks observe the
        // new flags, and the client sees the same state via entity metadata.
        client.send(client.server, keys);
        client.sprintAction(true);
        client.command("garden inputs");
        client.message("Guard true SNEAKING true true false air 300 frozen 0");
        if (client.sharedFlags != 10 || client.stance != net.minecraft.world.entity.Pose.CROUCHING) {
            throw new AssertionError("Expected sprinting and sneaking");
        }
        client.send(client.server, release);
        client.message("Input WAJCR. -> .");
        client.message("Sneak true -> false");
        client.sprintAction(false);
        client.message("Sprint true -> false");
        client.command("garden inputs");
        client.message("Guard false STANDING false false false air 300 frozen 0");
        client.send(client.server, new ServerboundPlayerAbilitiesPacket(flight));
        client.command("garden inputs");
        client.message("Guard true STANDING false false false air 300 frozen 0");
        flight.flying = false;
        client.send(client.server, new ServerboundPlayerAbilitiesPacket(flight));
        client.message("Flight true -> false");
        client.command("garden inputs");
        client.message("Guard false STANDING false false false air 300 frozen 0");
    }

    private static void move(LocalClient client, double x, float yaw) throws Exception {
        client.send(client.server, new ServerboundMovePlayerPacket.PosRot(
            new Vec3(x, 64, 40.5), yaw, 0, true, false));
    }

    private static void correction(LocalClient client, double x, float yaw, float pitch) throws Exception {
        var teleport = client.checkPosition(new Vec3(x, 64, 40.5));
        if (teleport.change().yRot() != yaw || teleport.change().xRot() != pitch) {
            throw new AssertionError("Incorrect correction angles " + teleport);
        }
        client.accept(teleport);
    }

    private static void path(LocalClient client) throws Exception {
        client.command("garden path");
        client.message("Path true 40.5 0.0");
        // Delta exactly 1/16 and yaw exactly 10 do not fire. The next
        // event compares against the initial pose, not the previous packet.
        move(client, 40.5625, 10);
        client.checkQuiet(22);
        move(client, 40.625, 0);
        client.message("Move 40.5 40.5625 40.625 0.0");
        move(client, 40.625, 179);
        client.message("Move 40.625 40.625 40.625 179.0");
        move(client, 40.625, -179);
        client.checkQuiet(23);
        var cancelled = client.collectListenerMessages();
        move(client, 41.5, 0);
        correction(client, 40.625, 179, 0);
        pathMessages(client, cancelled, 26, "Move 40.625 40.625 41.5 0.0", "Teleport PLUGIN 40.625 40.625");
        var redirected = client.collectListenerMessages();
        move(client, 42.5, 0);
        correction(client, 43.5, 45, 12.5f);
        pathMessages(client, redirected, 28, "Move 40.625 40.625 42.5 0.0", "Teleport PLUGIN 40.625 43.5");
        client.command("tp 44.5 64 40.5");
        client.message("Teleport COMMAND 43.5 44.5");
        client.checkQuiet(24);
        var command = client.collectListenerMessages();
        client.command("tp 45.5 64 40.5");
        correction(client, 46.5, -67, 11.5f);
        pathMessages(client, command, 30, "Teleport COMMAND 43.5 45.5");
        client.command("tp 47.5 64 40.5");
        client.message("Teleport COMMAND 46.5 47.5");
        client.checkQuiet(25);
        var spawn = client.collectListenerMessages();
        client.command("spawn");
        correction(client, 40.5, -67, 11.5f);
        pathMessages(client, spawn, 32, "Teleport COMMAND 46.5 40.5");
        client.command("garden path");
        client.message("Path false 40.5 -67.0");
    }

    private static void pathMessages(LocalClient client, List<String> received, long token, String... expected) throws Exception {
        client.checkQuiet(token);
        client.finishListenerMessages();
        if (!received.equals(List.of(expected))) throw new AssertionError("Unexpected path messages " + received);
    }

    private static void empty(LocalClient client, int index) throws Exception {
        var slot = client.next(ClientboundSetPlayerInventoryPacket.class);
        if (slot.slot() != index || !slot.contents().isEmpty()) throw new AssertionError("Expected empty " + slot);
    }

    private static void swaps(LocalClient client) throws Exception {
        var swap = new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.SWAP_ITEM_WITH_OFFHAND,
            BlockPos.ZERO, Direction.DOWN, 0);
        client.give(36, Items.STONE, 2);
        client.give(45, Items.DIRT, 4);
        client.send(client.server, swap);
        client.message("Swap denied DIRT STONE");
        client.checkQuiet(21);
        client.give(45, Items.GLASS, 3);
        client.send(client.server, swap);
        client.checkSlot(0, Items.GOLD_INGOT, 3);
        empty(client, 40);
        client.message("Swap gift 3 STONE 2");
        client.send(client.server, swap);
        empty(client, 0);
        client.checkSlot(40, Items.GOLD_INGOT, 3);
        var patch = DataComponentPatch.builder().set(DataComponents.DAMAGE, 7)
            .set(DataComponents.REPAIR_COST, 3).build();
        client.give(36, Items.IRON_PICKAXE, 1, patch);
        client.checkHeldSpeed(Items.IRON_PICKAXE);
        client.send(client.server, swap);
        client.checkSlot(0, Items.GOLD_INGOT, 3);
        var tool = client.next(ClientboundSetPlayerInventoryPacket.class);
        if (tool.slot() != 40 || !tool.contents().is(Items.IRON_PICKAXE)
            || !tool.contents().getComponentsPatch().equals(patch)) {
            throw new AssertionError("Lossy hand swap " + tool);
        }
        client.checkHeldSpeed(Items.GOLD_INGOT);
        client.give(5, Items.IRON_HELMET, 1);
        client.attributes(2, 0);
        client.give(8, Items.IRON_BOOTS, 1);
        client.attributes(4, 0);
        client.command("garden inspect");
        client.message("Inspect 0 GOLD_INGOT 3 IRON_PICKAXE 7 IRON_BOOTS IRON_HELMET 1 false");
        client.message("Life 20.0 20.0 20 5.0 0.0 0.0 0 0 0.0 7 false");
    }

    private static void observation(LocalClient client, String expected) throws Exception {
        var packet = client.next(ClientboundSystemChatPacket.class);
        var actual = packet.content().getString();
        if (packet.overlay() || !actual.equals(expected)) throw new AssertionError("Expected " + expected + ", got " + actual);
        Bootstrap.realStdoutPrintln("LIFE EVENT " + actual);
    }

    private static void observations(LocalClient client, List<String> received, String... expected) throws Exception {
        while (received.size() < expected.length) {
            var packet = client.next(ClientboundSystemChatPacket.class);
            if (packet.overlay()) throw new AssertionError("Unexpected life event overlay");
            received.add(packet.content().getString());
        }
        client.finishListenerMessages();
        if (!received.equals(List.of(expected))) throw new AssertionError("Unexpected life events " + received);
        for (var message : received) Bootstrap.realStdoutPrintln("LIFE EVENT " + message);
    }

    private static void vitals(LocalClient client) throws Exception {
        // Freeze regeneration so the observed game state is independent
        // of client latency while the separate JVM issues the next command.
        client.command("gamerule natural_health_regeneration false");
        client.message(net.minecraft.network.chat.Component.translatable("commands.gamerule.set",
            "natural_health_regeneration", "false").getString());
        client.switchMode(GameType.SURVIVAL, "Survival", true);
        var floor = new Vec3(1576.5, 64, 40.5);
        client.command("tp ~ ~8 ~");
        client.accept(client.checkPosition(floor.add(0, 8, 0)));
        client.send(client.server, new ServerboundMovePlayerPacket.PosRot(floor.add(0, 4, 0), 0, 0, false, false));
        client.command("garden inspect");
        String gear = "Inspect 0 WATER_BUCKET 1 BUCKET 0 IRON_BOOTS IRON_HELMET 2 false";
        client.message(gear);
        client.message("Life 20.0 20.0 20 5.0 0.0 4.0 0 0 0.0 7 false");
        client.send(client.server, new ServerboundMovePlayerPacket.PosRot(floor, 0, 0, true, false));
        observation(client, "Fall minecraft:fall 20.0 5.0 5.0 true");
        // A veto must not consume the damage cooldown.
        client.command("tp ~ ~8 ~");
        client.accept(client.checkPosition(floor.add(0, 8, 0)));
        var damageMessages = client.collectListenerMessages();
        client.send(client.server, new ServerboundMovePlayerPacket.PosRot(floor, 0, 0, true, false));
        var hit = client.next(ClientboundDamageEventPacket.class);
        var health = client.next(ClientboundSetHealthPacket.class);
        if (!hit.sourceType().is(net.minecraft.world.damagesource.DamageTypes.FALL)
            || health.getHealth() != 16) throw new AssertionError("Missing fall damage");
        observations(client, damageMessages, "Fall minecraft:fall 20.0 5.0 4.0 false");
        client.command("garden inspect");
        client.message(gear);
        client.message("Life " + health.getHealth() + " 20.0 20 5.0 0.0 0.0 0 0 0.0 7 false");
        client.command("gamerule natural_health_regeneration true");
        client.message(net.minecraft.network.chat.Component.translatable("commands.gamerule.set",
            "natural_health_regeneration", "true").getString());
        var healMessages = client.collectListenerMessages();
        if (client.next(ClientboundSetHealthPacket.class).getHealth() != 20) {
            throw new AssertionError("Modified saturated heal was not applied");
        }
        observations(client, healMessages, "Heal true 16.0 5.0 true", "Exhaust 16.0 0.0 5.0 4.5 false",
            "Heal true 16.0 4.0 false", "Exhaust 20.0 0.5 4.0 4.0 true");
        client.command("garden inspect");
        client.message(gear);
        client.message("Life 20.0 20.0 20 4.0 0.5 0.0 0 0 0.0 7 false");
    }

    private static void food(LocalClient client, int level, float saturation) throws Exception {
        var hp = client.next(ClientboundSetHealthPacket.class);
        if (hp.getHealth() != 20 || hp.getFood() != level || Math.abs(saturation - hp.getSaturation()) > 1e-5) {
            throw new AssertionError("Incorrect nutrition " + hp.getFood() + " " + hp.getSaturation());
        }
    }

    private static void eat(LocalClient client) throws Exception {
        // Creative can eat at full hunger. The proposed food value is
        // delivered before clamping, even when the player is already full.
        client.switchMode(GameType.CREATIVE, "Creative", true);
        client.give(38, Items.BREAD, 2);
        client.give(45, Items.APPLE, 1);
        client.send(client.server, new ServerboundSetCarriedItemPacket(2));
        for (int step = 0; step < 4; step++) {
            if (step == 3) client.switchMode(GameType.SURVIVAL, "Survival", true);
            var hand = step == 2 ? InteractionHand.OFF_HAND : InteractionHand.MAIN_HAND;
            client.send(client.server, new ServerboundUseItemPacket(hand, 80 + step, 0, 0));
            client.checkFlags(step == 2 ? 3 : 1);
            client.checkBlockAck(80 + step);
            var messages = client.collectListenerMessages();
            if (client.next(ClientboundEntityEventPacket.class).getEventId() != 9) {
                throw new AssertionError("Missing consumption completion");
            }
            if (step == 0) {
                client.next(ClientboundBundleDelimiterPacket.class);
                client.next(ClientboundBundleDelimiterPacket.class);
                ConsumeClient.forced(client, 38, Items.BREAD, 2);
            }
            if (step < 2) food(client, 20, 4);
            if (step == 2) food(client, 12, 6.4f);
            if (step == 3) food(client, 17, 12.4f);
            if (step == 2) ConsumeClient.forced(client, 45, Items.BUCKET, 1);
            if (step == 3) client.checkSlot(2, Items.BREAD, 1);
            client.checkFlags(step == 2 ? 2 : 0);
            if (step == 0) {
                observations(client, messages, "Eat HAND BREAD 2 true");
            } else {
                client.checkFoodSounds(SoundEvents.GENERIC_EAT.value(), new Vec3(1576.5, 64, 40.5));
                observations(client, messages, step == 2 ? "Eat OFF_HAND APPLE 1 false" : "Eat HAND BREAD 2 false",
                    switch (step) {
                        case 1 -> "Food BREAD 20 25 25 true";
                        case 2 -> "Food APPLE 20 24 12 false";
                        default -> "Food BREAD 12 17 17 false";
                    });
            }
        }
        client.send(client.server, new ServerboundSetCarriedItemPacket(0));
        client.checkQuiet(99);
    }

    private static void buckets(LocalClient client) throws Exception {
        // The packet carries angles but no block. The server casts the ray
        // down from the player's eyes and identifies the clicked face.
        var source = new BlockPos(40, 64, 40);
        // A one-cell basin keeps the source stable across the four callbacks.
        bucketBasin(client, source, Blocks.BARRIER, "barrier");
        client.give(36, Items.WATER_BUCKET, 1);
        client.give(45, Items.BUCKET, 1);
        client.send(client.server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 5, 0, 90));
        client.checkUpdate(source, Blocks.AIR);
        client.checkSlot(0, Items.WATER_BUCKET, 1);
        client.checkBlockAck(5);
        client.send(client.server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 6, 0, 90));
        client.checkUpdate(source, Blocks.WATER);
        client.checkBlockAck(6);
        client.send(client.server, new ServerboundUseItemPacket(InteractionHand.OFF_HAND, 7, 0, 90));
        client.checkUpdate(source, Blocks.WATER);
        client.checkSlot(40, Items.BUCKET, 1);
        client.checkBlockAck(7);
        client.send(client.server, new ServerboundUseItemPacket(InteractionHand.OFF_HAND, 8, 0, 90));
        client.checkUpdate(source, Blocks.AIR);
        // Creative retains its empty bucket and receives the plugin result.
        client.checkSlot(1, Items.EMERALD, 2);
        client.checkBlockAck(8);
        bucketBasin(client, source, Blocks.AIR, "air");
    }

    private static void bucketBasin(LocalClient client, BlockPos source, Block state, String commandBlock) throws Exception {
        for (var direction : Direction.Plane.HORIZONTAL) {
            var pos = source.relative(direction);
            client.command("setblock " + pos.getX() + " " + pos.getY() + " " + pos.getZ() + " " + commandBlock);
            client.checkUpdate(pos, state);
            client.message("Changed the block at " + pos.getX() + ", " + pos.getY() + ", " + pos.getZ());
        }
    }

    private static void cauldron(LocalClient client) throws Exception {
        var pos = new BlockPos(40, 64, 42);
        var hit = new BlockHitResult(Vec3.atCenterOf(pos).add(0, 0.5, 0), Direction.UP, pos, false);
        var partial = Blocks.WATER_CAULDRON.defaultBlockState().setValue(BlockStateProperties.LEVEL_CAULDRON, 2);
        client.command("setblock 40 64 42 cauldron");
        client.checkUpdate(pos, Blocks.CAULDRON);
        client.message("Changed the block at 40, 64, 42");
        client.give(42, Items.WATER_BUCKET, 1);
        client.give(43, Items.GLASS_BOTTLE, 1);
        client.switchMode(GameType.SURVIVAL, "Survival", true);
        // The first pour is edited. The bottle fill is vetoed by the level
        // listener and a second pour by the earlier bucket listener.
        record Step(int slot, Item result, boolean accepted) {}
        int sequence = 8;
        for (var step : List.of(new Step(6, Items.BUCKET, true), new Step(7, Items.GLASS_BOTTLE, false),
                new Step(0, Items.WATER_BUCKET, false))) {
            client.send(client.server, new ServerboundSetCarriedItemPacket(step.slot));
            if (step.accepted) client.expectedCauldronSound = SoundEvents.BUCKET_EMPTY;
            client.send(client.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, ++sequence));
            if (step.accepted) {
                var update = client.next(ClientboundBlockUpdatePacket.class);
                if (!update.getPos().equals(pos) || update.getBlockState() != partial) {
                    throw new AssertionError("Missing edited cauldron update " + update);
                }
            }
            client.checkSlot(step.slot, step.result, 1);
            var correction = client.checkBlockAck(sequence);
            if (correction.clicked() != partial || !correction.adjacent().isAir()
                || client.expectedCauldronSound != null) throw new AssertionError("Cauldron exchange " + step);
        }
        client.switchMode(GameType.CREATIVE, "Creative", true);
    }

    private static void randomTickSpeed(LocalClient client, int speed) throws Exception {
        client.command("gamerule random_tick_speed " + speed);
        client.message(net.minecraft.network.chat.Component.translatable("commands.gamerule.set",
            "random_tick_speed", Integer.toString(speed)).getString());
    }

    private static void applyBoneMeal(LocalClient client, BlockHitResult hit, int sequence, boolean afterSwing) throws Exception {
        if (afterSwing) {
            // The server suppresses a second swing on ticks 1–3. The first
            // clock packet can arrive immediately after the previous swing.
            long ready = client.next(ClientboundSetTimePacket.class).gameTime() + 4;
            while (client.next(ClientboundSetTimePacket.class).gameTime() < ready) {}
        }
        client.send(client.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, sequence));
        var particles = client.next(ClientboundLevelEventPacket.class);
        if (particles.getType() != 1505 || !particles.getPos().equals(hit.getBlockPos())
            || particles.getData() != 15 || particles.isGlobalEvent()) throw new AssertionError("Bone meal particles " + particles);
    }

    private static void boneMealSwing(LocalClient client) throws Exception {
        var swing = client.next(ClientboundSwingAnimationPacket.class);
        if (swing.entityId() != client.lastLogin.playerId() || swing.hand() != InteractionHand.MAIN_HAND) {
            throw new AssertionError("Wrong bone meal swing " + swing);
        }
    }

    private static void fertilize(LocalClient client) throws Exception {
        var pos = new BlockPos(38, 64, 40);
        client.command("setblock 38 63 40 farmland");
        client.checkUpdate(pos.below(), Blocks.FARMLAND);
        client.message("Changed the block at 38, 63, 40");
        client.command("setblock 38 64 40 wheat");
        client.checkUpdate(pos, Blocks.WHEAT);
        client.message("Changed the block at 38, 64, 40");
        client.give(39, Items.BONE_MEAL, 2);
        client.send(client.server, new ServerboundSetCarriedItemPacket(3));
        client.switchMode(GameType.SURVIVAL, "Survival", true);
        var hit = new BlockHitResult(Vec3.atBottomCenterOf(pos.above()), Direction.UP, pos, false);
        applyBoneMeal(client, hit, 12, false);
        boneMealSwing(client);
        // BlockFertilizeEvent restores both items without a slot packet.
        // The approved use below must still leave one in hand.
        var denied = client.checkBlockAck(12);
        if (denied.clicked() != Blocks.WHEAT.defaultBlockState() || !denied.adjacent().isAir()) {
            throw new AssertionError("Cancelled fertilization changed the crop " + denied);
        }
        // Owner callback messages leave the connection inbox after the
        // action's corrections and ACK, including on a veto.
        client.message("Wheat attempt 1");
        client.message("Wheat growth cancelled");

        applyBoneMeal(client, hit, 13, true);
        var mature = Blocks.WHEAT.defaultBlockState().setValue(BlockStateProperties.AGE_7, 7);
        var edit = client.next(ClientboundBlockUpdatePacket.class);
        if (!edit.getPos().equals(pos) || edit.getBlockState() != mature) {
            throw new AssertionError("Missing fertilization override " + edit);
        }
        boneMealSwing(client);
        client.checkSlot(3, Items.BONE_MEAL, 1);
        var allowed = client.checkBlockAck(13);
        if (allowed.clicked() != mature || !allowed.adjacent().isAir()) {
            throw new AssertionError("Incorrect fertilization correction " + allowed);
        }
        client.message("Wheat attempt 2");
        client.message("🌱".repeat(2049));
        client.message("Wheat age 7 🌱");
        client.send(client.server, new ServerboundSetCarriedItemPacket(0));
        client.switchMode(GameType.CREATIVE, "Creative", true);
    }

    private static void candle(LocalClient client) throws Exception {
        var pos = new BlockPos(40, 64, 38);
        client.command("setblock 40 64 38 candle");
        client.checkUpdate(pos, Blocks.CANDLE);
        client.message("Changed the block at 40, 64, 38");
        client.give(39, Items.FLINT_AND_STEEL, 1);
        client.give(40, Items.FIRE_CHARGE, 1);
        client.send(client.server, new ServerboundSetCarriedItemPacket(3));
        client.switchMode(GameType.SURVIVAL, "Survival", true);
        var hit = new BlockHitResult(Vec3.atCenterOf(pos), Direction.UP, pos, false);
        client.send(client.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 14));
        var denied = client.checkBlockAck(14);
        if (denied.clicked() != Blocks.CANDLE.defaultBlockState() || !denied.adjacent().isAir()) {
            throw new AssertionError("Cancelled ignition changed the candle " + denied);
        }
        client.message("Candle flint cancelled");

        client.send(client.server, new ServerboundSetCarriedItemPacket(4));
        client.send(client.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 15));
        var sound = client.next(ClientboundSoundPacket.class);
        if (sound.getSound().value() != SoundEvents.FIRECHARGE_USE
            || !new Vec3(sound.getX(), sound.getY(), sound.getZ()).equals(Vec3.atCenterOf(pos))) {
            throw new AssertionError("Missing candle ignition sound");
        }
        var lit = Blocks.CANDLE.defaultBlockState().setValue(BlockStateProperties.LIT, true);
        var edit = client.next(ClientboundBlockUpdatePacket.class);
        if (!edit.getPos().equals(pos) || edit.getBlockState() != lit) throw new AssertionError("Candle edit " + edit);
        empty(client, 4);
        var allowed = client.checkBlockAck(15);
        if (allowed.clicked() != lit || !allowed.adjacent().isAir()) throw new AssertionError("Candle correction " + allowed);
        client.message("Candle fire charge allowed");
        client.send(client.server, new ServerboundSetCarriedItemPacket(0));
        client.switchMode(GameType.CREATIVE, "Creative", true);
    }

    private static void bamboo(LocalClient client) throws Exception {
        var pos = new BlockPos(38, 64, 42);
        client.command("setblock 38 64 42 bamboo_sapling");
        client.checkUpdate(pos, Blocks.BAMBOO_SAPLING);
        client.message("Changed the block at 38, 64, 42");
        client.give(40, Items.BONE_MEAL, 2);
        client.send(client.server, new ServerboundSetCarriedItemPacket(4));
        client.switchMode(GameType.SURVIVAL, "Survival", true);
        var hit = new BlockHitResult(Vec3.atBottomCenterOf(pos.above()), Direction.UP, pos, false);
        var top = Blocks.BAMBOO.defaultBlockState().setValue(BambooStalkBlock.LEAVES, BambooLeaves.LARGE)
            .setValue(BambooStalkBlock.STAGE, 1);
        for (int attempt = 1; attempt <= 3; attempt++) {
            int sequence = 15 + attempt;
            applyBoneMeal(client, hit, sequence, true);
            if (attempt == 3) {
                var edit = client.next(ClientboundBlockUpdatePacket.class);
                if (!edit.getPos().equals(pos.above()) || edit.getBlockState() != top) {
                    throw new AssertionError("Bamboo edit " + edit);
                }
                client.checkUpdate(pos, Blocks.BAMBOO);
            }
            boneMealSwing(client);
            // A spread veto with no capture consumes one. The fertilization
            // veto retains that last item until the edited third application.
            if (attempt == 1) client.checkSlot(4, Items.BONE_MEAL, 1);
            if (attempt == 3) empty(client, 4);
            var correction = client.checkBlockAck(sequence);
            if (correction.clicked() != (attempt == 3 ? Blocks.BAMBOO : Blocks.BAMBOO_SAPLING).defaultBlockState()
                || correction.adjacent() != (attempt == 3 ? top : Blocks.AIR.defaultBlockState())) {
                throw new AssertionError("Bamboo correction " + correction);
            }
            if (attempt > 1) client.message("Bamboo " + attempt + " cancelled " + (attempt == 2));
        }
        client.send(client.server, new ServerboundSetCarriedItemPacket(0));
        client.switchMode(GameType.CREATIVE, "Creative", true);
    }

    private static void awards(LocalClient client) throws Exception {
        var ore = new BlockPos(1578, 64, 41);
        var start = new Vec3(1576.5, 64, 40.5);
        var target = new Vec3(1578.5, 64, 41.5);
        client.switchMode(GameType.CREATIVE, "Creative", true);
        var mending = client.giveMendingPickaxe(39, 4);
        client.send(client.server, new ServerboundSetCarriedItemPacket(3));
        client.switchMode(GameType.SURVIVAL, "Survival", true);
        for (int pass = 0; pass < 4; pass++) {
            client.command("setblock 1578 64 41 diamond_ore");
            client.checkUpdate(ore, Blocks.DIAMOND_ORE);
            client.message("Changed the block at 1578, 64, 41");
            int seq = 90 + pass * 2;
            client.send(client.server, new ServerboundPlayerActionPacket(
                ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK, ore, Direction.UP, seq));
            client.checkBlockAck(seq);
            client.send(client.server, new ServerboundPlayerActionPacket(
                ServerboundPlayerActionPacket.Action.STOP_DESTROY_BLOCK, ore, Direction.UP, seq + 1));
            client.checkBlockAck(seq + 1);
            client.checkUpdate(ore, Blocks.AIR);
            var tool = client.next(ClientboundSetPlayerInventoryPacket.class);
            if (tool.slot() != 3 || !tool.contents().is(Items.IRON_PICKAXE)
                || !mending.equals(tool.contents().get(DataComponents.ENCHANTMENTS))
                || tool.contents().getDamageValue() != (pass == 0 ? 5 : 3 + pass)) {
                throw new AssertionError("Missing tool wear");
            }
            if (pass == 3) client.itemSpawn(Items.DIAMOND, 2);
            var messages = pass == 0 || pass == 3 ? client.collectListenerMessages() : null;
            client.send(client.server, new ServerboundMovePlayerPacket.PosRot(target, 0, 0, true, false));
            if (pass == 0) {
                var repaired = client.next(ClientboundSetPlayerInventoryPacket.class);
                if (repaired.slot() != 3 || !repaired.contents().is(Items.IRON_PICKAXE)
                    || !mending.equals(repaired.contents().get(DataComponents.ENCHANTMENTS))
                    || repaired.contents().getDamageValue() != 3) throw new AssertionError("Incorrect repair");
                observations(client, messages, "Pickup BLOCK_BREAK 7 1 true", "Pickup BLOCK_BREAK 7 1 false",
                    "Cooldown PICKUP_ORB 2", "Mend HAND IRON_PICKAXE 5 5 2 2 false",
                    "Mend HAND IRON_PICKAXE 3 3 1 3 true", "Credit 5 6 11");
            } else if (pass == 3) {
                client.collectionAnimation(2);
                client.checkSlot(4, Items.DIAMOND, 3);
                client.collect(2);
                observations(client, messages, "Attempt 1 2 0 true true", "Attempt 2 2 0 false true",
                    "Legacy 2 2 0 true false", "Attempt 3 2 0 false true", "Legacy 3 2 0 false true",
                    "Collect 3 2 0 true", "Attempt 4 2 0 false true", "Legacy 4 2 0 false true", "Collect 4 3 0 false");
            }
            client.checkExperience(11, 11);
            client.send(client.server, new ServerboundMovePlayerPacket.PosRot(start, 0, 0, true, false));
        }
        client.send(client.server, new ServerboundSetCarriedItemPacket(0));
        client.checkQuiet(102);
    }

    private static void throwsFromHand(LocalClient client) throws Exception {
        client.switchMode(GameType.CREATIVE, "Creative", true);
        client.give(36, Items.MAP, 3);
        client.give(41, Items.COAL, 4);
        client.give(44, Items.WHEAT, 3);
        client.send(client.server, new ServerboundSetCarriedItemPacket(5));
        client.switchMode(GameType.SURVIVAL, "Survival", true);
        String[] events = {
            "Throw 1 3 1 COAL 1 true",
            "Throw 2 0 4 COAL 3 true",
            "Throw 3 2 1 GOLD_NUGGET 2 false"
        };
        for (int i = 0; i < events.length; ++i) {
            var action = i == 1 ? ServerboundPlayerActionPacket.Action.DROP_ALL_ITEMS
                : ServerboundPlayerActionPacket.Action.DROP_ITEM;
            var messages = client.collectListenerMessages();
            client.send(client.server, new ServerboundPlayerActionPacket(action, BlockPos.ZERO, Direction.DOWN, 0));
            client.checkSlot(5, Items.COAL, 4 - i);
            if (i == 2) client.itemSpawn(Items.GOLD_NUGGET, 2);
            observations(client, messages, events[i]);
        }
        client.send(client.server, new ServerboundSetCarriedItemPacket(0));
        client.checkQuiet(112);
    }

    private static void milk(LocalClient client) throws Exception {
        // The cauldron pour and the listener's apple replacement left an
        // empty bucket in slot six and another in the off hand.
        client.send(client.server, new ServerboundSetCarriedItemPacket(6));
        client.command("summon minecraft:cow 1578.5 64 40.5");
        int cow = -1;
        java.util.UUID uuid = null;
        boolean corrected = false;
        var hit = new Vec3(0, 0.75, 0);
        long deadline = System.nanoTime() + 10_000_000_000L;
        while (System.nanoTime() < deadline) {
            var packet = client.next(Packet.class);
            if (packet instanceof ClientboundKeepAlivePacket ping) {
                client.send(client.server, new ServerboundKeepAlivePacket(ping.getId()));
            } else if (packet instanceof ClientboundAddEntityPacket spawn && spawn.getType() == EntityTypes.COW) {
                cow = spawn.getId();
                uuid = spawn.getUUID();
                client.send(client.server, new ServerboundInteractPacket(cow, InteractionHand.MAIN_HAND, hit, false));
            } else if (packet instanceof ClientboundContainerSetContentPacket menu) {
                if (cow < 0 || corrected || menu.containerId() != 0 || !menu.carriedItem().isEmpty()) {
                    throw new AssertionError("Unexpected milk correction " + menu);
                }
                for (int slot : List.of(42, 45)) {
                    var stack = menu.items().get(slot);
                    if (!stack.is(Items.BUCKET) || stack.getCount() != 1) throw new AssertionError("Lost bucket " + slot);
                }
                corrected = true;
                client.send(client.server, new ServerboundInteractPacket(cow, InteractionHand.OFF_HAND, hit, false));
            } else if (packet instanceof ClientboundSetPlayerInventoryPacket slot && (slot.slot() == 6 || slot.slot() == 40)) {
                if (!corrected || slot.slot() != 40 || !slot.contents().is(Items.HONEY_BOTTLE)
                    || slot.contents().getCount() != 2) throw new AssertionError("Incorrect milk exchange " + slot);
                feed(client, cow, hit);
                Bootstrap.realStdoutPrintln("CLIENT VERIFIED COW " + uuid.toString().replace("-", ""));
                return;
            }
        }
        throw new AssertionError("Incomplete milking of " + cow + " corrected=" + corrected);
    }

    private static void feed(LocalClient client, int cow, Vec3 hit) throws Exception {
        var swap = new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.SWAP_ITEM_WITH_OFFHAND,
            BlockPos.ZERO, Direction.DOWN, 0);
        client.send(client.server, new ServerboundSetCarriedItemPacket(8));
        client.send(client.server, new ServerboundInteractPacket(cow, InteractionHand.MAIN_HAND, hit, false));
        // The veto still spends one. Switch hands, preserving both honey bottles.
        feedSlot(client, 8, Items.WHEAT, 2, false);
        client.send(client.server, swap);
        feedSlot(client, 8, Items.HONEY_BOTTLE, 2, false);
        feedSlot(client, 40, Items.WHEAT, 2, false);
        // The listener sets a negative duration first. That feed still
        // emits hearts, and this cow is immediately eligible again.
        for (int left = 1; left >= 0; left--) {
            client.send(client.server, new ServerboundInteractPacket(cow, InteractionHand.OFF_HAND, hit, false));
            feedSlot(client, 40, Items.WHEAT, left, true);
        }
        client.send(client.server, swap);
        feedSlot(client, 8, Items.AIR, 0, false);
        feedSlot(client, 40, Items.HONEY_BOTTLE, 2, false);
    }

    private static void feedSlot(LocalClient client, int index, Item item, int count, boolean expectHeart)
            throws Exception {
        boolean changed = false, heart = false;
        long deadline = System.nanoTime() + 10_000_000_000L;
        while (!changed || heart != expectHeart) {
            if (System.nanoTime() >= deadline) throw new AssertionError("Missing feed update for slot " + index);
            var packet = client.next(Packet.class);
            if (packet instanceof ClientboundKeepAlivePacket ping) {
                client.send(client.server, new ServerboundKeepAlivePacket(ping.getId()));
            } else if (packet instanceof ClientboundEntityEventPacket event
                    && event.getEventId() == net.minecraft.world.entity.EntityEvent.IN_LOVE_HEARTS) {
                if (heart || !expectHeart) throw new AssertionError("Unexpected feed hearts");
                heart = true;
            } else if (packet instanceof ClientboundSetPlayerInventoryPacket slot) {
                var stack = slot.contents();
                if (changed || slot.slot() != index || (count == 0 ? !stack.isEmpty()
                    : !stack.is(item) || stack.getCount() != count)) throw new AssertionError("Incorrect feed " + slot);
                changed = true;
            }
        }
    }

    private static void fillMaps(LocalClient client) throws Exception {
        client.send(client.server, new ServerboundSetCarriedItemPacket(0));
        for (int id = 0; id < 2; id++) {
            client.send(client.server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 120 + id, 0, 0));
            // A cow and the first map can keep publishing between requests.
            boolean sound = false, spent = false, added = false;
            long deadline = System.nanoTime() + 10_000_000_000L;
            for (;;) {
                if (System.nanoTime() >= deadline) throw new AssertionError("Missing map acknowledgement " + id);
                var packet = client.next(Packet.class);
                if (packet instanceof ClientboundKeepAlivePacket ping) {
                    client.send(client.server, new ServerboundKeepAlivePacket(ping.getId()));
                } else if (packet instanceof ClientboundSoundEntityPacket play
                        && play.getSound().value() == SoundEvents.UI_CARTOGRAPHY_TABLE_TAKE_RESULT) {
                    sound = true;
                } else if (packet instanceof ClientboundSetPlayerInventoryPacket slot) {
                    var stack = slot.contents();
                    if (slot.slot() == 0) {
                        spent = stack.is(Items.MAP) && stack.getCount() == 2 - id;
                    } else if (slot.slot() == 8 + id) {
                        var name = stack.get(DataComponents.CUSTOM_NAME);
                        added = stack.is(Items.FILLED_MAP) && stack.get(DataComponents.MAP_ID).id() == id
                            && stack.getCount() == 1 + id && (id == 0 ? name == null : name.getString().equals("Orchard"));
                    }
                } else if (packet instanceof ClientboundBlockChangedAckPacket ack) {
                    if (ack.sequence() != 120 + id || !sound || !spent || !added) {
                        throw new AssertionError("Map " + id + " sound=" + sound + " spent=" + spent + " added=" + added);
                    }
                    break;
                }
            }
        }
    }

    public static void main(String[] args) throws Exception {
        // Bootstrap redirects standard error to an asynchronous logger.
        // Preserve the client stack trace even when the JVM exits immediately.
        var errors = System.err;
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, Integer.parseInt(args[0]), "Gardener", null);
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
            client.initialView(false);
            commands(client);
            controls(client);
            // Keep wheat growth and grass decay under temporary blocks from
            // inserting unrelated updates into the ordered packet checks.
            randomTickSpeed(client, 0);
            client.command("gamerule show_advancement_messages false");
            client.message(net.minecraft.network.chat.Component.translatable("commands.gamerule.set",
                "show_advancement_messages", "false").getString());
            movement(client);
            path(client);
            swaps(client);
            client.send(client.server, new ServerboundPlayerActionPacket(
                ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK, LiveClient.TARGET, Direction.UP, 1));
            client.checkUpdate(LiveClient.TARGET, Blocks.GRASS_BLOCK);
            client.checkBlockAck(1);
            client.breakBlock(LiveClient.TARGET, 2);
            client.give(36, Items.DIRT, 2);
            LiveClient.place(client, InteractionHand.MAIN_HAND, 3, Blocks.AIR);
            client.give(36, Items.STONE, 2);
            LiveClient.place(client, InteractionHand.MAIN_HAND, 4, Blocks.STONE);
            buckets(client);
            cauldron(client);
            fertilize(client);
            candle(client);
            bamboo(client);
            client.checkQuiet(10);
            Bootstrap.realStdoutPrintln("CLIENT VERIFIED EDITS, BUCKETS, CAULDRON AND FERTILIZATION OVERRIDES");
            // Keep the entity and chunks present until the external driver
            // has seen the plugin's region and entity callbacks.
            System.in.read();
            client.travelWithPostTeleport("tp 1576.5 64 40.5", new Vec3(1576.5, 64, 40.5), 2, 98);
            client.command("garden status");
            client.message("Garden garden true true false true");
            vitals(client);
            eat(client);
            awards(client);
            randomTickSpeed(client, 5);
            throwsFromHand(client);
            milk(client);
            fillMaps(client);
            Bootstrap.realStdoutPrintln("CLIENT VERIFIED COMMANDS ON TWO OWNERS");
            System.in.read();
        } catch (Throwable failure) {
            failure.printStackTrace(errors);
            throw failure;
        }
    }
}
