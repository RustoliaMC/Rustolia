import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.atomic.AtomicReference;
import net.kyori.adventure.text.Component;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.entity.Arrow;
import org.bukkit.entity.Item;
import org.bukkit.entity.FishHook;
import org.bukkit.entity.Player;
import org.bukkit.entity.Projectile;
import org.bukkit.entity.Snowball;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.event.player.PlayerDropItemEvent;
import org.bukkit.event.player.PlayerFishEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.ItemStack;
import org.bukkit.plugin.Plugin;
import org.bukkit.util.Vector;

final class LaneCRegression {
    static void blockStack(Inventory inventory, Inventory secondView) {
        inventory.setItem(1, ItemStack.of(Material.EMERALD, 4));
        var retained = inventory.getItem(1);
        retained.setAmount(2);
        retained.editMeta(meta -> meta.displayName(Component.text("Edited in place")));
        var current = secondView.getItem(1);
        check(current.getAmount() == 2 && current.isSimilar(retained), "Block slot lost an in-place edit");
        inventory.setItem(1, ItemStack.of(Material.DIAMOND, 3));
        retained.setAmount(1);
        check(secondView.getItem(1).equals(ItemStack.of(Material.DIAMOND, 3)),
            "A retained block stack overwrote its replacement");
        inventory.clear(1);
    }

    static void playerStack(Player player) {
        var inventory = player.getInventory();
        var saved = inventory.getContents();
        int held = inventory.getHeldItemSlot();
        try {
            inventory.setHeldItemSlot(1);
            inventory.setItem(1, ItemStack.of(Material.STONE, 5));
            inventory.setItem(2, ItemStack.of(Material.COBBLESTONE, 6));
            var retained = inventory.getItem(EquipmentSlot.HAND);
            inventory.setHeldItemSlot(2);
            retained.setAmount(3);
            var clone = retained.clone();
            clone.setAmount(1);
            check(inventory.getItem(1).getAmount() == 3 && inventory.getItemInMainHand().getAmount() == 6,
                "Held stack followed the selected slot or a clone wrote through");
            inventory.getContents()[1].setAmount(0);
            check(inventory.getItem(1) == null, "Zero amount left a player inventory stack");
        } finally {
            inventory.setContents(saved);
            inventory.setHeldItemSlot(held);
        }
    }

    static void inventoryOperations(Player player, Plugin plugin) {
        var inventory = player.getInventory();
        var saved = Arrays.stream(inventory.getContents())
            .map(stack -> stack == null ? null : stack.clone()).toArray(ItemStack[]::new);
        var listener = new Listener() {};
        var callbackItem = new AtomicReference<Item>();
        var eventItem = new AtomicReference<Item>();
        var events = Bukkit.getPluginManager();
        var motion = new Vector(0.5, 0.5, 0.0);
        events.registerEvent(PlayerDropItemEvent.class, listener, EventPriority.NORMAL, (registered, event) -> {
            var drop = (PlayerDropItemEvent) event;
            if (drop.getPlayer() == player) {
                eventItem.set(drop.getItemDrop());
                if (drop.getItemDrop().getItemStack().getType() == Material.GOLD_INGOT) drop.setCancelled(true);
                if (callbackItem.get() == drop.getItemDrop()) {
                    check(motion.equals(drop.getItemDrop().getVelocity()), "Drop listener ran before the initializer");
                }
            }
        }, plugin);
        try {
            player.setItemInHand(ItemStack.of(Material.IRON_INGOT, 4));
            check(inventory.getItemInMainHand().getAmount() == 4, "Legacy hand setter missed the selected slot");
            inventory.setItemInOffHand(ItemStack.of(Material.IRON_INGOT, 8));
            var thrown = player.dropItem(EquipmentSlot.OFF_HAND, 3, true, item -> {
                callbackItem.set(item);
                item.setPickupDelay(23);
                item.setVelocity(motion);
            });
            check(thrown != null && thrown == callbackItem.get() && thrown == eventItem.get()
                && thrown.getItemStack().getAmount() == 3 && thrown.getPickupDelay() == 23
                && motion.equals(thrown.getVelocity())
                && inventory.getItemInOffHand().getAmount() == 5 && inventory.getItemInMainHand().getAmount() == 4,
                "Slot drop used the wrong stack, count, callback order, or entity");
            thrown.remove();
            inventory.setItemInOffHand(ItemStack.of(Material.GOLD_INGOT, 5));
            check(player.dropItem(EquipmentSlot.OFF_HAND, 2) == null && inventory.getItemInOffHand().getAmount() == 5,
                "Cancelling a drop did not restore the source slot");

            var full = new ItemStack[36];
            Arrays.setAll(full, ignored -> ItemStack.of(Material.STONE, 64));
            inventory.setStorageContents(full);
            inventory.setItemInOffHand(ItemStack.of(Material.IRON_INGOT, 63));
            var give = player.give(List.of(ItemStack.of(Material.IRON_INGOT, 3)), true);
            check(inventory.getItemInOffHand().getAmount() == 64 && give.leftovers().size() == 1
                && give.leftovers().iterator().next().getAmount() == 2 && give.drops().size() == 1,
                "Give lost its partial insertion or overflow result");
            give.drops().forEach(Item::remove);
        } finally {
            HandlerList.unregisterAll(listener);
            inventory.setContents(saved);
        }
    }

