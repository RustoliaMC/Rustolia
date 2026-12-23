import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.lang.foreign.Arena;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.time.Instant;
import java.util.BitSet;
import java.util.Optional;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;
import net.minecraft.SharedConstants;
import net.minecraft.network.chat.LastSeenMessages;
import net.minecraft.network.protocol.game.ServerboundChatPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.block.BlockFace;
import org.bukkit.block.data.type.Bed;
import org.bukkit.conversations.Conversable;
import org.bukkit.conversations.ConversationContext;
import org.bukkit.conversations.ConversationFactory;
import org.bukkit.conversations.Prompt;
import org.bukkit.conversations.StringPrompt;
import org.bukkit.entity.Cow;
import org.bukkit.entity.Player;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.EntityMountEvent;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.player.PlayerItemConsumeEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.plugin.Plugin;
import static org.mockito.Mockito.*;

/** Independent live regressions. Arguments are the native library and one issue number. */
@SuppressWarnings({"deprecation", "removal"})
public final class Wave115LaneAProbe implements Listener {
    private final Plugin plugin = mock(Plugin.class);
    private final CompletableFuture<Void> done = new CompletableFuture<>();
    private final CompletableFuture<Void> ready = new CompletableFuture<>();
    private final CompletableFuture<Void> disconnect = new CompletableFuture<>();
    private final CompletableFuture<String> consoleInput = new CompletableFuture<>();
    private final CompletableFuture<String> chatInput = new CompletableFuture<>();
    private int consumed;
    private boolean veto;
    private boolean vetoSleep;

    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }

    private void verify(Runnable callback) {
        try { callback.run(); }
        catch (Throwable error) { done.completeExceptionally(error); }
    }

    private <T extends Event> void listen(Class<T> type, Consumer<T> body) {
        Bukkit.getPluginManager().registerEvent(type, this, EventPriority.NORMAL, (listener, event) -> {
            if (type.isInstance(event)) verify(() -> body.accept(type.cast(event)));
        }, plugin);
    }

    private void later(Player player, Runnable callback) {
        player.getScheduler().runDelayed(plugin, ignored -> verify(callback), null, 8);
    }

    private void items(Player player) {
        player.getInventory().setItemInOffHand(ItemStack.of(Material.SHIELD));
        player.startUsingItem(EquipmentSlot.OFF_HAND);
        check(player.getActiveItemHand() == EquipmentSlot.OFF_HAND && player.isHandRaised()
            && !player.isBlocking(), "shield starts below blocking threshold");
        int duration = player.getActiveItemRemainingTime();
        player.setItemInUseTicks(duration - 5);
        check(player.isBlocking() && player.getHandRaisedTime() == 5, "native guard timer");
        try {
            player.setActiveItemRemainingTime(duration + 1);
            throw new AssertionError("accepted excessive duration");
        } catch (IllegalArgumentException expected) {
            check(player.getActiveItemUsedTime() == 5, "rejected edit changed timer");
        }
        later(player, () -> {
            check(player.isBlocking() && player.getActiveItemUsedTime() > 5, "owner did not advance use");
            player.clearActiveItem();
            check(!player.hasActiveItem() && !player.isBlocking(), "clear did not stop guard");
            player.setGameMode(org.bukkit.GameMode.SURVIVAL);
            player.getInventory().setItemInMainHand(ItemStack.of(Material.APPLE, 2));
            player.startUsingItem(EquipmentSlot.HAND);
            player.completeUsingActiveItem();
            later(player, () -> {
                check(consumed == 1 && !player.hasActiveItem()
                    && player.getInventory().getItemInMainHand().getAmount() == 1, "forced consumption");
                done.complete(null);
            });
        });
    }

    private void sleep(Player player) {
        var world = player.getWorld();
        var head = new Location(world, 42, 64, 40);
        var foot = head.clone().subtract(1, 0, 0);
        player.setRespawnLocation(head, false);
        check(head.equals(player.getRespawnLocation(true))
            && head.equals(player.getRespawnLocationAsync(false).getNow(Optional.empty()).orElseThrow()),
            "saved point changed");
        check(player.getRespawnLocationAsync(true).getNow(null).isEmpty(), "missing bed accepted");
        try {
            player.getBedLocation();
            throw new AssertionError("awake player has a bed");
        } catch (IllegalStateException expected) {
            check(!player.isSleeping(), "awake state");
        }
        for (var part : Bed.Part.values()) {
            var data = (Bed) Material.RED_BED.createBlockData();
            data.setFacing(BlockFace.EAST);
            data.setPart(part);
            (part == Bed.Part.HEAD ? head : foot).getBlock().setBlockData(data, false);
        }
        var safe = player.getRespawnLocationAsync(true).getNow(null).orElseThrow();
        check(safe.getWorld() == world && !head.equals(safe), "stand-up location");
        vetoSleep = true;
        check(!player.sleep(foot, true) && !player.isSleeping(), "cancelled bed entry");
        vetoSleep = false;
        player.setSleepingIgnored(true);
        check(player.sleep(foot, true) && head.equals(player.getBedLocation()), "forced sleep resolves head");
        later(player, () -> {
            check(player.isSleeping() && player.getSleepTicks() > 0 && head.equals(player.getBedLocation())
                && ((Bed) head.getBlock().getBlockData()).isOccupied(), "committed occupied bed");
            player.wakeup(false);
            check(!player.isSleeping() && player.isSleepingIgnored(), "wake and sleep vote");
            later(player, () -> {
                check(!player.isSleeping() && player.isSleepingIgnored()
                    && !((Bed) head.getBlock().getBlockData()).isOccupied(), "committed wake and vote");
                head.getBlock().setType(Material.AIR, false);
                check(player.getRespawnLocationAsync(true).getNow(null).isEmpty(), "destroyed bed accepted");
                done.complete(null);
            });
        });
    }

    private void prompt(Conversable sender, String text, CompletableFuture<String> answer) {
        var conversation = new ConversationFactory(plugin).withLocalEcho(true).withFirstPrompt(new StringPrompt() {
            @Override public String getPromptText(ConversationContext context) { return text; }
            @Override public Prompt acceptInput(ConversationContext context, String input) {
                answer.complete(input);
                return Prompt.END_OF_CONVERSATION;
            }
        }).buildConversation(sender);
        if (text.equals("disconnect")) conversation.addConversationAbandonedListener(event -> {
            check(!event.gracefulExit() && !sender.isConversing(), "disconnect did not abandon conversation");
            disconnect.complete(null);
        });
        conversation.begin();
        check(sender.isConversing(), "conversation did not start");
    }

    private void mounts(Player player) {
        var cow = player.getWorld().spawn(player.getLocation(), Cow.class);
        veto = true;
        check(!player.addPassenger(cow) && player.isEmpty(), "cancelled mount");
        veto = false;
        check(player.addPassenger(cow) && cow.getVehicle() == player, "mob riding player");
        check(!cow.addPassenger(player), "mount cycle");
        later(player, () -> {
            check(player.getPassenger() == cow && player.eject() && cow.getVehicle() == null, "eject");
            check(cow.addPassenger(player) && player.getVehicle() == cow, "player riding mob");
            later(player, () -> {
                check(player.isInsideVehicle() && player.getVehicle() == cow
                    && cow.getPassengers().getFirst() == player, "stable native seat");
                check(player.leaveVehicle() && !player.isInsideVehicle() && cow.isEmpty(), "dismount");
                done.complete(null);
            });
        });
    }

    private void client(int issue, PipedOutputStream console) {
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, Bukkit.getPort(), "LaneProbe", null,
                net.minecraft.server.level.ClientInformation.createDefault(),
                ((org.bukkit.craftbukkit.CraftServer) Bukkit.getServer()).getServer().registryAccess());
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
            client.command("laneprobe");
            if (issue == 502) {
                ready.get(10, TimeUnit.SECONDS);
                console.write("  console text  \n".getBytes(StandardCharsets.UTF_8));
                console.flush();
                check("  console text  ".equals(consoleInput.get(5, TimeUnit.SECONDS)), "console input");
                client.message("answer");
                var seen = new LastSeenMessages.Update(0, new BitSet(), LastSeenMessages.EMPTY.computeChecksum());
                client.send(client.server, new ServerboundChatPacket("private", Instant.now(), 42, Optional.empty(), seen));
                check("private".equals(chatInput.get(5, TimeUnit.SECONDS)), "conversation input");
                client.message("private");
                client.command("abandonprobe");
                client.message("disconnect");
            } else done.get(30, TimeUnit.SECONDS);
        } catch (Throwable error) { done.completeExceptionally(error); }
    }

    private void run(Path library, int issue) throws Throwable {
        doReturn(true).when(plugin).isEnabled();
        doReturn("LaneProbe").when(plugin).getName();
        var previous = System.in;
        try (var arena = Arena.ofShared(); var pipe = new PipedInputStream(); var console = new PipedOutputStream(pipe)) {
            System.setIn(pipe);
            var host = PluginProbe.launcher(arena, library);
            listen(PlayerItemConsumeEvent.class, event -> consumed++);
            listen(org.bukkit.event.player.PlayerBedEnterEvent.class, event -> {
                if (vetoSleep) event.setCancelled(true);
            });
            listen(EntityMountEvent.class, event -> { if (veto) event.setCancelled(true); });
            listen(PlayerCommandPreprocessEvent.class, event -> {
                var player = event.getPlayer();
                if (event.getMessage().equals("/abandonprobe")) {
                    event.setCancelled(true);
                    check(!player.isConversing(), "prompt did not finish");
                    prompt(player, "disconnect", new CompletableFuture<>());
                } else if (event.getMessage().equals("/laneprobe")) {
                    event.setCancelled(true);
                    switch (issue) {
                        case 484 -> later(player, () -> items(player));
                        case 501 -> later(player, () -> sleep(player));
                        case 502 -> { prompt(player, "answer", chatInput); ready.complete(null); }
                        case 503 -> later(player, () -> mounts(player));
                        default -> throw new AssertionError("Unknown issue " + issue);
                    }
                }
            });
            listen(ServerLoadEvent.class, event -> {
                if (issue == 501) Bukkit.getWorlds().getFirst().setTime(14_000);
                if (issue == 502) {
                    prompt(Bukkit.getConsoleSender(), "console", consoleInput);
                    disconnect.thenRun(() -> done.complete(null));
                }
                Thread.ofPlatform().daemon().start(() -> client(issue, console));
            });
            done.orTimeout(45, TimeUnit.SECONDS).whenCompleteAsync((ignored, failure) -> Bukkit.shutdown());
            host.runSession();
            done.join();
        } finally {
            System.setIn(previous);
            HandlerList.unregisterAll(this);
        }
        Bootstrap.realStdoutPrintln("Lane A regression passed #" + issue);
    }

    public static void main(String[] args) throws Throwable {
        var stderr = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        new Wave115LaneAProbe().run(Path.of(args[0]).toAbsolutePath(), Integer.parseInt(args[1]));
    }
}
