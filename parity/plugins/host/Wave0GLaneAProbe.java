import io.papermc.paper.event.player.PlayerClientLoadedWorldEvent;
import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.lang.foreign.Arena;
import java.net.Socket;
import java.nio.file.Path;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeModifier;
import org.bukkit.damage.DamageSource;
import org.bukkit.damage.DamageType;
import org.bukkit.entity.Cow;
import org.bukkit.entity.Player;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.PlayerDeathEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.EquipmentSlotGroup;
import org.bukkit.inventory.ItemStack;
import org.bukkit.plugin.Plugin;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

/** Run with a fresh plugin save and the native JVM library as argument. */
public final class Wave0GLaneAProbe implements Listener {
    private final CompletableFuture<Void> done = new CompletableFuture<>();
    private final Plugin plugin = mock(Plugin.class);
    private int checks;
    private int playerHits;

    private void check(boolean ok, String label) {
        if (!ok) throw new AssertionError(label);
        checks++;
    }

    private void verify(Runnable action) {
        try { action.run(); }
        catch (Throwable error) { done.completeExceptionally(error); }
    }

    private <T extends Event> void listen(Class<T> type, Consumer<T> action) {
        Bukkit.getPluginManager().registerEvent(type, this, EventPriority.NORMAL, (listener, raw) -> {
            if (type.isInstance(raw)) verify(() -> action.accept(type.cast(raw)));
        }, plugin);
    }

    private static boolean rejected(Runnable edit) {
        try { edit.run(); }
        catch (IllegalStateException expected) { return true; }
        return false;
    }

    private void testPlayer(Player player) {
        check(CompletableFuture.supplyAsync(() -> rejected(player::saveData) && rejected(player::loadData)
            && rejected(() -> player.setHealth(0)) && rejected(() -> player.setInvulnerable(true))).join(),
            "wrong owner");
        var inventory = player.getInventory();
        check(inventory == player.getEquipment(), "equipment identity");
        check(inventory.getHolder() == player && inventory.getSize() == 43 && inventory.getMaxStackSize() == 99
            && inventory.getContents().length == 43 && inventory.getStorageContents().length == 36
            && inventory.getArmorContents().length == 4 && inventory.getExtraContents().length == 3
            && inventory.getItem(EquipmentSlot.HAND).equals(inventory.getItemInMainHand()), "inspect inventory");
        player.getEquipment().setItem(EquipmentSlot.OFF_HAND, ItemStack.of(Material.APPLE));
        check(player.getInventory().getItemInOffHand().getType() == Material.APPLE, "offhand");
        inventory.setHelmet(ItemStack.of(Material.IRON_HELMET));
        check(player.getEquipment().getHelmet().getType() == Material.IRON_HELMET, "armor");
        inventory.setHelmet(null);
        var attack = player.getAttribute(Attribute.ATTACK_DAMAGE);
        check(player.getAttribute(Attribute.MOVEMENT_SPEED).getValue() > 0
            && player.getAttribute(Attribute.ATTACK_SPEED).getValue() == 4
            && player.getAttribute(Attribute.ARMOR).getBaseValue() == 0, "standard attributes");
        var bonus = new AttributeModifier(NamespacedKey.minecraft("probe"), 3,
            AttributeModifier.Operation.ADD_NUMBER, EquipmentSlotGroup.ANY);
        attack.setBaseValue(7);
        attack.addModifier(bonus);
        check(player.getAttribute(Attribute.ATTACK_DAMAGE).getValue() == 10, "player attribute");
        attack.removeModifier(bonus.getKey());
        check(attack.getValue() == 7, "remove modifier");
        var cow = player.getWorld().spawn(player.getLocation(), Cow.class);
        cow.setVelocity(new Vector(0.25, 0.5, -0.25));
        cow.setRotation(390, -95);
        check(cow.getVelocity().equals(new Vector(0.25, 0.5, -0.25)) && cow.getYaw() == 30 && cow.getPitch() == -90, "rotation");
        cow.setAI(false);
        cow.setCollidable(false);
        cow.setGravity(false);
        cow.setCanPickupItems(true);
        cow.setPersistent(false);
        cow.setRemoveWhenFarAway(false);
        check(!cow.hasAI() && !cow.isCollidable() && !cow.hasGravity() && cow.getCanPickupItems()
            && !cow.isPersistent() && !cow.getRemoveWhenFarAway(), "mob flags");
        var health = cow.getAttribute(Attribute.MAX_HEALTH);
        health.setBaseValue(26);
        health.addTransientModifier(bonus);
        check(cow.getMaxHealth() == 29 && health.getModifier(bonus.getKey()) != null, "mob attribute");
        health.removeModifier(bonus);
        cow.setHealth(22);
        cow.setNoDamageTicks(0);
        var source = DamageSource.builder(DamageType.MAGIC).build();
        cow.damage(7, source);
        check(cow.getHealth() == 22, "cancelled mob damage");
        cow.setMaximumNoDamageTicks(40);
        cow.damage(2, source);
        check(cow.getHealth() == 20 && cow.getLastDamageCause().getDamageSource() == source, "typed mob damage");
        cow.damage(1, source);
        check(cow.getHealth() == 20 && cow.getNoDamageTicks() == 40, "mob cooldown");
        cow.damage(4, source);
        check(cow.getHealth() == 18 && cow.getLastDamage() == 4, "mob stronger hit");
        cow.remove();
        player.setInvulnerable(true);
        player.setMaximumNoDamageTicks(30);
        player.setNoDamageTicks(25);
        player.setLastDamage(6);
        player.setAbsorptionAmount(2);
        check(player.isInvulnerable() && player.getMaximumNoDamageTicks() == 30 && player.getNoDamageTicks() == 25
            && player.getLastDamage() == 6 && player.getAbsorptionAmount() == 2, "combat setters");
        player.damage(8, source);
        check(player.getHealth() == 20, "invulnerability");
        player.setInvulnerable(false);
        player.setGameMode(org.bukkit.GameMode.SURVIVAL);
        player.setHealth(17);
        attack.addTransientModifier(bonus);
        player.saveData();
        player.setHealth(9);
        player.loadData();
        player.getScheduler().runDelayed(plugin, task -> verify(() -> {
            check(player.getHealth() == 17, "profile reload " + player.getHealth());
            check(attack.getValue() == 7 && attack.getModifier(bonus.getKey()) == null, "profile modifiers");
            check(player.getGameMode() == org.bukkit.GameMode.SURVIVAL, "survival mode");
            player.setNoDamageTicks(0);
            player.setInvulnerable(true);
            player.damage(5, source);
            check(player.getHealth() == 17, "survival invulnerability");
            player.setInvulnerable(false);
            player.setAbsorptionAmount(2);
            player.damage(7, source);
            check(player.getHealth() == 17 && player.getAbsorptionAmount() == 2, "cancelled player damage");
            player.damage(5, source);
            check(player.getHealth() == 14 && player.getAbsorptionAmount() == 0
                && player.getLastDamageCause().getDamageSource() == source, "typed player damage");
            player.damage(4, source);
            check(player.getHealth() == 14 && player.getNoDamageTicks() == 30, "player cooldown");
            player.getScheduler().runDelayed(plugin, later -> verify(() -> {
                check(player.getNoDamageTicks() < 30 && player.getNoDamageTicks() > 0, "cooldown countdown");
                check(player.getHealth() == 14 && player.getAbsorptionAmount() == 0,
                    "committed damage " + player.getHealth() + " absorption " + player.getAbsorptionAmount());
                check(playerHits == 1, "single damage event");
                player.getScheduler().runDelayed(plugin, expired -> verify(() -> {
                    check(player.getNoDamageTicks() == 0, "cooldown expiry");
                    player.setHealth(0);
                    check(player.getHealth() == 0, "pending death");
                }), null, 30);
            }), null, 5);
        }), null, 10);
    }

