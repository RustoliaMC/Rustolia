package fixture;

import io.papermc.paper.event.player.PlayerClientLoadedWorldEvent;
import io.papermc.paper.datacomponent.item.WritableBookContent;
import io.papermc.paper.event.player.PlayerInsertLecternBookEvent;
import io.papermc.paper.event.player.PlayerLecternPageChangeEvent;
import org.bukkit.block.BlockFace;
import org.bukkit.event.Event.Result;
import org.bukkit.event.player.PlayerInteractEvent;
import org.bukkit.event.player.PlayerTakeLecternBookEvent;
import io.papermc.paper.event.player.PlayerMapFilledEvent;
import io.papermc.paper.datacomponent.DataComponentTypes;
import io.canvasmc.canvas.event.EntityTeleportAsyncEvent;
import io.canvasmc.canvas.event.PlayerPostRespawnAsyncEvent;
import io.canvasmc.canvas.event.PlayerRespawnAsyncEvent;
import io.papermc.paper.event.player.AbstractRespawnEvent;
import io.papermc.paper.event.player.AsyncChatDecorateEvent;
import io.papermc.paper.event.player.AsyncChatEvent;
import io.papermc.paper.event.world.WorldGameRuleChangeEvent;
import io.papermc.paper.event.world.WorldDifficultyChangeEvent;
import org.bukkit.GameRules;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.PlayerDeathEvent;
import org.bukkit.event.entity.EntityExhaustionEvent;
import org.bukkit.event.entity.EntityRegainHealthEvent;
import org.bukkit.event.entity.FoodLevelChangeEvent;
import org.bukkit.event.player.PlayerItemConsumeEvent;
import com.destroystokyo.paper.event.player.PlayerPickupExperienceEvent;
import org.bukkit.event.player.PlayerExpChangeEvent;
import org.bukkit.event.player.PlayerExpCooldownChangeEvent;
import org.bukkit.event.player.PlayerLevelChangeEvent;
import org.bukkit.event.player.PlayerItemMendEvent;
import org.bukkit.event.player.PlayerAttemptPickupItemEvent;
import org.bukkit.event.player.PlayerDropItemEvent;
import org.bukkit.event.player.PlayerPickupItemEvent;
import org.bukkit.event.entity.EntityPickupItemEvent;
import org.bukkit.entity.ExperienceOrb;
import org.bukkit.event.player.PlayerBedEnterEvent;
import org.bukkit.event.player.PlayerBedLeaveEvent;
import org.bukkit.event.player.PlayerBucketEmptyEvent;
import org.bukkit.event.player.PlayerBucketEvent;
import org.bukkit.event.player.PlayerBucketFillEvent;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.player.PlayerGameModeChangeEvent;
import org.bukkit.event.player.PlayerInputEvent;
import org.bukkit.event.player.PlayerItemHeldEvent;
import org.bukkit.event.player.PlayerMoveEvent;
import org.bukkit.event.player.PlayerRespawnEvent;
import org.bukkit.event.player.PlayerSwapHandItemsEvent;
import org.bukkit.event.player.PlayerTeleportEvent;
import org.bukkit.event.player.PlayerToggleFlightEvent;
import org.bukkit.event.player.PlayerToggleSneakEvent;
import org.bukkit.event.player.PlayerToggleSprintEvent;
import io.papermc.paper.threadedregions.scheduler.ScheduledTask;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.entity.Player;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.block.data.Ageable;
import org.bukkit.block.data.Levelled;
import org.bukkit.block.data.type.Bamboo;
import org.bukkit.event.EventHandler;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.inventory.InventoryCloseEvent;
import org.bukkit.event.inventory.InventoryMoveItemEvent;
import org.bukkit.event.inventory.InventoryPickupItemEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.block.BlockDropItemEvent;
import org.bukkit.event.block.BlockFertilizeEvent;
import org.bukkit.event.block.BlockIgniteEvent;
import org.bukkit.event.block.BlockPlaceEvent;
import org.bukkit.event.block.BlockRedstoneEvent;
import org.bukkit.event.block.BlockSpreadEvent;
import org.bukkit.event.block.CauldronLevelChangeEvent;
import org.bukkit.event.block.SignChangeEvent;
import org.bukkit.block.sign.Side;
import io.papermc.paper.event.packet.UncheckedSignChangeEvent;
import org.bukkit.plugin.java.JavaPlugin;
import org.bukkit.event.player.AsyncPlayerChatEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerQuitEvent;

/** An ordinary Folia plugin. Protect each player's first grass block and
 * veto dirt placement. Other edits pass through to the game. */
public final class GardenGuard extends JavaPlugin implements Listener {
    private ScheduledTask first;
    private final Set<UUID> warned = ConcurrentHashMap.newKeySet();
    private final Set<UUID> guarded = ConcurrentHashMap.newKeySet();
    private final Set<UUID> tracing = ConcurrentHashMap.newKeySet();
    private final Set<UUID> slotSnapshots = ConcurrentHashMap.newKeySet();
    private final Set<UUID> waitingForClose = ConcurrentHashMap.newKeySet();
    private final Set<UUID> pours = ConcurrentHashMap.newKeySet();
    private final Set<UUID> fills = ConcurrentHashMap.newKeySet();
    private final Set<UUID> falls = ConcurrentHashMap.newKeySet();
    private final Set<UUID> freefall = ConcurrentHashMap.newKeySet();
    private final ConcurrentHashMap<UUID, String> deathTrials = new ConcurrentHashMap<>();
    private final ConcurrentHashMap<UUID, Boolean> respawns = new ConcurrentHashMap<>();
    private final Set<UUID> placed = ConcurrentHashMap.newKeySet();
    private final ConcurrentHashMap<UUID, org.bukkit.Location> dirtClicks = new ConcurrentHashMap<>();
    private final Set<UUID> heals = ConcurrentHashMap.newKeySet();
    private final Set<UUID> meals = ConcurrentHashMap.newKeySet();
    private final Set<UUID> tasting = ConcurrentHashMap.newKeySet();
    private final Set<UUID> ores = ConcurrentHashMap.newKeySet();
    private final ConcurrentHashMap<UUID, Integer> diamondDrops = new ConcurrentHashMap<>();
    private final ConcurrentHashMap<UUID, UUID> pendingDiamonds = new ConcurrentHashMap<>();
    private final ConcurrentHashMap<UUID, Integer> attempts = new ConcurrentHashMap<>();
    private final ConcurrentHashMap<UUID, String> difficulties = new ConcurrentHashMap<>();
    private final ConcurrentHashMap<UUID, Integer> throwsOfCoal = new ConcurrentHashMap<>();
    private final ConcurrentHashMap<UUID, org.bukkit.permissions.PermissionAttachment> rowGrants = new ConcurrentHashMap<>();
    private final Set<UUID> vaultTests = ConcurrentHashMap.newKeySet();
    private final Set<UUID> awaitingInventoryUnload = ConcurrentHashMap.newKeySet();
    private final ConcurrentHashMap<UUID, UUID> pickups = new ConcurrentHashMap<>();
    private final java.util.concurrent.atomic.AtomicBoolean firstLever = new java.util.concurrent.atomic.AtomicBoolean(true);
    private final java.util.concurrent.atomic.AtomicBoolean firstPush = new java.util.concurrent.atomic.AtomicBoolean(true);
    private final java.util.concurrent.atomic.AtomicBoolean firstBedEnter = new java.util.concurrent.atomic.AtomicBoolean(true);
    private final java.util.concurrent.atomic.AtomicBoolean firstBedLeave = new java.util.concurrent.atomic.AtomicBoolean(true);
    private final java.util.concurrent.atomic.AtomicBoolean firstDeepSleep = new java.util.concurrent.atomic.AtomicBoolean(true);
    private final java.util.concurrent.atomic.AtomicInteger nightSkips = new java.util.concurrent.atomic.AtomicInteger();
    private final java.util.concurrent.atomic.AtomicInteger wheatAttempts = new java.util.concurrent.atomic.AtomicInteger();
    private final java.util.concurrent.atomic.AtomicInteger bambooSpreads = new java.util.concurrent.atomic.AtomicInteger();

    @Override public void onLoad() {
        getLogger().info("GardenGuard loaded");
    }

    @Override public void onEnable() {
        var manager = getServer().getPluginManager();
        if (!manager.isPluginEnabled("Foundation")) throw new IllegalStateException("Missing Foundation");
        manager.registerEvents(this, this);
        getCommand("garden").setExecutor(this);
        getCommand("garden").setTabCompleter(this);
        var fixtureWorld = Bukkit.getWorld("fixture");
        if (fixtureWorld == null) throw new AssertionError("No fixture world");
        fixtureWorld.setViewDistance(2);
        fixtureWorld.setSimulationDistance(2);
        first = Bukkit.getGlobalRegionScheduler().run(this, tick -> {
            var world = Bukkit.getWorld("fixture");
            if (world == null) throw new AssertionError("No fixture world");
            if (world.getGameRules().length != 58) throw new AssertionError("Available rules");
            if (!world.isGameRule("minecraft:random_tick_speed") || world.isGameRule("absent")) {
                throw new AssertionError("Rule lookup");
            }
            int before = world.getGameRuleValue(GameRules.RANDOM_TICK_SPEED);
            if (before != 3) throw new AssertionError("Initial speed " + before);
            if (!world.setGameRule(GameRules.RANDOM_TICK_SPEED, 7)) throw new AssertionError("Set speed");
            int after = world.getGameRuleValue(GameRules.RANDOM_TICK_SPEED);
            if (after != 4) throw new AssertionError("Adjusted speed " + after);
            if (!world.getGameRuleValue("random_tick_speed").equals("4")) throw new AssertionError("Legacy speed");
            if (world.getPVP()) throw new AssertionError("Nested PVP change");
            if (world.setGameRule(GameRules.BLOCK_DROPS, false)
                || !world.getGameRuleValue(GameRules.BLOCK_DROPS)) throw new AssertionError("Cancelled drops");
            try {
                world.setGameRule(GameRules.MAX_SNOW_ACCUMULATION_HEIGHT, 9);
                throw new AssertionError("Invalid rule update accepted");
            } catch (IllegalArgumentException expected) {
                getLogger().info("GardenGuard global " + Bukkit.isGlobalTickThread());
            }
        });
        getLogger().info("GardenGuard enabled");
    }