    static void projectileOperations(Player player, Plugin plugin) {
        var listener = new Listener() {};
        var initialized = new AtomicReference<Projectile>();
        var launched = new ArrayList<Projectile>();
        var original = new Vector(0.25, 0.5, 0.75);
        var edited = new Vector(-0.5, 0.25, 0.0);
        Bukkit.getPluginManager().registerEvent(ProjectileLaunchEvent.class, listener, EventPriority.NORMAL,
            (registered, event) -> {
                var launch = (ProjectileLaunchEvent) event;
                if (launch.getEntity().getShooter() != player) return;
                launched.add(launch.getEntity());
                if (launch.getEntity() instanceof Snowball) launch.setCancelled(true);
            }, plugin);
        try {
            var arrow = player.launchProjectile(Arrow.class, original, entity -> {
                initialized.set(entity);
                check(entity.getShooter() == player && !entity.isValid() && entity.getVelocity().equals(original),
                    "Initializer saw an incorrect shooter, publication state or velocity");
                entity.setVelocity(edited);
            });
            check(arrow == initialized.get() && launched.equals(List.of(arrow)) && arrow.isValid()
                && arrow.getVelocity().equals(edited) && Bukkit.getEntity(arrow.getUniqueId()) == arrow,
                "Arrow initialization, launch and world lookup did not share one entity");
            arrow.remove();
            var snowball = player.launchProjectile(Snowball.class, new Vector());
            check(launched.getLast() == snowball && !snowball.isValid()
                && Bukkit.getEntity(snowball.getUniqueId()) == null, "Cancelled snowball was published");
            var booster = ItemStack.of(Material.FIREWORK_ROCKET);
            booster.editMeta(org.bukkit.inventory.meta.FireworkMeta.class, meta -> meta.setPower(2));
            var rocket = player.fireworkBoost(booster);
            check(rocket != null && launched.getLast() == rocket && rocket.getAttachedTo() == player
                && rocket.getShooter() == player && rocket.isValid() && rocket.getFireworkMeta().getPower() == 2,
                "Boost did not attach a live rocket with the provided components");
            rocket.remove();
        } finally {
            HandlerList.unregisterAll(listener);
        }
    }

    static void fishingOperations(Player player, Plugin plugin) {
        var listener = new Listener() {};
        var inventory = player.getInventory();
        var saved = inventory.getItemInMainHand().clone();
        var reeled = new AtomicReference<FishHook>();
        var failure = new AtomicReference<String>();
        Bukkit.getPluginManager().registerEvent(PlayerFishEvent.class, listener, EventPriority.NORMAL,
            (registered, event) -> {
                var reel = (PlayerFishEvent) event;
                if (reel.getPlayer() != player || reel.getState() != PlayerFishEvent.State.REEL_IN) return;
                var hook = reel.getHook();
                reeled.set(hook);
                if (hook.getMinLureTime() != 7 || hook.getTimeUntilBite() != 9) {
                    failure.set("The fishing event did not see live timing edits");
                }
                hook.setWaitTime(9);
                hook.setHookedEntity(null);
                if (hook.getWaitTime() != 9 || hook.pullHookedEntity()) {
                    failure.set("Fishing event edits did not update the hook immediately");
                }
            }, plugin);
        try {
            player.setItemInHand(ItemStack.of(Material.FISHING_ROD));
            var hook = player.launchProjectile(FishHook.class, new Vector());
            check(player.getFishHook() == hook && hook.isValid(), "Player lookup returned the wrong live hook");
            hook.setLureTime(7, 8);
            hook.setTimeUntilBite(9);
            var target = player.dropItem(ItemStack.of(Material.EMERALD));
            check(target != null && target.isValid(), "Fishing test target did not spawn");
            try {
                hook.setHookedEntity(target);
                var before = target.getVelocity();
                check(hook.getHookedEntity() == target && hook.pullHookedEntity()
                    && !target.getVelocity().equals(before), "Hook target or pull did not reach native state");
                hook.setHookedEntity(null);
            } finally {
                target.remove();
            }
            check(hook.retrieve(EquipmentSlot.HAND) == 0 && reeled.get() == hook && !hook.isValid(),
                "Retrieval did not dispatch with and retire the same live hook");
            check(failure.get() == null, failure.get());
        } finally {
            HandlerList.unregisterAll(listener);
            player.setItemInHand(saved);
        }
    }

    private static void check(boolean condition, String detail) {
        if (!condition) throw new AssertionError(detail);
    }
}