    private void run(Path library) throws Throwable {
        doReturn(true).when(plugin).isEnabled();
        doReturn("LivingProbe").when(plugin).getName();
        var input = System.in;
        try (var arena = Arena.ofShared(); var pipe = new PipedInputStream(); var console = new PipedOutputStream(pipe)) {
            System.setIn(pipe);
            var host = PluginProbe.launcher(arena, library);
            // Isolate damage from natural survival regeneration.
            listen(org.bukkit.event.entity.EntityRegainHealthEvent.class, event -> event.setCancelled(true));
            listen(EntityDamageEvent.class, event -> {
                if (event.getDamage() == 7) event.setCancelled(true);
                if (event.getEntity() instanceof Player && event.getDamage() == 5) playerHits++;
            });
            listen(PlayerDeathEvent.class, event -> {
                check(event.getEntity().getHealth() == 0, "death event");
                done.complete(null);
            });
            listen(PlayerClientLoadedWorldEvent.class, event -> testPlayer(event.getPlayer()));
            listen(ServerLoadEvent.class, event -> Thread.ofPlatform().daemon().start(() -> {
                try (var socket = new Socket()) {
                    var client = new LocalClient(socket, Bukkit.getPort(), "LivingProbe", null,
                        net.minecraft.server.level.ClientInformation.createDefault(),
                        ((org.bukkit.craftbukkit.CraftServer) Bukkit.getServer()).getServer().registryAccess());
                    client.accept(client.join(new Vec3(40.5, 64, 40.5)));
                    // Continue draining the death packets until server shutdown.
                    while (true) client.receivePlayPacket();
                } catch (Throwable error) { done.completeExceptionally(error); }
            }));
            done.orTimeout(60, TimeUnit.SECONDS).whenCompleteAsync((ignored, failure) -> Bukkit.shutdown());
            host.runSession();
            done.join();
        } finally {
            System.setIn(input);
            HandlerList.unregisterAll(this);
        }
        Bootstrap.realStdoutPrintln("Living checks passed " + checks);
    }

    public static void main(String[] args) throws Throwable {
        var stderr = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        new Wave0GLaneAProbe().run(Path.of(args[0]).toAbsolutePath());
    }
}