    @Override public boolean onCommand(CommandSender sender, Command command, String label, String[] args) {
        if (!command.getName().equals("garden")) throw new AssertionError("Unauthorized command reached executor");
        if (!(sender instanceof Player player) || args.length == 0) return false;
        if (args[0].equals("difficulty") && args.length == 1) {
            player.sendMessage("Difficulty " + difficulties.remove(player.getUniqueId()) + " now " + player.getWorld().getDifficulty());
            return true;
        }
        if (args[0].equals("vault")) {
            var chest = player.getEnderChest();
            if (chest.getHolder() != player || chest.getType() != org.bukkit.event.inventory.InventoryType.ENDER_CHEST
                || chest.getMaxStackSize() != 99 || !Bukkit.isOwnedByCurrentRegion(player)) {
                throw new AssertionError("Expected private inventory on the player owner");
            }
            var location = chest.getLocation();
            if (location == null ? !chest.getViewers().isEmpty() : !chest.getViewers().equals(java.util.List.of(player))
                || location.getBlock().getType() != Material.ENDER_CHEST) {
                throw new AssertionError("Wrong Ender Chest location or viewers");
            }
            if (location != null) {
                var view = player.getOpenInventory();
                var top = view.getTopInventory();
                if (view.getType() != InventoryType.ENDER_CHEST || top.getType() != InventoryType.ENDER_CHEST
                    || !java.util.Arrays.equals(top.getContents(), chest.getContents())) {
                    throw new AssertionError("Open Ender Chest view is " + view.getType() + " with " + top.getSize() + " slots");
                }
            }
            if (args.length > 1 && args[1].equals("edit")) {
                if (chest.getSize() != 9 || chest.getItem(8) != null) return false;
                chest.setItem(8, org.bukkit.inventory.ItemStack.of(Material.EMERALD, 2));
                if (!chest.addItem(org.bukkit.inventory.ItemStack.of(Material.EMERALD, 2)).isEmpty()
                    || !chest.removeItem(org.bukkit.inventory.ItemStack.of(Material.EMERALD, 1)).isEmpty()
                    || !chest.contains(Material.EMERALD, 3)) throw new AssertionError("Failed ender edit");
                vaultTests.add(player.getUniqueId());
            }
            var values = chest.getContents();
            var first = values[0];
            var last = values[values.length - 1];
            player.sendMessage("Vault " + values.length + " " + (location != null) + " "
                + (first == null ? "AIR 0" : first.getType() + " " + first.getAmount()) + " "
                + (last == null ? "AIR 0" : last.getType() + " " + last.getAmount()));
            return true;
        }
        if (args[0].equals("rows") && args.length > 1) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Permission owner");
            var attachment = rowGrants.computeIfAbsent(player.getUniqueId(), uuid -> player.addAttachment(this));
            var choices = java.util.Arrays.asList(args).subList(1, args.length);
            for (var name : java.util.List.of("one", "two", "three", "four", "five", "six")) {
                attachment.setPermission("purpur.enderchest.rows." + name, choices.contains(name));
            }
            sender.sendMessage("Rows " + String.join(" ", choices));
            return true;
        }
        if (args[0].equals("freefall")) {
            freefall.add(player.getUniqueId());
            player.sendMessage("Next fall unmodified");
            return true;
        }
        if (args[0].equals("close") && args.length == 1) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Inventory close owner");
            var id = player.getUniqueId();
            waitingForClose.add(id);
            try {
                player.closeInventory();
                if (waitingForClose.contains(id)) throw new AssertionError("Missing PLUGIN inventory close");
            } finally {
                waitingForClose.remove(id);
            }
            player.sendMessage("Closed by plugin");
            return true;
        }
        if (args[0].equals("taste")) {
            tasting.add(player.getUniqueId());
            player.sendMessage("Tasting enabled");
            return true;
        }
        if (args[0].equals("respawn") && args.length == 2 && Set.of("default", "redirect").contains(args[1])) {
            freefall.add(player.getUniqueId());
            respawns.put(player.getUniqueId(), args[1].equals("redirect"));
            player.sendMessage("Next respawn " + args[1]);
            return true;
        }
        if (args[0].equals("death") && args.length == 2 && Set.of("veto", "retain", "keep").contains(args[1])) {
            freefall.add(player.getUniqueId());
            deathTrials.put(player.getUniqueId(), args[1]);
            player.sendMessage("Next death " + args[1]);
            return true;
        }
        if (args[0].equals("iterator") && args.length == 1) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Inventory iterator owner");
            var inventory = player.getInventory();
            if (inventory.getItem(0) != null) {
                player.sendMessage("Iterator needs an empty first hotbar slot");
                return true;
            }
            var items = inventory.iterator();
            if (items.next() != null) throw new AssertionError("Iterator expected an empty first slot");
            try {
                items.set(org.bukkit.inventory.ItemStack.of(Material.STICK, 1));
                var first = inventory.getItem(0);
                if (first == null || first.getType() != Material.STICK || first.getAmount() != 1) {
                    throw new AssertionError("Iterator did not replace the first slot");
                }
            } finally {
                inventory.setItem(0, null);
            }
            player.sendMessage("Iterator replaced first slot");
            return true;
        }
        if (args[0].equals("status")) {
            var world = player.getWorld();
            if (player.getName().equals("Gardener") && Bukkit.isOwnedByCurrentRegion(world, 98, 2)
                    && world.getBlockAt(1572, 61, 36).getType() == Material.FURNACE) {
                machines(world);
            }
            sender.sendMessage("Garden " + label + " " + Bukkit.isPrimaryThread()
                + " " + Bukkit.isOwnedByCurrentRegion(player)
                + " " + Bukkit.isOwnedByCurrentRegion(player.getWorld(), 2, 2)
                + " " + Bukkit.isOwnedByCurrentRegion(player.getWorld(), 98, 2));
            return true;
        }
        if (args[0].equals("echo") && args.length > 1) {
            sender.sendMessage(Component.text(String.join(" ", java.util.Arrays.copyOfRange(args, 1, args.length))));
            return true;
        }
        if (args[0].equals("slotsnapshot") && args.length == 1) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Slot snapshot owner");
            var inventory = player.getInventory();
            if (inventory.getHeldItemSlot() != 0 || inventory.getItem(0) != null || inventory.getItem(1) != null) {
                player.sendMessage("Select slot 0 and leave the first two slots empty");
                return true;
            }
            inventory.setItem(0, org.bukkit.inventory.ItemStack.of(Material.STICK));
            inventory.setItem(1, org.bukkit.inventory.ItemStack.of(Material.DIAMOND));
            slotSnapshots.add(player.getUniqueId());
            player.sendMessage("Slot snapshot ready");
            return true;
        }
        if (args[0].equals("selectfirst")) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Selection owner");
            var inventory = player.getInventory();
            if (inventory.getHeldItemSlot() != 1) {
                player.sendMessage("Select hotbar slot 1 first");
                return true;
            }
            // A client replying with the new slot should not trigger onHeld again.
            inventory.setHeldItemSlot(0);
            if (inventory.getHeldItemSlot() != 0) throw new AssertionError("Expected slot 0");
            player.sendMessage("Selected slot 0");
            return true;
        }
        if (args[0].equals("inspect")) {
            var view = player.getInventory();
            if (args.length == 2 && args[1].equals("writes")) {
                if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Inventory write owner");
                if (view.getItem(1) != null) {
                    sender.sendMessage("Writes need an empty second hotbar slot");
                    return true;
                }
                for (int i = 0; i < 36; i++) view.setItem(1, null);
                if (view.getItem(1) != null) throw new AssertionError("Cleared slot must stay empty");
                sender.sendMessage("Writes 36");
                return true;
            }
            var contents = view.getContents();
            int held = view.getHeldItemSlot();
            var main = view.getItemInMainHand();
            var off = player.getEquipment().getItemInOffHand();
            if (view != player.getEquipment() || view.getHolder() != player || view.getSize() != 43
                || view.getMaxStackSize() != 99
                || contents.length != 43 || view.getStorageContents().length != 36
                || view.getArmorContents().length != 4 || view.getExtraContents().length != 3
                || view.getItem(org.bukkit.inventory.EquipmentSlot.HAND).getType() != main.getType()
                || view.getItem(org.bukkit.inventory.EquipmentSlot.OFF_HAND).getType() != off.getType()
                || (contents[held] == null) != main.isEmpty() || (view.getItem(held) == null) != main.isEmpty()) {
                throw new AssertionError("Inconsistent player inventory");
            }
            sender.sendMessage("Inspect " + held + " " + main.getType() + " " + main.getAmount()
                + " " + off.getType() + " " + off.getDurability() + " " + view.getBoots().getType()
                + " " + view.getHelmet().getType() + " " + view.firstEmpty() + " " + view.isEmpty());
            sender.sendMessage("Life " + player.getHealth() + " " + player.getMaxHealth() + " "
                + player.getFoodLevel() + " " + player.getSaturation() + " " + player.getExhaustion()
                + " " + player.getFallDistance() + " " + player.getLevel() + " " + player.getTotalExperience()
                + " " + player.getExp() + " " + player.getExpToLevel() + " " + player.isDead());
            return true;
        }
        if (args[0].equals("inputs")) {
            var id = player.getUniqueId();
            if (!guarded.add(id)) guarded.remove(id);
            sender.sendMessage("Guard " + guarded.contains(id) + " " + player.getPose()
                + " " + player.isSneaking() + " " + player.isSprinting() + " " + player.isSwimming()
                + " air " + player.getRemainingAir() + " frozen " + player.getFreezeTicks());
            return true;
        }
        if (args[0].equals("boots") && args.length == 2 && Set.of("true", "false").contains(args[1])) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Boots owner");
            var inventory = player.getInventory();
            if (inventory.getItem(36) != null) {
                player.sendMessage("Boots check requires an empty feet slot");
                return true;
            }
            var equipment = player.getEquipment();
            boolean silent = Boolean.parseBoolean(args[1]);
            try {
                equipment.setBoots(org.bukkit.inventory.ItemStack.of(Material.DIAMOND_BOOTS), silent);
                var feet = inventory.getItem(36);
                if (feet == null || feet.getType() != Material.DIAMOND_BOOTS) {
                    throw new AssertionError("Expected diamond boots in slot 36");
                }
            } finally {
                inventory.setBoots(null);
            }
            player.sendMessage("Boots verified with silent " + silent);
            return true;
        }
        if (args[0].equals("extra") && args.length == 2 && Set.of("40", "41", "42").contains(args[1])) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Extra slot owner");
            var inventory = player.getInventory();
            int index = Integer.parseInt(args[1]);
            if (inventory.getItem(index) != null) {
                player.sendMessage("Extra slot " + index + " must be empty");
                return true;
            }
            var type = index == 42 ? Material.SADDLE : Material.DIAMOND_HORSE_ARMOR;
            inventory.setItem(index, org.bukkit.inventory.ItemStack.of(type));
            try {
                var item = inventory.getItem(index);
                if (item == null || item.getType() != type) throw new AssertionError("Extra slot " + index);
            } finally {
                inventory.setItem(index, null);
            }
            player.sendMessage("Extra slot " + index + " verified");
            return true;
        }
        if (args[0].equals("extraarray") && args.length == 2 && Set.of("0", "1", "2").contains(args[1])) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Inventory owner");
            var inventory = player.getInventory();
            var extra = inventory.getExtraContents();
            if (extra.length != 3) throw new AssertionError("Extra contents size");
            for (var item : extra) {
                if (item != null) {
                    player.sendMessage("Extra slots must be empty");
                    return true;
                }
            }
            int index = Integer.parseInt(args[1]);
            var type = index == 2 ? Material.SADDLE : Material.DIAMOND_HORSE_ARMOR;
            var replacement = extra.clone();
            replacement[index] = org.bukkit.inventory.ItemStack.of(type);
            try {
                inventory.setExtraContents(replacement);
                var item = inventory.getExtraContents()[index];
                if (item == null || item.getType() != type) throw new AssertionError("Extra entry " + index);
            } finally {
                inventory.setExtraContents(extra);
            }
            player.sendMessage("Extra entry " + index + " verified");
            return true;
        }
        if (args[0].equals("bounds") && args.length == 2 && Set.of("-1", "43").contains(args[1])) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Inventory owner");
            var inventory = player.getInventory();
            if (inventory.getSize() != 43) throw new AssertionError("Player inventory size");
            if (!inventory.isEmpty()) {
                player.sendMessage("Bounds check requires an empty inventory");
                return true;
            }
            int index = Integer.parseInt(args[1]);
            try {
                inventory.setItem(index, null);
            } catch (ArrayIndexOutOfBoundsException expected) {
                player.sendMessage("Bounds verified " + index);
                return true;
            }
            throw new AssertionError("Accepted player inventory index " + index);
        }
        if (args[0].equals("chance") && args.length == 2 && Set.of("read", "write").contains(args[1])) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Equipment owner");
            var equipment = player.getEquipment();
            float named = equipment.getItemInMainHandDropChance();
            if (args[1].equals("write")) {
                try {
                    equipment.setItemInMainHandDropChance(0.5f);
                } catch (UnsupportedOperationException expected) {
                    player.sendMessage("Player drop chance write rejected");
                    return true;
                }
                try {
                    throw new AssertionError("Player drop chance write accepted " + equipment.getItemInMainHandDropChance());
                } finally {
                    equipment.setItemInMainHandDropChance(named);
                }
            }
            float slot = equipment.getDropChance(org.bukkit.inventory.EquipmentSlot.HAND);
            if (named != 1.0f || slot != 1.0f) {
                throw new AssertionError("Player main hand drop chances " + named + " and " + slot);
            }
            player.sendMessage("Player drop chances verified");
            return true;
        }
        if (args[0].equals("emptycheck") && args.length == 2 && Set.of("inventory", "equipment").contains(args[1])) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Inventory owner");
            var inventory = player.getInventory();
            if (!inventory.isEmpty()
                    || java.util.Arrays.stream(inventory.getContents()).anyMatch(java.util.Objects::nonNull)) {
                player.sendMessage("Empty check requires a fresh inventory");
                return true;
            }
            if (args[1].equals("inventory")) {
                inventory.clear();
            } else {
                player.getEquipment().clear();
            }
            if (!inventory.isEmpty()) throw new AssertionError("Player inventory changed after clear");
            player.sendMessage("Empty check verified " + args[1]);
            return true;
        }
        if (args[0].equals("creativeview")) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Inventory owner");
            if (player.getGameMode() != org.bukkit.GameMode.CREATIVE) {
                player.sendMessage("Creative view requires Creative mode");
                return true;
            }
            var type = player.getOpenInventory().getType();
            if (type != InventoryType.CREATIVE) throw new AssertionError("Creative view type " + type);
            player.sendMessage("Creative view verified");
            return true;
        }
        if (args[0].equals("emptyview")) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Inventory owner");
            var view = player.getOpenInventory();
            if (player.getGameMode() != org.bukkit.GameMode.SURVIVAL || view.getType() != InventoryType.CRAFTING
                    || player.getInventory().getItem(0) != null) {
                player.sendMessage("Empty view requires Survival with an empty first hotbar slot");
                return true;
            }
            // InventoryView permits null. Check the pinned Canvas representation for a visible empty slot.
            var item = view.getItem(36);
            if (item == null || item.getType() != Material.AIR) {
                throw new AssertionError("Empty view slot 36 expected AIR, got " + (item == null ? "null" : item.getType()));
            }
            player.sendMessage("Empty view verified");
            return true;
        }
        if (args[0].equals("viewtitle")) {
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Inventory owner");
            var view = player.getOpenInventory();
            if (player.getGameMode() != org.bukkit.GameMode.SURVIVAL || view.getType() != InventoryType.CRAFTING) {
                player.sendMessage("View title requires the personal Survival inventory");
                return true;
            }
            // Compare the component itself. The legacy title renders as Crafting in both cases.
            var title = view.title();
            if (!Component.translatable("container.crafting").equals(title)) {
                String actual = Component.text("Crafting").equals(title) ? "literal Crafting" : "another component";
                throw new AssertionError("View title expected translatable container.crafting, got " + actual);
            }
            player.sendMessage("View title verified");
            return true;
        }
        if (args[0].equals("path")) {
            var id = player.getUniqueId();
            if (!tracing.add(id)) tracing.remove(id);
            sender.sendMessage("Path " + tracing.contains(id) + " " + player.getX() + " " + player.getYaw());
            return true;
        }
        return false;
    }

    @Override public List<String> onTabComplete(CommandSender sender, Command command, String label, String[] args) {
        if (!command.getName().equals("garden")) throw new AssertionError("Unauthorized completion reached plugin");
        if (args.length != 1 || !(sender instanceof Player player) || !Bukkit.isOwnedByCurrentRegion(player)) {
            return List.of();
        }
        return List.of("status", "echo", "inputs", "path", "inspect").stream()
            .filter(s -> s.startsWith(args[0].toLowerCase(Locale.ROOT))).toList();
    }

    @EventHandler public void decorate(AsyncChatDecorateEvent event) {
        if (event.originalMessage().equals(Component.text("seed"))) event.result(Component.text("sprout"));
    }

    @EventHandler public void legacy(AsyncPlayerChatEvent event) {
        switch (event.getMessage()) {
            case "sprout" -> event.setMessage("bud");
            case "legacy" -> event.setFormat("[%1$s] %2$s");
            case "mute" -> event.setCancelled(true);
        }
    }

    @EventHandler public void chat(AsyncChatEvent event) {
        if (!event.isAsynchronous() || Bukkit.isPrimaryThread() || Bukkit.isOwnedByCurrentRegion(event.getPlayer())
                || event.signedMessage().signature() != null) {
            throw new IllegalStateException("Unexpected chat context");
        }
        var plain = PlainTextComponentSerializer.plainText();
        switch (plain.serialize(event.message())) {
            case "bud" -> {
                if (!plain.serialize(event.originalMessage()).equals("sprout")
                    || !event.signedMessage().message().equals("seed")) throw new AssertionError("Chat order");
                getLogger().info("GardenGuard async unsigned chat");
                event.message(Component.text("bloom 🌱"));
            }
            case "silence" -> event.setCancelled(true);
            case "private" -> event.viewers().removeIf(viewer -> viewer != event.getPlayer());
            case "preview" -> event.renderer((source, name, message, viewer) ->
                Component.text("for " + ((Player) viewer).getName()));
        }
    }

    @EventHandler public void difficulty(WorldDifficultyChangeEvent event) throws Exception {
        var source = event.getCommandSource();
        if (source == null || !(source.getSender() instanceof Player player) || !player.getName().equals("Gardener")) return;
        var world = event.getWorld();
        if (!Bukkit.isGlobalTickThread() || !Bukkit.isPrimaryThread() || event.isAsynchronous()
            || source.getExecutor() != player || source.getPlayerOrThrow() != player || source.getEntityOrThrow() != player
            || world != player.getWorld() || !source.getLocation().equals(player.getLocation())) {
            throw new AssertionError("Incorrect difficulty source or owner");
        }
        difficulties.merge(player.getUniqueId(), world.getDifficulty() + " to " + event.getDifficulty(),
            (first, next) -> first + ", " + next);
    }

    @EventHandler public void gameRule(WorldGameRuleChangeEvent event) {
        if (!Bukkit.isGlobalTickThread() || !Bukkit.isPrimaryThread()) throw new AssertionError("Rule owner");
        var world = event.getWorld();
        if (event.getGameRule() == GameRules.BLOCK_DROPS) {
            event.setCancelled(true);
        } else if (event.getGameRule() == GameRules.RANDOM_TICK_SPEED) {
            if (event.getCommandSender() == null) {
                if (!event.getValue().equals("7") || world.getGameRuleValue(GameRules.RANDOM_TICK_SPEED) != 3) {
                    throw new AssertionError("Incorrect API event");
                }
                world.setPVP(false); // Nested change must not deadlock or be lost.
                event.setValue("4");
            } else {
                if (!(event.getCommandSender() instanceof Player player)) throw new AssertionError("Missing actor");
                // Keep the signal fixture free of random block updates while it checks packet order.
                if (player.getName().equals("SignalTrial") && event.getValue().equals("0")) return;
                // Allow the fixture to pause random ticks for edits and mining, then restore them.
                if (player.getName().equals("Gardener") && (event.getValue().equals("0") || event.getValue().equals("5"))) return;
                try {
                    event.setValue("-1");
                    throw new AssertionError("Invalid event update accepted");
                } catch (IllegalArgumentException expected) {
                    event.setValue("5");
                    getLogger().info("GardenGuard changed rule for " + player.getName());
                }
            }
        }
    }

    @EventHandler public void beforeCommand(PlayerCommandPreprocessEvent event) {
        if (!Bukkit.isOwnedByCurrentRegion(event.getPlayer())) throw new AssertionError("Preprocess owner");
        if (event.getMessage().equals("/seed")) {
            event.setCancelled(true);
            event.getPlayer().sendMessage("Seed hidden");
        } else if (event.getMessage().equals("/orchard")) {
            event.setMessage("/plot echo Orchard");
        }
    }

    @EventHandler public void onHeld(PlayerItemHeldEvent event) {
        if (!Bukkit.isOwnedByCurrentRegion(event.getPlayer())) throw new AssertionError("Held-slot owner");
        var inventory = event.getPlayer().getInventory();
        if (inventory.getHeldItemSlot() != event.getPreviousSlot()) {
            throw new AssertionError("Incorrect previous hotbar slot");
        }
        if (inventory.getItem(event.getPreviousSlot()) == null) {
            var main = inventory.getItemInMainHand();
            if (main == null || main.getType() != Material.AIR) {
                throw new AssertionError("Empty main hand must be AIR");
            }
        }
        if (event.getPreviousSlot() == 1 && event.getNewSlot() == 8) event.setCancelled(true);
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void checkSlotSnapshot(PlayerItemHeldEvent event) {
        var player = event.getPlayer();
        if (!slotSnapshots.contains(player.getUniqueId())) return;
        player.getScheduler().run(this, task -> {
            int before = player.getInventory().getHeldItemSlot();
            var hand = player.getInventory().getItemInMainHand().getType();
            int after = player.getInventory().getHeldItemSlot();
            if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Slot task owner");
            getLogger().info("GardenGuard slot snapshot " + before + " " + hand + " " + after);
            // Compare only reads from this task. Another selection could precede it.
            if (before != after) throw new AssertionError("Held slot changed within one player task");
        }, null);
    }

    @EventHandler public void onSwap(PlayerSwapHandItemsEvent event) {
        var player = event.getPlayer();
        if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Swap owner");
        var main = event.getMainHandItem();
        var off = event.getOffHandItem();
        var view = player.getInventory();
        if (view.getItemInMainHand().getType() != off.getType()
            || view.getItemInOffHand().getType() != main.getType()) throw new AssertionError("Swap applied early");
        if (main.getType() == Material.DIRT) {
            player.sendMessage("Swap denied " + main.getType() + " " + off.getType());
            event.setCancelled(true);
        } else if (main.getType() == Material.GLASS) {
            player.sendMessage("Swap gift " + main.getAmount() + " " + off.getType() + " " + off.getAmount());
            event.setMainHandItem(org.bukkit.inventory.ItemStack.of(Material.GOLD_INGOT, main.getAmount()));
            event.setOffHandItem(null);
        }
    }

    @EventHandler public void onMode(PlayerGameModeChangeEvent event) {
        if (!Bukkit.isOwnedByCurrentRegion(event.getPlayer())) throw new AssertionError("Mode owner");
        if (event.getNewGameMode() == org.bukkit.GameMode.SPECTATOR) {
            event.setCancelled(true);
            event.cancelMessage(Component.text("Mode denied " + event.getCause()
                + " from " + event.getPlayer().getGameMode()));
        }
    }

    private boolean guarded(Player player) {
        if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Input owner");
        return guarded.contains(player.getUniqueId());
    }

    private static String keys(org.bukkit.Input input) {
        return (input.isForward() ? "W" : "") + (input.isBackward() ? "S" : "")
            + (input.isLeft() ? "A" : "") + (input.isRight() ? "D" : "")
            + (input.isJump() ? "J" : "") + (input.isSneak() ? "C" : "")
            + (input.isSprint() ? "R" : "") + ".";
    }

    @EventHandler public void onInput(PlayerInputEvent event) {
        var player = event.getPlayer();
        if (guarded(player)) {
            player.sendMessage("Input " + keys(player.getCurrentInput()) + " -> " + keys(event.getInput()));
        }
    }

    @EventHandler public void onSneak(PlayerToggleSneakEvent event) {
        var player = event.getPlayer();
        if (!guarded(player)) return;
        player.sendMessage("Sneak " + player.isSneaking() + " -> " + event.isSneaking());
        event.setCancelled(event.isSneaking());
    }

    @EventHandler public void onSprint(PlayerToggleSprintEvent event) {
        var player = event.getPlayer();
        if (!guarded(player)) return;
        player.sendMessage("Sprint " + player.isSprinting() + " -> " + event.isSprinting());
        event.setCancelled(event.isSprinting());
    }

    @EventHandler public void onFlight(PlayerToggleFlightEvent event) {
        var player = event.getPlayer();
        if (!guarded(player)) return;
        if (!player.getAllowFlight()) throw new AssertionError("Flight unavailable");
        player.sendMessage("Flight " + player.isFlying() + " -> " + event.isFlying());
        event.setCancelled(event.isFlying());
    }

    @EventHandler public void move(PlayerMoveEvent event) {
        var player = event.getPlayer();
        if (!tracing.contains(player.getUniqueId())) return;
        var location = player.getLocation();
        var copy = new org.bukkit.Location(null, 0, 0, 0);
        if (!Bukkit.isOwnedByCurrentRegion(player) || player.getLocation(copy) != copy
            || player.getLocation(null) != null || !copy.equals(location)
            || player.getX() != copy.getX() || player.getY() != copy.getY() || player.getZ() != copy.getZ()
            || player.getYaw() != copy.getYaw() || player.getPitch() != copy.getPitch()
            || player.getEyeLocation().getY() != copy.getY() + player.getEyeHeight()
            || !player.isOnGround() || copy.getBlock().getType() != Material.AIR) {
            throw new AssertionError("Invalid player location");
        }
        copy.setX(1000);
        if (!player.getLocation().equals(location)) throw new AssertionError("Player location leaked");
        var to = event.getTo();
        player.sendMessage("Move " + event.getFrom().getX() + " " + location.getX()
            + " " + to.getX() + " " + to.getYaw());
        if (to.getX() == 41.5) event.setCancelled(true);
        if (to.getX() == 42.5) {
            to.setX(43.5);
            to.setYaw(45);
            to.setPitch(12.5f);
        }
    }

    @EventHandler public void teleport(EntityTeleportAsyncEvent event) {
        if (!(event.getEntity() instanceof Player player)) return;
        var to = event.getTo();
        if (!Bukkit.isOwnedByCurrentRegion(player) || !event.getFrom().equals(player.getLocation())) {
            throw new AssertionError("Incorrect teleport origin");
        }
        if (to.getX() == 1576.5) {
            getLogger().info("GardenGuard transfer " + event.getCause() + " "
                + Bukkit.isOwnedByCurrentRegion(player.getWorld(), 2, 2) + " "
                + Bukkit.isOwnedByCurrentRegion(player.getWorld(), 98, 2));
        }
        if (!tracing.contains(player.getUniqueId())) return;
        player.sendMessage("Teleport " + event.getCause() + " " + event.getFrom().getX() + " " + to.getX());
        if (to.getX() == 44.5) event.setCancelled(true);
        if (to.getX() == 45.5) {
            var replacement = to.clone().add(1, 0, 0);
            replacement.setYaw(-67);
            replacement.setPitch(11.5f);
            event.setTo(replacement);
        }
        if (to.getX() == 47.5) to.setX(40_000_000);
    }

    @EventHandler public void duplicate(PlayerTeleportEvent event) {
        if (tracing.contains(event.getPlayer().getUniqueId())) {
            throw new AssertionError("Async teleport also emitted a synchronous teleport");
        }
    }

    @EventHandler public void onJoin(PlayerJoinEvent event) {
        var player = event.getPlayer();
        try {
            player.getWorld().setGameRule(GameRules.RANDOM_TICK_SPEED, 7);
            throw new AssertionError("Off-owner write accepted");
        } catch (IllegalStateException expected) {
            getLogger().info("GardenGuard rejected off-owner write");
        }
        getLogger().info("GardenGuard joined " + player.getName() + " "
            + (Bukkit.getPlayerExact(player.getName()) == player && Bukkit.isOwnedByCurrentRegion(player)));
    }

    @EventHandler public void onLoaded(PlayerClientLoadedWorldEvent event) {
        var player = event.getPlayer();
        boolean owner = Bukkit.isPrimaryThread() && !Bukkit.isGlobalTickThread()
            && Bukkit.isOwnedByCurrentRegion(player) && Bukkit.getPlayer(player.getUniqueId()) == player
            && player.isOnline() && !event.isAsynchronous();
        getLogger().info("GardenGuard client ready " + player.getName() + " " + event.isTimeout() + " " + owner
            + " " + Bukkit.isOwnedByCurrentRegion(player.getWorld(), 2, 2)
            + " " + Bukkit.isOwnedByCurrentRegion(player.getWorld(), 98, 2));
        var redirected = respawns.remove(player.getUniqueId());
        if (redirected != null) {
            if (!placed.remove(player.getUniqueId()) || !owner || event.isTimeout()
                || !Bukkit.isOwnedByCurrentRegion(player.getWorld(), redirected ? 194 : 2, 2)) {
                throw new AssertionError("Load preceded destination placement");
            }
            getLogger().info("GardenGuard respawn loaded " + player.getX());
        }
    }

    private static void checkBedSpawn(Player player, org.bukkit.Location at, boolean forced) {
        if (!Bukkit.isOwnedByCurrentRegion(player) || at == null || at.getWorld() != player.getWorld() || forced
            || at.getX() != 42 || at.getY() != 64 || at.getZ() != 40 || at.getYaw() != 0 || at.getPitch() != 0) {
            throw new AssertionError("Wrong bed spawn proposal");
        }
    }

    @SuppressWarnings("removal")
    @EventHandler public void changeSpawn(org.bukkit.event.player.PlayerSpawnChangeEvent event) {
        if (!"BedTrial".equals(event.getPlayer().getName())) return;
        checkBedSpawn(event.getPlayer(), event.getNewSpawn(), event.isForced());
        if (event.isCancelled() || event.isAsynchronous()) throw new AssertionError("Spawn change context");
        getLogger().info("GardenGuard bed change " + event.getCause());
    }

    @EventHandler public void setSpawn(com.destroystokyo.paper.event.player.PlayerSetSpawnEvent event) {
        if (!"BedTrial".equals(event.getPlayer().getName())) return;
        checkBedSpawn(event.getPlayer(), event.getLocation(), event.isForced());
        var notification = event.willNotifyPlayer() ? Component.translatable("block.minecraft.set_spawn") : null;
        if (event.isCancelled() || event.isAsynchronous() || !java.util.Objects.equals(event.getNotification(), notification)) {
            throw new AssertionError("Spawn notification");
        }
        getLogger().info("GardenGuard bed set " + event.getCause() + " " + event.willNotifyPlayer());
    }

    private static void checkBed(Player player, org.bukkit.block.Block block, boolean occupied) {
        if (!Bukkit.isPrimaryThread() || Bukkit.isGlobalTickThread() || !Bukkit.isOwnedByCurrentRegion(player)
            || !Bukkit.isOwnedByCurrentRegion(block) || block.getWorld() != player.getWorld()
            || block.getX() != 42 || block.getY() != 64 || block.getZ() != 40 || block.getType() != Material.RED_BED
            || !(block.getBlockData() instanceof org.bukkit.block.data.type.Bed bed)
            || bed.getPart() != org.bukkit.block.data.type.Bed.Part.HEAD || bed.isOccupied() != occupied) {
            throw new AssertionError("Wrong bed owner, half or occupancy");
        }
    }

    @EventHandler public void bedEnter(PlayerBedEnterEvent event) {
        if (!"BedTrial".equals(event.getPlayer().getName())) return;
        checkBed(event.getPlayer(), event.getBed(), false);
        if (event.isAsynchronous() || event.isCancelled()
            || event.getBedEnterResult() != PlayerBedEnterEvent.BedEnterResult.OK) throw new AssertionError("Bed proposal");
        if (firstBedEnter.getAndSet(false)) event.setCancelled(true);
        getLogger().info("GardenGuard bed enter " + event.useBed());
    }

    @EventHandler public void deepSleep(io.papermc.paper.event.player.PlayerDeepSleepEvent event) {
        var player = event.getPlayer();
        if (!"BedTrial".equals(player.getName())) return;
        if (event.isAsynchronous() || event.isCancelled() || !Bukkit.isPrimaryThread()
            || Bukkit.isGlobalTickThread() || !Bukkit.isOwnedByCurrentRegion(player)
            || !player.isSleeping() || player.getPose() != org.bukkit.entity.Pose.SLEEPING
            || player.getSleepTicks() != 100) throw new AssertionError("Deep sleep transition");
        if (firstDeepSleep.getAndSet(false)) {
            event.setCancelled(true);
            player.sendMessage("Deep sleep veto " + player.getSleepTicks());
        }
    }

    @EventHandler public void clockSkip(org.bukkit.event.world.ClockTimeSkipEvent event) {
        if (event.getSkipReason() != org.bukkit.event.world.ClockTimeSkipEvent.SkipReason.NIGHT_SKIP) return;
        if (!Bukkit.isPrimaryThread() || !Bukkit.isGlobalTickThread() || event.isAsynchronous() || event.isCancelled()
            || !(event instanceof org.bukkit.event.world.TimeSkipEvent skip)) throw new AssertionError("Clock owner");
        var world = skip.getWorld();
        var clock = event.getClock();
        if (!clock.getKey().equals(org.bukkit.NamespacedKey.minecraft("overworld")) || world.getDefaultClock() != clock
            || !world.getGameRuleValue(GameRules.ADVANCE_TIME) || world.getTime() != world.getFullTime(clock)
            || world.getFullTime() + event.getSkipAmount() != 24000) throw new AssertionError("Clock proposal");
        if (nightSkips.incrementAndGet() == 1) {
            event.setCancelled(true);
            getLogger().info("GardenGuard night veto");
        } else {
            event.setSkipAmount(event.getSkipAmount() + 2345);
            getLogger().info("GardenGuard night edit");
        }
    }

    @EventHandler public void bedLeave(PlayerBedLeaveEvent event) {
        if (!"BedTrial".equals(event.getPlayer().getName())) return;
        checkBed(event.getPlayer(), event.getBed(), true);
        if (nightSkips.get() == 0) {
            if (event.getPlayer().getSleepTicks() >= 0) throw new AssertionError("Deep sleep veto lost");
        } else if (nightSkips.get() != 2 || event.getPlayer().getSleepTicks() != 100) {
            throw new AssertionError("Unexpected natural wake");
        }
        if (event.isAsynchronous() || event.isCancelled()) throw new AssertionError("Bed leave proposal");
        if (firstBedLeave.getAndSet(false)) event.setCancelled(true);
        getLogger().info("GardenGuard bed leave " + event.isCancelled());
    }

    private void checkRespawn(AbstractRespawnEvent event, boolean post, boolean redirected) {
        var player = event.getPlayer();
        boolean bed = player.getName().equals("BedTrial");
        int target = post && redirected ? 194 : 2;
        if (event.isAsynchronous() || !Bukkit.isPrimaryThread() || Bukkit.isGlobalTickThread()
            || Bukkit.isOwnedByCurrentRegion(player) != post
            || !Bukkit.isOwnedByCurrentRegion(player.getWorld(), target, 2)
            || Bukkit.isOwnedByCurrentRegion(player.getWorld(), 98, 2)
            || event.getRespawnReason() != PlayerRespawnEvent.RespawnReason.DEATH || event.isBedSpawn() != bed
            || event.isAnchorSpawn() || event.isMissingRespawnBlock()) {
            throw new AssertionError("Incorrect respawn context");
        }
        var proposed = event.getRespawnLocation();
        proposed.setX(1000);
        if (event.getRespawnLocation().getX() != (bed ? 41.5 : 40.5)) throw new AssertionError("Bad original spawn");
    }

    @EventHandler public void beforeRespawn(PlayerRespawnAsyncEvent event) {
        var redirect = respawns.get(event.getPlayer().getUniqueId());
        if (redirect == null) return;
        checkRespawn(event, false, redirect);
        if (redirect) {
            var at = new org.bukkit.Location(event.getRespawnLocation().getWorld(), 3112.5, 64, 40.5, 31.5f, -14);
            event.setRespawnLocation(at);
            at.setX(0);
        }
        getLogger().info("GardenGuard respawn pre " + event.getRespawnLocation().getX());
    }

    @EventHandler public void afterRespawn(PlayerPostRespawnAsyncEvent event) {
        var player = event.getPlayer();
        var redirect = respawns.get(player.getUniqueId());
        if (redirect == null) return;
        checkRespawn(event, true, redirect);
        if (!placed.add(player.getUniqueId()) || player.isDead() || player.getHealth() != 20.0) {
            throw new AssertionError("Respawn did not publish a new life");
        }
        var at = player.getLocation();
        getLogger().info("GardenGuard respawn post " + event.getRespawnLocation().getX() + " "
            + at.getX() + " " + at.getYaw() + " " + at.getPitch());
    }

    @EventHandler public void ordinaryRespawn(PlayerRespawnEvent event) {
        throw new AssertionError("Duplicate ordinary Bukkit respawn");
    }

    @EventHandler public void ordinaryPostRespawn(com.destroystokyo.paper.event.player.PlayerPostRespawnEvent event) {
        throw new AssertionError("Duplicate ordinary Paper post-respawn");
    }

    private final java.util.concurrent.atomic.AtomicInteger strikes = new java.util.concurrent.atomic.AtomicInteger();

    private static boolean fighter(Player player, String name) {
        var uuid = UUID.nameUUIDFromBytes(("OfflinePlayer:" + name).getBytes(java.nio.charset.StandardCharsets.UTF_8));
        return player.getName().equals(name) && player.getUniqueId().equals(uuid)
            && Bukkit.getPlayerExact(name) == player && Bukkit.getPlayer(uuid) == player
            && Bukkit.isOwnedByCurrentRegion(player);
    }

    private final java.util.concurrent.atomic.AtomicInteger attackAttempts = new java.util.concurrent.atomic.AtomicInteger();
    private final java.util.concurrent.atomic.AtomicInteger resets = new java.util.concurrent.atomic.AtomicInteger();
    private volatile float keptStrength;

    @EventHandler public void preAttack(io.papermc.paper.event.player.PrePlayerAttackEntityEvent event) {
        var actor = event.getPlayer();
        if (!"MeleeA".equals(actor.getName())) return;
        int attempt = attackAttempts.incrementAndGet();
        if (!(event.getAttacked() instanceof Player victim) || !fighter(actor, "MeleeA") || !fighter(victim, "MeleeB")
            || !event.willAttack() || event.isCancelled() || resets.get() != Math.max(0, attempt - 2)) {
            throw new AssertionError("Invalid pre-attack " + attempt);
        }
        if (attempt == 1) event.setCancelled(true);
        actor.sendMessage("Pre " + attempt + " " + event.isCancelled());
    }

    @SuppressWarnings("removal")
    @EventHandler public void resetAttack(com.destroystokyo.paper.event.player.PlayerAttackEntityCooldownResetEvent event) {
        var actor = event.getPlayer();
        if (!"MeleeA".equals(actor.getName())) return;
        int reset = resets.incrementAndGet();
        float strength = event.getCooledAttackStrength();
        if (!(event.getAttackedEntity() instanceof Player victim) || !fighter(actor, "MeleeA") || !fighter(victim, "MeleeB")
            || attackAttempts.get() != reset + 1 || !Float.isFinite(strength) || strength < keptStrength || strength > 1) {
            throw new AssertionError("Invalid cooldown reset " + reset + " " + strength);
        }
        if (reset == 1) {
            keptStrength = strength;
            event.setCancelled(true);
        }
        actor.sendMessage("Reset " + reset + " " + event.isCancelled());
    }

    @EventHandler public void strike(org.bukkit.event.entity.EntityDamageByEntityEvent event) {
        if (!(event.getEntity() instanceof Player target) || !"MeleeB".equals(target.getName())) return;
        if (!(event.getDamager() instanceof Player actor) || !fighter(actor, "MeleeA") || !fighter(target, "MeleeB")
            || event.getCause() != EntityDamageEvent.DamageCause.ENTITY_ATTACK || event.isAsynchronous()
            || !Bukkit.isPrimaryThread() || target.getHealth() != 20 || !(event.getDamage() > 0)
            || resets.get() != strikes.get() + 1
            || event.getDamageSource().getDirectEntity() != actor || event.getDamageSource().getCausingEntity() != actor
            || !event.getDamageSource().getDamageType().getKey().toString().equals("minecraft:player_attack")) {
            throw new AssertionError("Direct attack identity or veto");
        }
        if (strikes.incrementAndGet() == 1) {
            event.setCancelled(true);
            target.sendMessage("Melee veto");
        } else {
            event.setDamage(40);
            target.sendMessage("Melee edit");
        }
        getLogger().info("GardenGuard strike " + strikes.get() + " " + event.isCancelled());
    }

    @EventHandler public void meleeDeath(PlayerDeathEvent event) {
        var victim = event.getEntity();
        if (!"MeleeB".equals(victim.getName())) return;
        var killer = victim.getKiller();
        if (killer == null || !fighter(killer, "MeleeA") || !fighter(victim, "MeleeB") || !victim.isDead()
            || event.getDamageSource().getDirectEntity() != killer || event.getDamageSource().getCausingEntity() != killer
            || !(victim.getLastDamageCause() instanceof org.bukkit.event.entity.EntityDamageByEntityEvent hit)
            || hit.getDamager() != killer || hit.getFinalDamage() != 40 || strikes.get() != 2) {
            throw new AssertionError("Direct death attribution");
        }
        event.setReviveHealth(7);
        event.setCancelled(true);
        victim.sendMessage("Melee revive");
        getLogger().info("GardenGuard revived " + victim.getName() + " from " + killer.getName());
    }

    @EventHandler public void damage(EntityDamageEvent event) {
        if (!(event.getEntity() instanceof Player player) || event.getCause() != EntityDamageEvent.DamageCause.FALL) return;
        if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Damage owner");
        if (freefall.remove(player.getUniqueId())) {
            getLogger().info("GardenGuard freefall " + player.getName() + " "
                + (event.getFinalDamage() >= player.getHealth()) + " "
                + Bukkit.isOwnedByCurrentRegion(player.getWorld(), 2, 2) + " "
                + Bukkit.isOwnedByCurrentRegion(player.getWorld(), 98, 2));
            return;
        }
        var type = event.getDamageSource().getDamageType().getKey();
        double before = event.getDamage();
        if (falls.add(player.getUniqueId())) event.setCancelled(true);
        else event.setDamage(Math.max(0, before - 1));
        player.sendMessage("Fall " + type + " " + player.getHealth() + " " + before + " "
            + event.getFinalDamage() + " " + event.isCancelled());
    }

    @EventHandler public void levelChanged(PlayerLevelChangeEvent event) {
        var player = event.getPlayer();
        if (!"DeathTrial".equals(player.getName())) return;
        if (event.isAsynchronous() || !Bukkit.isPrimaryThread() || !Bukkit.isOwnedByCurrentRegion(player)
            || event.getNewLevel() != player.getLevel()) throw new AssertionError("Player level change context");
        player.sendMessage("Level " + event.getOldLevel() + " " + event.getNewLevel() + " " + player.getTotalExperience());
    }

    @EventHandler public void death(PlayerDeathEvent event) {
        var player = event.getEntity();
        var trial = deathTrials.remove(player.getUniqueId());
        if (trial == null) return;
        var drops = event.getDrops();
        if (!Bukkit.isOwnedByCurrentRegion(player) || !Bukkit.isOwnedByCurrentRegion(player.getWorld(), 98, 2)
            || !Bukkit.isPrimaryThread() || event.isAsynchronous() || player.getHealth() != 0 || !player.isDead()
            || !event.getDamageSource().getDamageType().getKey().toString().equals("minecraft:fall")
            || event.getKeepInventory() || event.getKeepLevel() || event.getReviveHealth() != player.getMaxHealth()
            || !event.getShowDeathMessages() || event.deathMessage() == null || !event.shouldDropExperience()
            || drops.size() != 2 || !drops.getFirst().equals(player.getInventory().getItemInMainHand())
            || !drops.getLast().equals(player.getInventory().getItem(1))) {
            throw new AssertionError("Incorrect player death proposal " + trial + " " + drops);
        }
        getLogger().info("GardenGuard death " + trial + " " + drops.getFirst().getType() + " "
            + drops.getLast().getType() + " " + player.getLevel() + " " + event.getDroppedExp());
        switch (trial) {
            case "veto" -> {
                drops.clear();
                event.setNewLevel(12);
                event.setReviveHealth(9);
                event.setCancelled(true);
            }
            case "retain" -> {
                event.getItemsToKeep().add(drops.removeFirst());
                event.getItemsToKeep().add(org.bukkit.inventory.ItemStack.of(Material.EMERALD, 2));
                drops.clear();
                event.setNewLevel(2);
                event.setNewTotalExp(16);
                event.setNewExp(11);
                event.setDroppedExp(11);
                event.setShouldDropExperience(false);
                event.deathMessage(Component.text("A gardener fell"));
                event.deathScreenMessageOverride(Component.text("Plant a new garden"));
            }
            case "keep" -> {
                drops.clear();
                drops.add(org.bukkit.inventory.ItemStack.of(Material.IRON_INGOT, 2));
                event.setKeepInventory(true);
                event.setKeepLevel(true);
                event.setDroppedExp(7);
                event.setShowDeathMessages(false);
            }
        }
    }

    @EventHandler public void heal(EntityRegainHealthEvent event) {
        if (!(event.getEntity() instanceof Player player)
            || event.getRegainReason() != EntityRegainHealthEvent.RegainReason.SATIATED) return;
        if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Heal owner");
        if (heals.add(player.getUniqueId())) event.setCancelled(true);
        else event.setAmount(4);
        player.sendMessage("Heal " + event.isFastRegen() + " " + player.getHealth() + " "
            + player.getSaturation() + " " + event.isCancelled());
    }

    @EventHandler public void consume(PlayerItemConsumeEvent event) {
        var player = event.getPlayer();
        if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Consume owner");
        if (event.getItem().getType() == Material.BREAD && meals.add(player.getUniqueId())) {
            event.setCancelled(true);
        }
        if (event.getItem().getType() == Material.APPLE) {
            event.setReplacement(org.bukkit.inventory.ItemStack.of(Material.BUCKET));
        }
        if (tasting.contains(player.getUniqueId())) {
            var hand = event.getHand() == org.bukkit.inventory.EquipmentSlot.HAND
                ? player.getInventory().getItemInMainHand() : player.getInventory().getItemInOffHand();
            if (!hand.equals(event.getItem())) throw new AssertionError("Wrong hand at completion");
            event.getItem().setAmount(9);
            if (!hand.equals(event.getItem())) throw new AssertionError("Mutable item snapshot");
            switch (hand.getType()) {
                case COOKIE -> event.setItem(org.bukkit.inventory.ItemStack.of(Material.CARROT, 3));
                case DRIED_KELP -> {
                    event.setItem(org.bukkit.inventory.ItemStack.of(Material.APPLE, 2));
                    event.setReplacement(org.bukkit.inventory.ItemStack.of(Material.GLASS_BOTTLE, 2));
                }
                case POTATO -> event.setItem(org.bukkit.inventory.ItemStack.of(Material.STONE, 3));
                case BEETROOT -> event.setItem(null);
                case MELON_SLICE -> event.setItem(org.bukkit.inventory.ItemStack.of(Material.MUSHROOM_STEW));
                case SWEET_BERRIES -> {
                    event.setItem(org.bukkit.inventory.ItemStack.of(Material.BREAD, 2));
                    event.setReplacement(org.bukkit.inventory.ItemStack.empty());
                }
                default -> {}
            }
        }
        player.sendMessage("Eat " + event.getHand() + " " + event.getItem().getType() + " "
            + event.getItem().getAmount() + " " + event.isCancelled());
    }

    @EventHandler public void exhaust(EntityExhaustionEvent event) {
        if (event.getExhaustionReason() == EntityExhaustionEvent.ExhaustionReason.BLOCK_MINED) {
            event.setCancelled(true);
            return;
        }
        if (!(event.getEntity() instanceof Player player)
            || event.getExhaustionReason() != EntityExhaustionEvent.ExhaustionReason.REGEN) return;
        if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Exhaustion owner");
        float amount = event.getExhaustion();
        if (player.getHealth() == player.getMaxHealth()) event.setCancelled(true);
        else event.setExhaustion(4.5f);
        player.sendMessage("Exhaust " + player.getHealth() + " " + player.getExhaustion() + " "
            + amount + " " + event.getExhaustion() + " " + event.isCancelled());
    }

    @EventHandler public void food(FoodLevelChangeEvent event) {
        if (!(event.getEntity() instanceof Player player)) return;
        if (!Bukkit.isOwnedByCurrentRegion(player)) throw new AssertionError("Food owner");
        var item = event.getItem();
        int proposed = event.getFoodLevel();
        if (item != null && item.getType() == Material.APPLE) event.setFoodLevel(12);
        if (item != null && item.getType() == Material.BREAD && proposed > 20) event.setCancelled(true);
        player.sendMessage("Food " + (item == null ? "hunger" : item.getType()) + " " + player.getFoodLevel()
            + " " + proposed + " " + event.getFoodLevel() + " " + event.isCancelled());
    }

    @EventHandler public void onQuit(PlayerQuitEvent event) {
        var player = event.getPlayer();
        if (event.getReason() == PlayerQuitEvent.QuitReason.DISCONNECTED) {
            awaitingInventoryUnload.add(player.getUniqueId());
        }
        dirtClicks.remove(player.getUniqueId());
        difficulties.remove(player.getUniqueId());
        warned.remove(player.getUniqueId());
        guarded.remove(player.getUniqueId());
        tracing.remove(player.getUniqueId());
        slotSnapshots.remove(player.getUniqueId());
        pours.remove(player.getUniqueId());
        fills.remove(player.getUniqueId());
        falls.remove(player.getUniqueId());
        freefall.remove(player.getUniqueId());
        deathTrials.remove(player.getUniqueId());
        respawns.remove(player.getUniqueId());
        placed.remove(player.getUniqueId());
        heals.remove(player.getUniqueId());
        meals.remove(player.getUniqueId());
        tasting.remove(player.getUniqueId());
        ores.remove(player.getUniqueId());
        diamondDrops.remove(player.getUniqueId());
        pendingDiamonds.remove(player.getUniqueId());
        attempts.remove(player.getUniqueId());
        throwsOfCoal.remove(player.getUniqueId());
        if (vaultTests.remove(player.getUniqueId())) {
            var chest = player.getEnderChest();
            if (chest.getLocation() != null || chest.getSize() != 9 || !chest.contains(Material.EMERALD, 3)) {
                throw new AssertionError("Ender Chest unavailable on quit");
            }
            chest.clear(8);
            getLogger().info("GardenGuard vault cleanup " + (chest.getItem(8) == null));
        }
        var grant = rowGrants.remove(player.getUniqueId());
        if (grant != null) player.removeAttachment(grant);
        pickups.remove(player.getUniqueId());
        getLogger().info("GardenGuard quit " + player.getName() + " "
            + (Bukkit.getOnlinePlayers().contains(player) && Bukkit.isOwnedByCurrentRegion(player)));
    }

    @EventHandler(ignoreCancelled = true)
    public void onBreak(BlockBreakEvent event) {
        var player = event.getPlayer();
        var block = event.getBlock();
        if (!player.hasPermission("garden.break")
            || (block.getType() == Material.GRASS_BLOCK && warned.add(player.getUniqueId()))) {
            event.setCancelled(true);
            getLogger().info("GardenGuard denied break by " + player.getName());
            return;
        }
        if (block.getType() == Material.DIAMOND_ORE && player.getGameMode() == org.bukkit.GameMode.SURVIVAL) {
            if (player.getInventory().getItemInMainHand().getType() != Material.IRON_PICKAXE
                || !event.isDropItems() || event.getExpToDrop() < 3 || event.getExpToDrop() > 7) {
                throw new AssertionError("Expected the tool-sensitive ore award before dispatch");
            }
            boolean first = ores.add(player.getUniqueId());
            event.setDropItems(!first);
            event.setExpToDrop(first ? 7 : 0);
            getLogger().info("GardenGuard ore " + event.isDropItems() + " " + event.getExpToDrop());
            return;
        }
        player.getScheduler().run(this, task ->
            getLogger().info("GardenGuard entity " + Bukkit.isOwnedByCurrentRegion(player)), null);
        int x = block.getX() >> 4, z = block.getZ() >> 4;
        Bukkit.getRegionScheduler().run(this, block.getWorld(), x, z, task ->
            getLogger().info("GardenGuard region " + Bukkit.isOwnedByCurrentRegion(block.getWorld(), x, z)
                + " " + block.getType()));
    }

    @EventHandler public void drops(BlockDropItemEvent event) {
        var state = event.getBlockState();
        var player = event.getPlayer();
        var items = event.getItems();
        if (state.getType() == Material.GRASS_BLOCK && player.getGameMode() == org.bukkit.GameMode.CREATIVE) {
            getLogger().info("GardenGuard grass drops " + event.getBlock().getType() + " " + items.size());
            return;
        }
        if (state.getType() != Material.DIAMOND_ORE || player.getGameMode() != org.bukkit.GameMode.SURVIVAL) return;
        if (items.size() != 1 || event.getBlock().getType() != Material.AIR
            || state.getBlock().getType() != Material.AIR || !Bukkit.isOwnedByCurrentRegion(player)) {
            throw new AssertionError("Incorrect ore drop preview or owner");
        }
        var item = items.getFirst();
        if (item.isValid() || item.getPickupDelay() != 10 || item.getUniqueId() == null
            || item.getItemStack().getType() != Material.DIAMOND || item.getItemStack().getAmount() != 1) {
            throw new AssertionError("Expected one pending diamond");
        }
        int pass = diamondDrops.merge(player.getUniqueId(), 1, Integer::sum);
        if (pass == 1) event.setCancelled(true);
        if (pass == 2) items.clear();
        if (pass == 3) {
            var changed = item.getItemStack().clone();
            changed.setAmount(2);
            item.setItemStack(changed);
            pendingDiamonds.put(player.getUniqueId(), item.getUniqueId());
        }
        getLogger().info("GardenGuard drops " + event.isCancelled() + " " + items.size()
            + " " + item.getItemStack().getAmount());
    }

    @EventHandler public void fillMap(PlayerMapFilledEvent event) {
        var player = event.getPlayer();
        if (!player.getName().equals("Gardener")) return;
        var old = event.getOriginalItem();
        var map = event.getCreatedMap();
        var hand = player.getInventory().getItemInMainHand();
        int id = map.getData(DataComponentTypes.MAP_ID).id();
        if (!Bukkit.isOwnedByCurrentRegion(player) || old.getType() != Material.MAP || old.getAmount() != 3 - id
            || hand.getType() != Material.MAP || hand.getAmount() != old.getAmount() - 1
            || map.getType() != Material.FILLED_MAP || map.getAmount() != 1) throw new AssertionError("Map input");
        old.setAmount(1);
        map.setData(DataComponentTypes.CUSTOM_NAME, Component.text("Orchard"));
        map.setAmount(2);
        if (id == 0) map.unsetData(DataComponentTypes.MAP_ID);
        if (event.getOriginalItem().getAmount() != 3 - id || event.getCreatedMap().getAmount() != 1) {
            throw new AssertionError("Expected independent map copies");
        }
        event.setCreatedMap(map);
        map.setAmount(3);
        getLogger().info("GardenGuard map " + id + " " + event.getCreatedMap().getAmount());
    }

    @EventHandler public void toss(PlayerDropItemEvent event) {
        var player = event.getPlayer();
        var item = event.getItemDrop();
        if (item.getItemStack().getType() != Material.COAL) return;
        if (!Bukkit.isOwnedByCurrentRegion(player) || !player.getUniqueId().equals(item.getThrower())
            || item.getPickupDelay() != 40 || item.isValid()) {
            throw new AssertionError("Expected a pending player throw");
        }
        int pass = throwsOfCoal.merge(player.getUniqueId(), 1, Integer::sum);
        int count = item.getItemStack().getAmount();
        if (pass <= 2) event.setCancelled(true);
        if (pass == 2) item.getItemStack().setAmount(3);
        if (pass == 3) item.setItemStack(org.bukkit.inventory.ItemStack.of(Material.GOLD_NUGGET, 2));
        var hand = player.getInventory().getItemInMainHand();
        player.sendMessage("Throw " + pass + " " + hand.getAmount() + " " + count + " "
            + item.getItemStack().getType() + " " + item.getItemStack().getAmount() + " " + event.isCancelled());
    }

    private boolean tracked(org.bukkit.entity.Player player, org.bukkit.entity.Item item) {
        return item.getUniqueId().equals(pendingDiamonds.get(player.getUniqueId()));
    }

    @EventHandler public void attempt(PlayerAttemptPickupItemEvent event) {
        var player = event.getPlayer();
        var item = event.getItem();
        if (!tracked(player, item)) return;
        if (!item.isValid() || item.getPickupDelay() > 0 || !Bukkit.isOwnedByCurrentRegion(player)) {
            throw new AssertionError("Expected a live collectible item on the player owner");
        }
        int pass = attempts.merge(player.getUniqueId(), 1, Integer::sum);
        if (pass == 1) {
            event.setCancelled(true);
            event.setFlyAtPlayer(true);
        }
        player.sendMessage("Attempt " + pass + " " + item.getItemStack().getAmount() + " "
            + event.getRemaining() + " " + event.isCancelled() + " " + event.getFlyAtPlayer());
    }

    @SuppressWarnings("deprecation")
    @EventHandler public void legacyPickup(PlayerPickupItemEvent event) {
        var player = event.getPlayer();
        if (!tracked(player, event.getItem())) return;
        int pass = attempts.get(player.getUniqueId());
        if (pass == 2) event.setCancelled(true);
        player.sendMessage("Legacy " + pass + " " + event.getItem().getItemStack().getAmount() + " "
            + event.getRemaining() + " " + event.isCancelled() + " " + event.getFlyAtPlayer());
    }

    @EventHandler public void pickupItem(EntityPickupItemEvent event) {
        if (!(event.getEntity() instanceof org.bukkit.entity.Player player) || !tracked(player, event.getItem())) return;
        int pass = attempts.get(player.getUniqueId());
        if (pass == 3) event.setCancelled(true);
        if (pass == 4) {
            var changed = event.getItem().getItemStack().clone();
            changed.setAmount(3);
            event.getItem().setItemStack(changed);
            pendingDiamonds.remove(player.getUniqueId());
        }
        player.sendMessage("Collect " + pass + " " + event.getItem().getItemStack().getAmount() + " "
            + event.getRemaining() + " " + event.isCancelled());
    }

    @EventHandler public void pickup(PlayerPickupExperienceEvent event) {
        var player = event.getPlayer();
        var orb = event.getExperienceOrb();
        if (!Bukkit.isOwnedByCurrentRegion(player) || player.getExpCooldown() != 0
            || orb.getSpawnReason() != ExperienceOrb.SpawnReason.BLOCK_BREAK
            || !player.getUniqueId().equals(orb.getTriggerEntityId()) || orb.getSourceEntityId() != null) {
            throw new AssertionError("Unexpected pickup context");
        }
        var previous = pickups.putIfAbsent(player.getUniqueId(), orb.getUniqueId());
        if (previous == null) event.setCancelled(true);
        else if (!previous.equals(orb.getUniqueId())) throw new AssertionError("Cancelled orb replaced");
        player.sendMessage("Pickup " + orb.getSpawnReason() + " " + orb.getExperience() + " "
            + orb.getCount() + " " + event.isCancelled());
    }

    @EventHandler public void cooldown(PlayerExpCooldownChangeEvent event) {
        int proposed = event.getNewCooldown();
        event.setNewCooldown(5);
        event.getPlayer().sendMessage("Cooldown " + event.getReason() + " " + proposed);
    }

    @EventHandler public void mend(PlayerItemMendEvent event) {
        var player = event.getPlayer();
        var item = event.getItem();
        if (!Bukkit.isOwnedByCurrentRegion(player)
            || !event.getExperienceOrb().getUniqueId().equals(pickups.get(player.getUniqueId()))
            || player.getInventory().getItem(event.getSlot()).getDurability() != item.getDurability()) {
            throw new AssertionError("Incorrect repair context");
        }
        int proposed = event.getRepairAmount();
        if (proposed > 3) event.setRepairAmount(2);
        else event.setCancelled(true);
        player.sendMessage("Mend " + event.getSlot() + " " + item.getType() + " " + item.getDurability()
            + " " + proposed + " " + event.getConsumedExperience() + " " + event.getRepairAmount()
            + " " + event.isCancelled());
    }

    @EventHandler public void credit(PlayerExpChangeEvent event) {
        var player = event.getPlayer();
        if (!(event.getSource() instanceof ExperienceOrb orb) || !Bukkit.isOwnedByCurrentRegion(player)
            || !orb.getUniqueId().equals(pickups.remove(player.getUniqueId()))) {
            throw new AssertionError("Lost the original orb");
        }
        int before = event.getAmount();
        event.setAmount(before + 5);
        player.sendMessage("Credit " + player.getExpCooldown() + " " + before + " " + event.getAmount());
    }

    @EventHandler(ignoreCancelled = true)
    public void onPlace(BlockPlaceEvent event) {
        if (event.getBlock().getType() == Material.DIRT) {
            event.setCancelled(true);
            var support = dirtClicks.remove(event.getPlayer().getUniqueId());
            if (support == null || !support.equals(event.getBlockAgainst().getLocation())) {
                throw new AssertionError("Expected a matching dirt right click before placement");
            }
            getLogger().info("GardenGuard denied dirt");
        }
    }

    private final java.util.concurrent.atomic.AtomicBoolean firstCharge = new java.util.concurrent.atomic.AtomicBoolean(true);
    private final java.util.concurrent.atomic.AtomicBoolean firstBook = new java.util.concurrent.atomic.AtomicBoolean(true);

    @EventHandler public void useBlock(PlayerInteractEvent event) {
        if (event.getAction() == org.bukkit.event.block.Action.RIGHT_CLICK_BLOCK
            && event.getMaterial() == Material.DIRT && event.getClickedBlock() != null) {
            dirtClicks.put(event.getPlayer().getUniqueId(), event.getClickedBlock().getLocation());
        }
        if (!"SignalTrial".equals(event.getPlayer().getName())) return;
        var block = event.getClickedBlock();
        if (block == null || (block.getType() != Material.RESPAWN_ANCHOR && block.getType() != Material.CHISELED_BOOKSHELF)) return;
        if (event.isAsynchronous() || !Bukkit.isPrimaryThread() || Bukkit.isGlobalTickThread()
            || !Bukkit.isOwnedByCurrentRegion(event.getPlayer()) || !Bukkit.isOwnedByCurrentRegion(block)
            || event.getHand() != org.bukkit.inventory.EquipmentSlot.HAND || block.getY() != 64
            || event.getAction() != org.bukkit.event.block.Action.RIGHT_CLICK_BLOCK
            || event.useInteractedBlock() != Result.ALLOW || event.useItemInHand() != Result.DEFAULT)
            throw new AssertionError("Block interaction context");
        var item = event.getItem();
        if (block.getType() == Material.RESPAWN_ANCHOR) {
            if (block.getX() != 42 || block.getZ() != 38 || event.getBlockFace() != BlockFace.UP
                || !(block.getBlockData() instanceof org.bukkit.block.data.type.RespawnAnchor anchor)
                || anchor.getCharges() != 0 || item.getType() != Material.GLOWSTONE || item.getAmount() != 2)
                throw new AssertionError("Anchor proposal");
            if (firstCharge.getAndSet(false)) event.setCancelled(true);
        } else {
            if (block.getX() != 38 || block.getZ() != 42 || !(block.getState() instanceof org.bukkit.block.ChiseledBookshelf shelf)
                || shelf.getInventory().getSize() != 6) throw new AssertionError("Shelf snapshot");
            if (event.getBlockFace() == BlockFace.NORTH) {
                var point = event.getInteractionPoint().subtract(block.getLocation()).toVector();
                if (shelf.getSlot(point) != 4 || shelf.getLastInteractedSlot() != -1 || !shelf.getInventory().isEmpty()
                    || item.getType() != Material.BOOK || item.getAmount() != 2) throw new AssertionError("Shelf insertion");
                if (firstBook.getAndSet(false)) event.setUseInteractedBlock(Result.DENY);
                else event.setUseItemInHand(Result.DENY);
            } else {
                if (event.getBlockFace() != BlockFace.UP || shelf.getLastInteractedSlot() != 4
                    || shelf.getInventory().getItem(4).getType() != Material.BOOK
                    || item.getType() != Material.GLOWSTONE || item.getAmount() != 1) throw new AssertionError("Filled shelf");
                event.setUseItemInHand(Result.DENY);
            }
        }
        getLogger().info("GardenGuard use " + block.getType() + " " + event.getBlockFace()
            + " " + event.useInteractedBlock() + " " + event.useItemInHand());
    }

    private final java.util.concurrent.atomic.AtomicBoolean firstInsert = new java.util.concurrent.atomic.AtomicBoolean(true);
    private final java.util.concurrent.atomic.AtomicBoolean firstPage = new java.util.concurrent.atomic.AtomicBoolean(true);
    private final java.util.concurrent.atomic.AtomicBoolean firstTake = new java.util.concurrent.atomic.AtomicBoolean(true);

    private static void checkLectern(Player player, org.bukkit.block.Lectern stand, int page, boolean filled) {
        var block = stand.getBlock();
        if (!Bukkit.isPrimaryThread() || Bukkit.isGlobalTickThread() || !Bukkit.isOwnedByCurrentRegion(player)
            || !Bukkit.isOwnedByCurrentRegion(block) || block.getX() != 40 || block.getY() != 64 || block.getZ() != 38
            || stand.getPage() != page || stand.getInventory().isEmpty() == filled
            || !(block.getBlockData() instanceof org.bukkit.block.data.type.Lectern state) || state.hasBook() != filled) {
            throw new AssertionError("Incorrect lectern snapshot");
        }
    }

    @EventHandler public void insertBook(PlayerInsertLecternBookEvent event) {
        if (!"SignalTrial".equals(event.getPlayer().getName())) return;
        checkLectern(event.getPlayer(), event.getLectern(), 0, false);
        var book = event.getBook();
        var draft = book.getData(DataComponentTypes.WRITABLE_BOOK_CONTENT);
        if (book.getAmount() != 1 || draft == null || draft.pages().size() != 1 || !draft.pages().getFirst().raw().equals("Seed"))
            throw new AssertionError("Wrong book proposal");
        if (firstInsert.getAndSet(false)) event.setCancelled(true);
        else {
            var replacement = book.clone();
            replacement.setData(DataComponentTypes.WRITABLE_BOOK_CONTENT, WritableBookContent.writeableBookContent()
                .addPages(List.of("Field notes", "Tracks in snow 雪", "Last page 🌙")).build());
            event.setBook(replacement);
        }
        getLogger().info("GardenGuard lectern insert " + event.isCancelled());
    }

    @EventHandler public void changePage(PlayerLecternPageChangeEvent event) {
        if (!"SignalTrial".equals(event.getPlayer().getName())) return;
        checkLectern(event.getPlayer(), event.getLectern(), 0, true);
        if (event.getOldPage() != 0 || event.getNewPage() != 1
            || event.getPageChangeDirection() != PlayerLecternPageChangeEvent.PageChangeDirection.RIGHT)
            throw new AssertionError("Wrong page proposal");
        if (firstPage.getAndSet(false)) event.setCancelled(true);
        else event.setNewPage(2);
        getLogger().info("GardenGuard lectern page " + event.isCancelled() + " " + event.getNewPage());
    }

    @EventHandler public void takeBook(PlayerTakeLecternBookEvent event) {
        if (!"SignalTrial".equals(event.getPlayer().getName())) return;
        checkLectern(event.getPlayer(), event.getLectern(), 2, true);
        if (event.getInventory().getType() != InventoryType.LECTERN
            || event.getBook().getData(DataComponentTypes.WRITABLE_BOOK_CONTENT).pages().size() != 3)
            throw new AssertionError("Wrong book on take");
        event.setCancelled(firstTake.getAndSet(false));
        getLogger().info("GardenGuard lectern take " + event.isCancelled());
    }

    @EventHandler public void signPacket(UncheckedSignChangeEvent event) {
        var player = event.getPlayer();
        if (!"SignalTrial".equals(player.getName())) return;
        var pos = event.getEditedBlockPosition();
        if (event.isAsynchronous() || !Bukkit.isOwnedByCurrentRegion(player)
            || pos.blockX() != 38 || pos.blockY() != 64 || pos.blockZ() != 40 || event.lines().size() != 4) {
            throw new AssertionError("Wrong unchecked sign context");
        }
        if (event.lines().getFirst().equals(Component.text("unchecked"))) event.setCancelled(true);
        getLogger().info("GardenGuard sign packet " + event.getSide() + " " + event.isCancelled());
    }

    @EventHandler public void signChange(SignChangeEvent event) {
        var player = event.getPlayer();
        if (!"SignalTrial".equals(player.getName())) return;
        var block = event.getBlock();
        if (event.isAsynchronous() || event.isCancelled() || !Bukkit.isPrimaryThread() || Bukkit.isGlobalTickThread()
            || !Bukkit.isOwnedByCurrentRegion(player) || !Bukkit.isOwnedByCurrentRegion(block)
            || block.getX() != 38 || block.getY() != 64 || block.getZ() != 40 || block.getType() != Material.OAK_SIGN) {
            throw new AssertionError("Wrong sign editor or block");
        }
        if (event.getSide() == Side.FRONT) {
            if (!event.line(0).equals(Component.text("rejected"))) throw new AssertionError("Unchecked veto leaked");
            event.setCancelled(true);
        } else {
            if (!event.line(0).equals(Component.text("Leaf")) || !event.line(3).equals(Component.text("🍏"))) {
                throw new AssertionError("Wrong filtered sign text");
            }
            event.line(1, Component.text("Oak: 4"));
            event.line(2, null);
            event.line(3, Component.text("🍏 east"));
        }
        getLogger().info("GardenGuard sign change " + event.getSide() + " " + event.isCancelled());
    }

    private final java.util.concurrent.atomic.AtomicReference<java.util.UUID> suction = new java.util.concurrent.atomic.AtomicReference<>();

    @EventHandler public void hopperPickup(InventoryPickupItemEvent event) {
        var inventory = event.getInventory();
        var at = inventory.getLocation();
        if (at == null || at.getX() != 41 || at.getY() != 64 || at.getZ() != 40) return;
        var item = event.getItem();
        if (event.isAsynchronous() || event.isCancelled() || !Bukkit.isPrimaryThread() || Bukkit.isGlobalTickThread()
            || !Bukkit.isOwnedByCurrentRegion(at) || !Bukkit.isOwnedByCurrentRegion(item) || !item.isValid()
            || !(inventory.getHolder() instanceof org.bukkit.block.Hopper) || !inventory.isEmpty()
            || item.getThrower() == null || item.getPickupDelay() <= 0
            || item.getItemStack().getType() != Material.EMERALD || item.getItemStack().getAmount() != 3) {
            throw new AssertionError("Incorrect hopper pickup snapshot");
        }
        if (suction.compareAndSet(null, item.getUniqueId())) event.setCancelled(true);
        else if (!suction.get().equals(item.getUniqueId())) throw new AssertionError("Different pickup after veto");
        getLogger().info("GardenGuard suction " + event.isCancelled());
    }

    @EventHandler public void hopperPush(InventoryMoveItemEvent event) {
        var source = event.getSource();
        var at = source.getLocation();
        if (at == null || at.getX() != 42 || at.getY() != 65 || at.getZ() != 40) return;
        var destination = event.getDestination();
        var to = destination.getLocation();
        if (event.isAsynchronous() || event.isCancelled() || !Bukkit.isPrimaryThread() || Bukkit.isGlobalTickThread()
            || !Bukkit.isOwnedByCurrentRegion(at) || to == null || !Bukkit.isOwnedByCurrentRegion(to)
            || to.getWorld() != at.getWorld() || to.getX() != 42 || to.getY() != 64 || to.getZ() != 40
            || event.getInitiator() != source || source.getType() != InventoryType.HOPPER || source.getSize() != 5
            || destination.getType() != InventoryType.CHEST || destination.getSize() != 27) {
            throw new AssertionError("Wrong hopper owner or endpoints");
        }
        var item = event.getItem();
        var input = source.getItem(0);
        var output = destination.getItem(0);
        if (item.getType() != Material.STONE || item.getAmount() != 1 || input == null || !input.equals(item)
            || (output != null && !output.getType().isAir())) throw new AssertionError("Stale hopper proposal");
        if (firstPush.getAndSet(false)) event.setCancelled(true);
        else event.setItem(org.bukkit.inventory.ItemStack.of(Material.DIAMOND, 1));
        getLogger().info("GardenGuard hopper " + event.isCancelled() + " " + event.getItem().getType()
            + " " + event.getItem().getAmount());
    }

    @EventHandler
    public void onSignal(BlockRedstoneEvent event) {
        var block = event.getBlock();
        if (block.getY() != 64 || block.getZ() != 42 || block.getX() < 40 || block.getX() > 42) return;
        if (event.isAsynchronous() || !Bukkit.isPrimaryThread() || Bukkit.isGlobalTickThread()
            || !Bukkit.isOwnedByCurrentRegion(block) || !getServer().isOwnedByCurrentRegion(block)
            || !Bukkit.isOwnedByCurrentRegion(block.getWorld(), block.getX() >> 4, block.getZ() >> 4)) {
            throw new AssertionError("Wrong redstone owner");
        }
        var data = block.getBlockData();
        int before = switch (data) {
            case org.bukkit.block.data.AnaloguePowerable wire -> wire.getPower();
            case org.bukkit.block.data.Powerable lever -> lever.isPowered() ? 15 : 0;
            case org.bukkit.block.data.Lightable lamp -> lamp.isLit() ? 15 : 0;
            default -> throw new AssertionError("Unexpected signal block " + data);
        };
        if (before != event.getOldCurrent()) throw new AssertionError("Stale signal state " + data);
        int proposed = event.getNewCurrent();
        switch (block.getType()) {
            case LEVER -> {
                if (firstLever.getAndSet(false)) event.setNewCurrent(7);
            }
            case REDSTONE_WIRE -> {
                var input = block.getRelative(-1, 0, 0).getBlockData();
                if (!(input instanceof org.bukkit.block.data.Powerable source)
                        || source.isPowered() != (proposed > 0)) throw new AssertionError("Stale lever " + input);
                event.setNewCurrent(Math.min(6, proposed));
            }
            case REDSTONE_LAMP -> {
                var input = block.getRelative(-1, 0, 0).getBlockData();
                if (!(input instanceof org.bukkit.block.data.AnaloguePowerable wire)
                        || wire.getPower() != (proposed == 0 ? 0 : 6)) throw new AssertionError("Stale wire " + input);
                if (proposed == 0) event.setNewCurrent(7);
            }
            default -> throw new AssertionError("Unexpected signal type " + block.getType());
        }
        getLogger().info("GardenGuard signal " + block.getX() + " " + block.getType()
            + " " + before + " " + proposed + " " + event.getNewCurrent());
    }

    private void bucket(PlayerBucketEvent event, Set<UUID> seen) {
        var player = event.getPlayer();
        var block = event.getBlock();
        var clicked = event.getBlockClicked();
        if (!Bukkit.isOwnedByCurrentRegion(player) || !Bukkit.isPrimaryThread()
            || !Bukkit.isOwnedByCurrentRegion(block.getWorld(), block.getX() >> 4, block.getZ() >> 4)) {
            throw new AssertionError("Incorrect bucket owner");
        }
        var original = event.getItemStack();
        getLogger().info("GardenGuard bucket " + event.getBucket() + " " + event.getHand()
            + " " + block.getX() + " " + block.getY() + " " + block.getZ() + " " + block.getType()
            + " clicked " + clicked.getY() + " " + clicked.getType() + " " + event.getBlockFace()
            + " result " + original.getType() + " " + original.getAmount());
        if (seen.add(player.getUniqueId())) event.setCancelled(true);
    }

    @EventHandler(ignoreCancelled = true)
    public void onEmpty(PlayerBucketEmptyEvent event) {
        bucket(event, pours);
        // A veto here must suppress the subsequent level-change event.
        if (event.getBlock().getType() == Material.WATER_CAULDRON) event.setCancelled(true);
    }

    private void machines(org.bukkit.World world) {
        var block = world.getBlockAt(1572, 61, 36);
        var current = (org.bukkit.block.Furnace) block.getState();
        var copy = (org.bukkit.block.Furnace) block.getState(true);
        int burn = copy.getBurnTime();
        if (current.isSnapshot() || !copy.isSnapshot() || !copy.isPlaced() || burn <= 0 || burn > 16000
            || current.getBurnTime() != burn || copy.getCookTime() != 0 || copy.getCookTimeTotal() != 70000
            || copy.getCookSpeedMultiplier() != 1.5 || !((org.bukkit.block.data.Lightable) copy.getBlockData()).isLit()
            || !(world.getBlockAt(1573, 61, 36).getState() instanceof org.bukkit.block.BlastFurnace)
            || !(world.getBlockAt(1574, 61, 36).getState() instanceof org.bukkit.block.Smoker)) {
            throw new AssertionError("Incorrect furnace state");
        }
        var stand = (org.bukkit.block.BrewingStand) world.getBlockAt(1575, 61, 36).getState(false);
        if (stand.isSnapshot() || stand.getBrewingTime() != 0 || stand.getFuelLevel() != 9
            || stand.getRecipeBrewTime() != 218) throw new AssertionError("Incorrect brewing stand state");
        try {
            stand.setFuelLevel(0);
            throw new AssertionError("Accepted unsupported machine mutation");
        } catch (UnsupportedOperationException expected) {
            if (stand.getFuelLevel() != 9) throw new AssertionError("Changed stand fuel");
        }
        Bukkit.getRegionScheduler().runDelayed(this, world, 98, 2, task -> {
            if (current.getBurnTime() >= burn || copy.getBurnTime() != burn) {
                throw new AssertionError("Incorrect live and detached burn timers");
            }
            getLogger().info("GardenGuard verified machine timers");
        }, 2L);
    }

    private static boolean bambooPlot(org.bukkit.block.Block block) {
        return block.getX() == 38 && block.getY() == 64 && block.getZ() == 42
            && block.getType() == Material.BAMBOO_SAPLING;
    }

    @EventHandler public void bambooSpread(BlockSpreadEvent event) {
        var source = event.getSource();
        if (!bambooPlot(source)) return;
        var target = event.getBlock();
        var proposal = event.getNewState();
        if (event.isAsynchronous() || event.isCancelled() || !Bukkit.isPrimaryThread()
            || !Bukkit.isOwnedByCurrentRegion(source) || !Bukkit.isOwnedByCurrentRegion(target)
            || !source.getLocation().add(0, 1, 0).equals(target.getLocation()) || target.getType() != Material.AIR
            || !proposal.isPlaced() || proposal.getBlock() != target || !(proposal.getBlockData() instanceof Bamboo data)
            || data.getLeaves() != Bamboo.Leaves.SMALL || data.getStage() != 0 || data.getAge() != 0) {
            throw new AssertionError("Incorrect bamboo spread");
        }
        if (bambooSpreads.incrementAndGet() == 1) {
            event.setCancelled(true);
        } else {
            data.setLeaves(Bamboo.Leaves.LARGE);
            proposal.setBlockData(data);
        }
    }

    @EventHandler public void bambooFertilize(BlockFertilizeEvent event) {
        var player = event.getPlayer();
        if (player == null || !player.getName().equals("Gardener") || !bambooPlot(event.getBlock())) return;
        int attempt = bambooSpreads.get();
        if (attempt < 2 || event.isCancelled() || event.isAsynchronous() || !Bukkit.isOwnedByCurrentRegion(player)
            || event.getBlocks().size() != 1) throw new AssertionError("Bamboo capture before spread");
        var proposal = event.getBlocks().getFirst();
        if (!event.getBlock().getLocation().add(0, 1, 0).equals(proposal.getLocation())
            || proposal.getBlock().getType() != Material.AIR || !(proposal.getBlockData() instanceof Bamboo data)
            || data.getLeaves() != Bamboo.Leaves.LARGE || data.getStage() != 0) {
            throw new AssertionError("Lost bamboo spread edit");
        }
        if (attempt == 2) event.setCancelled(true);
        else {
            data.setStage(1);
            proposal.setBlockData(data);
        }
        player.sendMessage("Bamboo " + attempt + " cancelled " + event.isCancelled());
    }

    @EventHandler public void onFertilize(BlockFertilizeEvent event) {
        var player = event.getPlayer();
        var block = event.getBlock();
        if (player == null || !player.getName().equals("Gardener") || block.getX() != 38
            || block.getY() != 64 || block.getZ() != 40 || block.getType() != Material.WHEAT) return;
        if (event.isCancelled() || event.isAsynchronous() || !Bukkit.isPrimaryThread()
            || !Bukkit.isOwnedByCurrentRegion(player) || !Bukkit.isOwnedByCurrentRegion(block)
            || event.getBlocks().size() != 1) throw new AssertionError("Incorrect fertilization context");
        var proposal = event.getBlocks().getFirst();
        int before = ((Ageable) block.getState().getBlockData()).getAge();
        var crop = (Ageable) proposal.getBlockData();
        int natural = crop.getAge();
        if (!proposal.isPlaced() || !proposal.getLocation().equals(block.getLocation())
            || proposal.getType() != Material.WHEAT || before != 0 || natural < 2 || natural > 5) {
            throw new AssertionError("Incorrect wheat proposal");
        }
        int attempt = wheatAttempts.incrementAndGet();
        if (attempt == 1) event.setCancelled(true);
        else if (attempt == 2) {
            crop.setAge(crop.getMaximumAge());
            proposal.setBlockData(crop);
        }
        if (((Ageable) block.getBlockData()).getAge() != before) throw new AssertionError("Live wheat changed early");
        player.sendMessage("Wheat attempt " + attempt);
        // Exceed the callback line limit in UTF-8. The next message and the
        // proposal decision must still arrive intact after the skipped line.
        if (attempt == 2) player.sendMessage("🌱".repeat(2049));
        player.sendMessage(Component.text(event.isCancelled() ? "Wheat growth cancelled"
            : "Wheat age " + ((Ageable) proposal.getBlockData()).getAge() + " 🌱"));
        getLogger().info("GardenGuard fertilize " + block.getX() + " " + block.getY() + " " + block.getZ()
            + " " + attempt + " " + before + " " + natural + " " + ((Ageable) proposal.getBlockData()).getAge()
            + " " + event.isCancelled());
    }

    @EventHandler public void onIgnite(BlockIgniteEvent event) {
        var player = event.getPlayer();
        var block = event.getBlock();
        if (player == null || !"Gardener".equals(player.getName()) || block.getX() != 40
            || block.getY() != 64 || block.getZ() != 38) return;
        if (event.isCancelled() || event.isAsynchronous() || event.getIgnitingEntity() != player
            || event.getIgnitingBlock() != null || !Bukkit.isOwnedByCurrentRegion(player)
            || !Bukkit.isOwnedByCurrentRegion(block) || block.getType() != Material.CANDLE
            || ((org.bukkit.block.data.Lightable) block.getBlockData()).isLit()) {
            throw new AssertionError("Incorrect candle ignition context");
        }
        switch (event.getCause()) {
            case FLINT_AND_STEEL -> {
                event.setCancelled(true);
                player.sendMessage("Candle flint cancelled");
            }
            case FIREBALL -> player.sendMessage(Component.text("Candle fire charge allowed"));
            default -> throw new AssertionError("Unexpected candle ignition " + event.getCause());
        }
    }

    @EventHandler public void onCauldron(CauldronLevelChangeEvent event) {
        if (!(event.getEntity() instanceof Player player) || !player.getName().equals("Gardener")) return;
        var block = event.getBlock();
        var proposal = event.getNewState();
        if (event.isAsynchronous() || !Bukkit.isPrimaryThread() || !Bukkit.isOwnedByCurrentRegion(player)
            || !Bukkit.isOwnedByCurrentRegion(block) || !proposal.isPlaced()
            || !proposal.getLocation().equals(block.getLocation())) {
            throw new AssertionError("Incorrect cauldron owner or position");
        }
        var old = block.getState().getBlockData();
        int before = old instanceof Levelled levelled ? levelled.getLevel() : 0;
        var water = (Levelled) proposal.getBlockData();
        int proposed = water.getLevel();
        switch (event.getReason()) {
            case BUCKET_EMPTY -> {
                water.setLevel(2);
                proposal.setBlockData(water);
            }
            case BOTTLE_FILL -> event.setCancelled(true);
            default -> throw new AssertionError("Unexpected cauldron reason " + event.getReason());
        }
        if (!old.equals(block.getBlockData())) throw new AssertionError("Proposal changed the live cauldron");
        getLogger().info("GardenGuard cauldron " + event.getReason() + " " + block.getType() + " " + before
            + " " + proposal.getType() + " " + proposed + " " + ((Levelled) proposal.getBlockData()).getLevel()
            + " " + event.isCancelled());
    }

    private final java.util.concurrent.atomic.AtomicInteger feeds = new java.util.concurrent.atomic.AtomicInteger();

    @EventHandler public void love(org.bukkit.event.entity.EntityEnterLoveModeEvent event) {
        var player = event.getHumanEntity();
        if (player == null || !"Gardener".equals(player.getName())) return;
        var cow = event.getEntity();
        int attempt = feeds.incrementAndGet();
        var main = player.getInventory().getItemInMainHand();
        var off = player.getInventory().getItemInOffHand();
        var food = attempt == 1 ? main : off;
        var other = attempt == 1 ? off : main;
        if (!(cow instanceof org.bukkit.entity.Cow) || !cow.isValid() || !cow.isAdult() || cow.getAge() != 0
            || !Bukkit.isOwnedByCurrentRegion(cow) || !Bukkit.isOwnedByCurrentRegion(player)
            || !Bukkit.isOwnedByCurrentRegion(cow.getLocation()) || event.getTicksInLove() != 600
            || cow.isLoveMode() || cow.getLoveModeTicks() != (attempt == 3 ? -37 : 0)
            || !java.util.Objects.equals(cow.getBreedCause(), attempt == 3 ? player.getUniqueId() : null)
            || other.getType() != Material.HONEY_BOTTLE || other.getAmount() != 2
            || (attempt == 3 ? !food.isEmpty() : food.getType() != Material.WHEAT || food.getAmount() != 3 - attempt)) {
            throw new AssertionError("Invalid cow feed " + attempt + " " + main + " " + off);
        }
        if (attempt == 1) event.setCancelled(true);
        else event.setTicksInLove(attempt == 2 ? -37 : Integer.MAX_VALUE);
        getLogger().info("GardenGuard feed " + attempt + " " + event.isCancelled() + " " + event.getTicksInLove()
            + " " + cow.getUniqueId().toString().replace("-", ""));
    }

    @EventHandler(ignoreCancelled = true)
    public void onFill(PlayerBucketFillEvent event) {
        bucket(event, fills);
        if (event.getItemStack().getType() == Material.MILK_BUCKET) {
            if (event.getBlockFace() != org.bukkit.block.BlockFace.SELF || event.getBucket() != Material.BUCKET
                || !event.getBlock().getLocation().equals(event.getBlockClicked().getLocation())) {
                throw new AssertionError("Wrong cow bucket context");
            }
            if (event.getHand() == org.bukkit.inventory.EquipmentSlot.HAND) event.setCancelled(true);
            else event.setItemStack(org.bukkit.inventory.ItemStack.of(Material.HONEY_BOTTLE, 2));
        } else if (!event.isCancelled() && event.getItemStack().getType() == Material.WATER_BUCKET) {
            event.setItemStack(org.bukkit.inventory.ItemStack.of(Material.EMERALD, 2));
        }
    }

    @EventHandler public void onInventoryClose(InventoryCloseEvent event) {
        if (event.getReason() == InventoryCloseEvent.Reason.UNLOADED
            && event.getInventory().getType() == InventoryType.CRAFTING) {
            awaitingInventoryUnload.remove(event.getPlayer().getUniqueId());
        }
        if (event.getReason() == InventoryCloseEvent.Reason.PLUGIN) {
            waitingForClose.remove(event.getPlayer().getUniqueId());
        }
    }

    @Override public void onDisable() {
        if (first != null) getLogger().info("GardenGuard terminal " + first.getExecutionState() + " " + first.cancel());
        if (!awaitingInventoryUnload.isEmpty()) {
            throw new AssertionError("Missing crafting inventory close after quit for " + awaitingInventoryUnload.size() + " players");
        }
        getLogger().info("GardenGuard disabled");
    }
}
