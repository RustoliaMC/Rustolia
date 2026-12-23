//! Custom menu requests use the live player's mailbox. Menu callbacks
//! retain the host's session-scoped command stub until the connection ends.

use super::super::commands::{Dispatch, menu_exchange};
use crate::plugins::{ffi, live_access};
use rustolia::{menu, nbt};
use std::sync::Arc;

pub(crate) const LIMIT: usize = 256 * 1024;
const OPEN_VILLAGER: i32 = -9;
const OPEN_CUSTOM_MERCHANT: i32 = -10;
const UPDATE_OFFERS: i32 = -11;
pub(crate) type ReadWord = extern "C" fn(i32) -> i64;

pub(crate) fn decode_kind(kind: i32, size: usize) -> Option<menu::PluginMenuKind> {
    menu::PluginMenuKind::from_wire(kind, size)
}

pub(super) fn read_payload(length: usize, read: ReadWord) -> Vec<u8> {
    let mut payload = Vec::with_capacity(length);
    for offset in (0..length).step_by(8) {
        let word = read(offset as i32).to_be_bytes();
        payload.extend_from_slice(&word[..(length - offset).min(8)]);
    }
    payload
}

/// The payload is a network NBT title followed by size-delimited stacks.
pub(crate) fn open(
    id: i32,
    token: i32,
    kind: i32,
    size: i32,
    length: i32,
    read: Option<ReadWord>,
    dispatch: Option<Dispatch>,
) -> i32 {
    ffi(|| {
        if kind < 0 {
            return open_native(id, token, kind, size, length, read, dispatch);
        }
        let size = usize::try_from(size).ok()?;
        let kind = decode_kind(kind, size)?;
        let length = usize::try_from(length).ok()?;
        if id <= 0 || token <= 0 || !(size * 2 + 1..=LIMIT).contains(&length) {
            return None;
        }
        let (read, dispatch) = (read?, dispatch?);
        let live = live_access()?;
        if !live.players.owns_entity(id) {
            return Some(-2);
        }
        let payload = read_payload(length, read);
        let (title, offset) = nbt::read_network_prefix(&payload, nbt::Limits::default()).ok()?;
        let items = menu::read_plugin_stacks(&payload[offset..], size, &live.registry).ok()?;
        let callback = Arc::new(move |action, input| menu_exchange(dispatch, id, action, input));
        live.players
            .plugin_open_menu(id, token, kind, title, items, callback)
            .map(i32::from)
    })
}

// Negative kinds request a vanilla workstation or resident merchant.
fn open_native(
    id: i32,
    token: i32,
    kind: i32,
    force: i32,
    length: i32,
    read: Option<ReadWord>,
    dispatch: Option<Dispatch>,
) -> Option<i32> {
    if id <= 0 || token > 0 || !matches!(force, 0 | 1) {
        return None;
    }
    let live = live_access()?;
    if !live.players.owns_entity(id) {
        return Some(-2);
    }
    let read = read?;
    if matches!(kind, OPEN_CUSTOM_MERCHANT | UPDATE_OFFERS) {
        let length = usize::try_from(length).ok()?;
        if !(1..=LIMIT).contains(&length) {
            return None;
        }
        let payload = read_payload(length, read);
        if kind == UPDATE_OFFERS && token < 0 {
            return Some(i32::from(live.players.plugin_update_merchant_offers(
                id, token, offers(&payload, &live.registry)?,
            ).is_ok()));
        }
        if kind != OPEN_CUSTOM_MERCHANT || token != 0 {
            return None;
        }
        let (title, offset) = nbt::read_network_prefix(&payload, nbt::Limits::default()).ok()?;
        let offers = offers(&payload[offset..], &live.registry)?;
        let dispatch = dispatch?;
        let callback = Arc::new(move |action, input| menu_exchange(dispatch, id, action, input));
        let token = live.players.plugin_request_custom_merchant(id, title, offers, callback).ok()?;
        return Some(token.saturating_neg());
    }
    let dispatch = dispatch?;
    if token != 0 {
        return None;
    }
    let (station, merchant) = if kind == OPEN_VILLAGER && length == 20 {
        let payload = read_payload(20, read);
        let entity = i32::from_be_bytes(payload[..4].try_into().ok()?);
        (None, Some((entity, payload[4..].try_into().ok()?)))
    } else if length == 12 {
        let block = match kind {
            -1 => "minecraft:crafting_table",
            -2 => "minecraft:anvil",
            -3 => "minecraft:enchanting_table",
            -4 => "minecraft:grindstone",
            -5 => "minecraft:loom",
            -6 => "minecraft:cartography_table",
            -7 => "minecraft:smithing_table",
            -8 => "minecraft:stonecutter",
            _ => return None,
        };
        let payload = read_payload(12, read);
        let pos = std::array::from_fn(|i| i32::from_be_bytes(payload[4 * i..4 * i + 4].try_into().unwrap()));
        (Some((pos, block)), None)
    } else {
        return None;
    };
    let callback = Arc::new(move |action, input| menu_exchange(dispatch, id, action, input));
    match live.players.plugin_request_java_menu(id, station, merchant, force == 1, callback) {
        Ok(token) => Some(token.saturating_neg()),
        Err(_) => None,
    }
}

fn offers(
    payload: &[u8],
    registry: &rustolia::registry::RegistrySnapshot,
) -> Option<Vec<rustolia::trading::Offer>> {
    let (&count, mut data) = payload.split_first()?;
    let mut offers = Vec::with_capacity(count.into());
    for _ in 0..count {
        let (size, rest) = data.split_at_checked(4)?;
        let length = u32::from_be_bytes(size.try_into().ok()?) as usize;
        let (offer, rest) = rest.split_at_checked(length)?;
        offers.push(crate::live::villagers::decode_offer(offer, registry)?);
        data = rest;
    }
    data.is_empty().then_some(offers)
}

pub(crate) fn close(id: i32, token: i32) -> i32 {
    ffi(|| {
        if id <= 0 || token == 0 {
            return None;
        }
        let live = live_access()?;
        if !live.players.owns_entity(id) {
            return Some(-2);
        }
        live.players.plugin_close_menu(id, token).map(i32::from)
    })
}

// A negative length selects native slot edits. The existing cursor request
// uses a positive length and is unchanged.
fn slots(
    live: &crate::live::LiveAccess,
    id: i32,
    token: i32,
    payload: &[u8],
) -> Option<i32> {
    let (&size, payload) = payload.split_first()?;
    let (indices, stacks) = payload.split_at_checked(usize::from(size))?;
    let mut seen = [false; 54];
    for &slot in indices {
        if std::mem::replace(seen.get_mut(usize::from(slot))?, true) {
            return None;
        }
    }
    let items = menu::read_plugin_stacks(stacks, indices.len(), &live.registry).ok()?;
    let slots = indices.iter().copied().map(usize::from).zip(items).collect();
    live.players.plugin_menu_slots(id, token, slots).map(i32::from)
}

pub(crate) fn cursor(id: i32, token: i32, length: i32, read: Option<ReadWord>) -> i32 {
    ffi(|| {
        let editing_slots = length < 0;
        let length = length.unsigned_abs() as usize;
        if id <= 0 || token == 0 || !(2..=LIMIT).contains(&length) {
            return None;
        }
        let read = read?;
        let live = live_access()?;
        if !live.players.owns_entity(id) {
            return Some(-2);
        }
        let payload = read_payload(length, read);
        if editing_slots {
            if token >= 0 {
                return None;
            }
            return slots(&live, id, token, &payload);
        }
        let cursor = menu::read_plugin_stacks(&payload, 1, &live.registry)
            .ok()?
            .pop()?;
        live.players
            .plugin_menu_cursor(id, token, cursor)
            .map(i32::from)
    })
}

#[cfg(test)]
mod tests {
    use std::{env, fs, io, path::Path, process::Command};

    #[test]
    fn decodes_custom_inventory_sizes() {
        let sizes = [
            27, 5, 9, 3, 3, 3, 10, 5, 2, 3, 3, 4, 2, 3, 4, 1, 3, 1, 27, 9, 36,
        ];
        for (id, size) in sizes.into_iter().enumerate() {
            let id = id as i32;
            assert_eq!(super::decode_kind(id, size).unwrap().slots(), size);
            assert_eq!(super::decode_kind(id, size + 1), None);
        }
        assert_eq!(super::decode_kind(21, 27), None);
        assert_eq!(super::decode_kind(-1, 27), None);
        for size in (9..=54).step_by(9) {
            assert_eq!(
                super::decode_kind(0, size),
                Some(rustolia::menu::PluginMenuKind::Chest((size / 9) as u8))
            );
        }
    }

    // Use the assembled server's registry and Bukkit view implementations.
    // Stub the player, native boundary and listener decisions.
    #[test]
    #[ignore = "requires JDK 25 on PATH and the assembled plugin host"]
    fn inventory_host_click_drag_creative_and_custom_layouts() -> io::Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()?;
        let host = root.join("canvas-server/build/rustolia/plugin-host");
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let out = env::temp_dir().join(format!("menu-test-{}-{nonce}", std::process::id()));
        fs::create_dir(&out)?;
        let result = (|| -> io::Result<()> {
            let source = out.join("MenuSmoke.java");
            fs::write(&source, PROBE)?;
            let cp = fs::read_to_string(host.join("classpath.txt"))?;
            let cp = env::join_paths(
                std::iter::once(out.clone()).chain(cp.lines().map(|entry| host.join(entry))),
            )
            .map_err(io::Error::other)?;
            let mut javac = Command::new("javac");
            javac
                .current_dir(&out)
                .args(["--release", "25", "-proc:none", "-cp"])
                .arg(&cp)
                .arg("-d")
                .arg(&out)
                .arg(source)
                .arg(root.join("parity/play/LocalClient.java"));
            for entry in fs::read_dir(root.join("parity/plugins/host"))? {
                let file = entry?.path();
                if file.extension().is_some_and(|ext| ext == "java") {
                    javac.arg(file);
                }
            }
            if !javac.status()?.success() {
                return Err(io::Error::other("host compilation failed"));
            }
            let agent = fs::read_to_string(host.join("agent.txt"))?;
            let agent = host.join("lib").join(agent.trim());
            if !Command::new("java")
                .current_dir(&out)
                .arg("--enable-native-access=ALL-UNNAMED")
                .arg(format!("-javaagent:{}", agent.display()))
                .arg("-cp")
                .arg(cp)
                .arg("MenuSmoke")
                .status()?
                .success()
            {
                return Err(io::Error::other("menu probe failed"));
            }
            Ok(())
        })();
        fs::remove_dir_all(&out)?;
        result
    }

    const PROBE: &str = r#"
import static org.mockito.Mockito.*;
import org.bukkit.event.inventory.*;
import org.bukkit.entity.Player;
import org.bukkit.GameMode;
import org.bukkit.inventory.*;
import org.bukkit.craftbukkit.inventory.CraftInventoryCustom;
import java.io.*;
import java.lang.foreign.MemorySegment;
import net.minecraft.server.Bootstrap;
class MenuSmoke {
    static byte[] snapshot(int window, String kind, int size) throws Exception {
        var out = new ByteArrayOutputStream();
        var data = new DataOutputStream(out);
        data.writeInt(-1 - window);
        data.writeByte(window);
        data.writeByte(0);
        data.writeUTF(kind);
        data.writeUTF("Test");
        data.writeByte(size);
        data.write(new byte[size + 1]);
        return out.toByteArray();
    }
    static void check(boolean ok) { if (!ok) throw new AssertionError(); }
    static void eventMenuViews(PluginLauncher host, Player player,
                               io.papermc.paper.plugin.manager.PaperPluginManagerImpl manager) {
        var empty = net.minecraft.world.item.ItemStack.EMPTY;
        var stone = new net.minecraft.world.item.ItemStack(net.minecraft.world.item.Items.STONE, 2);
        var bottom = new net.minecraft.world.item.ItemStack[41];
        java.util.Arrays.fill(bottom, empty);
        bottom[9] = stone;
        var crafting = new EventMenu.State(
            new net.minecraft.world.item.ItemStack[]{empty, empty, stone, empty, empty}, bottom, empty, 0);
        var bundleView = EventMenu.create(player, InventoryType.CRAFTING, 46, crafting);
        check(bundleView.getItem(2).getAmount() == 2 && bundleView.convertSlot(45) == 40);
        check(bundleView.getItem(9).getAmount() == 2 && bundleView.getInventory(9) == bundleView.getBottomInventory());
        bundleView.setItem(3, ItemStack.of(org.bukkit.Material.STONE));
        bundleView.getBottomInventory().setItemInOffHand(ItemStack.of(org.bukkit.Material.STONE));
        bundleView.setCursor(ItemStack.of(org.bukkit.Material.STONE));
        var edits = bundleView.edits("allow");
        check(edits.contains(" 3=") && edits.contains(" 140=") && edits.contains(" -1="));

        var block = mock(org.bukkit.block.Block.class);
        when(block.getLocation()).thenReturn(new org.bukkit.Location(null, 1, 2, 3));
        var anvilState = new EventMenu.State(new net.minecraft.world.item.ItemStack[]{empty, stone, empty},
            bottom, empty, 0);
        var anvil = RepairEvents.create(player, block, anvilState, "repair", 2, -1, 40, false);
        check(anvil.getItem(3).getAmount() == 2 && anvil.getTopInventory().getSecondItem().getAmount() == 2);
        check(anvil.getTopInventory().getLocation().getBlockY() == 2);
        anvil.setRepairItemCountCost(1);
        anvil.getTopInventory().setRepairCost(7);
        anvil.setMaximumRepairCost(80);
        anvil.bypassEnchantmentLevelRestriction(true);
        check(anvil.getTopInventory().getRepairCostAmount() == 1 && anvil.getRepairCost() == 7
            && anvil.getTopInventory().getMaximumRepairCost() == 80 && anvil.bypassesEnchantmentLevelRestriction());

        var trader = mock(org.bukkit.entity.AbstractVillager.class);
        when(trader.getTrader()).thenReturn(player);
        var tradeEvent = new java.util.concurrent.atomic.AtomicBoolean();
        doAnswer(call -> {
            var event = (TradeSelectEvent) call.getArgument(0);
            var view = (org.bukkit.inventory.view.MerchantView) event.getView();
            check(view.getMerchant() == trader && view.getTopInventory().getHolder() == trader);
            check(view.getTopInventory().getSelectedRecipeIndex() == 0);
            check(view.getTopInventory().getSelectedRecipe() == TradeSelection.recipe(trader, "getRecipe", new Object[]{0}));
            check((int) TradeSelection.recipe(trader, "getRecipeCount", null) == 2);
            var other = (MerchantRecipe) TradeSelection.recipe(trader, "getRecipe", new Object[]{1});
            other.setUses(1);
            view.setItem(1, ItemStack.of(org.bukkit.Material.STONE));
            view.updateRecipes();
            event.setCancelled(true);
            tradeEvent.set(true);
            return null;
        }).when(manager).callEvent(any(TradeSelectEvent.class));
        var input = new net.minecraft.network.RegistryFriendlyByteBuf(io.netty.buffer.Unpooled.buffer(),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            input.writeInt(1).writeInt(0).writeInt(0).writeByte(2);
            var codec = net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC;
            for (int i = 0; i < 2; i++) {
                input.writeInt(0).writeInt(10).writeInt(1).writeInt(0).writeInt(0).writeFloat(0).writeByte(1);
                codec.encode(input, stone);
                codec.encode(input, empty);
                codec.encode(input, new net.minecraft.world.item.ItemStack(net.minecraft.world.item.Items.STICK));
            }
            for (var stack : anvilState.top()) codec.encode(input, stack);
            for (var stack : bottom) codec.encode(input, stack);
            codec.encode(input, empty);
            input.writeByte(0);
            var reply = TradeSelection.call(host, player, trader, input);
            check(tradeEvent.get() && reply.startsWith("trade 4") && reply.contains(" 1=") && reply.contains("|"));
        } finally {
            input.release();
        }
    }
    static void nativeChestAndWorkstation(PluginMenus menus, RustApiBridge api, Player player) throws Exception {
        var world = mock(org.bukkit.World.class);
        var block = mock(org.bukkit.block.Block.class);
        var holder = mock(org.bukkit.block.Chest.class);
        var at = new org.bukkit.Location(world, 4, 60, 8);
        when(player.getWorld()).thenReturn(world);
        when(player.getLocation()).thenReturn(at);
        when(world.getBlockAt(any(org.bukkit.Location.class))).thenReturn(block);
        when(block.getState()).thenReturn(holder);
        when(block.getState(false)).thenReturn(holder);
        when(api.menuSnapshot(42, true)).thenReturn(snapshot(7, "CHEST", 27));
        when(api.menuSnapshot(42, false)).thenReturn(snapshot(7, "CHEST", 27));
        check(menus.openNative(player, at, false)[0] == 1);
        var chest = player.getOpenInventory().getTopInventory();
        check(chest.getHolder() == holder && chest.getHolder(false) == holder);
        check(chest.getLocation().equals(at));
        when(api.setMenuSlots(eq(42), eq(-8), any())).thenAnswer(call -> {
            byte[] payload = call.getArgument(2);
            check(payload[0] == 1 && payload[1] == 5);
            return 1;
        });
        chest.setItem(5, ItemStack.of(org.bukkit.Material.DIAMOND));
        verify(api).setMenuSlots(eq(42), eq(-8), any());

        when(api.menuSnapshot(42, false)).thenReturn(snapshot(0, "CRAFTING", 5));
        when(block.getType()).thenReturn(org.bukkit.Material.STONE);
        check(player.openWorkbench(at, false) == null);
        when(api.openMenu(eq(42), eq(0), eq(-1), eq(1), any(), any())).thenAnswer(call -> {
            var position = java.nio.ByteBuffer.wrap(call.<byte[]>getArgument(4));
            check(position.getInt() == 4 && position.getInt() == 60 && position.getInt() == 8);
            return 9;
        });
        var workbench = player.openWorkbench(at, true);
        check(workbench != null && workbench.getType() == InventoryType.WORKBENCH);
        when(api.menuSnapshot(42, true)).thenReturn(snapshot(8, "WORKBENCH", 10));
        check(menus.openNative(player, at, true)[0] == 1);
        when(api.menuSnapshot(42, false)).thenReturn(snapshot(8, "WORKBENCH", 10));
        menus.dispatch(player, 3008, java.nio.ByteBuffer.allocate(4).putInt(-9).array(), 4);
        check(player.getOpenInventory() == workbench && workbench.getTopInventory().getLocation().equals(at));
        when(api.closeMenu(42, -9)).thenReturn(1);
        workbench.close();
        verify(api).closeMenu(42, -9);
    }

    static void spawnerSnapshotUpdate() throws Throwable {
        var world = mock(org.bukkit.World.class);
        var block = mock(org.bukkit.block.Block.class);
        var level = mock(RustWorld.class);
        var location = new org.bukkit.Location(world, 4, 60, 8);
        when(block.getWorld()).thenReturn(world);
        when(block.getLocation()).thenReturn(location);
        when(block.getType()).thenReturn(org.bukkit.Material.SPAWNER);
        var liveLevels = RustWorld.class.getDeclaredField("LIVE_LEVELS");
        liveLevels.setAccessible(true);
        @SuppressWarnings("unchecked")
        var levels = (java.util.Map<org.bukkit.World, java.lang.ref.WeakReference<RustWorld>>) liveLevels.get(null);
        levels.put(world, new java.lang.ref.WeakReference<>(level));
        try {
            var store = new java.util.concurrent.atomic.AtomicReference<>(new net.minecraft.nbt.CompoundTag());
            when(level.writeTileSnapshot(any(), anyInt(), eq(false), eq(false), any())).thenAnswer(call -> {
                store.set(call.<net.minecraft.nbt.CompoundTag>getArgument(4).copy());
                return true;
            });
            var states = new BlockTileStates();
            var vanilla = net.minecraft.world.level.block.Blocks.SPAWNER.defaultBlockState();
            var snapshot = (org.bukkit.block.CreatureSpawner) states.create(block, vanilla, true, true,
                null, null, null, () -> store.get().copy(), ignored -> {});
            snapshot.setSpawnedType(org.bukkit.entity.EntityType.COW);
            check(store.get().isEmpty());
            check(snapshot.update(false, false));
            var reread = (org.bukkit.block.CreatureSpawner) states.create(block, vanilla, true, true,
                null, null, null, () -> store.get().copy(), ignored -> {});
            check(reread.getSpawnedType() == org.bukkit.entity.EntityType.COW);
        } finally {
            levels.remove(world);
        }
    }

    static void run() throws Throwable {
        var constructor = PluginProbe.class.getDeclaredConstructor();
        constructor.setAccessible(true);
        var probe = constructor.newInstance();
        var setup = PluginProbe.class.getDeclaredMethod("setupManager");
        setup.setAccessible(true);
        setup.invoke(probe);
        var host = mock(PluginLauncher.class);
        var api = mock(RustApiBridge.class);
        var manager = mock(io.papermc.paper.plugin.manager.PaperPluginManagerImpl.class);
        for (var name : new String[]{"manager", "api"}) {
            var field = LiveHost.class.getDeclaredField(name);
            field.setAccessible(true);
            field.set(host, name.equals("api") ? api : manager);
        }
        var p = mock(Player.class);
        when(p.getEntityId()).thenReturn(42);
        when(p.getGameMode()).thenReturn(GameMode.SURVIVAL);
        var inv = mock(PlayerInventory.class);
        when(p.getInventory()).thenReturn(inv);
        when(host.ownsEntity(p)).thenReturn(true);
        var menus = new PluginMenus(host, MemorySegment.NULL);
        menus.attach(p);
        var observed = new java.util.ArrayList<InventoryInteractEvent>();
        var veto = new java.util.concurrent.atomic.AtomicBoolean(true);
        doAnswer(c -> {
            InventoryInteractEvent e = c.getArgument(0);
            observed.add(e);
            check(e.getView() == p.getOpenInventory());
            if (veto.get()) e.setCancelled(true);
            else if (e instanceof InventoryDragEvent drag) drag.setCursor(null);
            else if (e instanceof InventoryCreativeEvent creative) creative.setCursor(ItemStack.empty());
            return null;
        }).when(manager).callEvent(any(InventoryInteractEvent.class));
        eventMenuViews(host, p, manager);
        nativeChestAndWorkstation(menus, api, p);
        spawnerSnapshotUpdate();
        when(api.menuSnapshot(42, false)).thenReturn(snapshot(7, "CHEST", 9));
        for (int slot : new int[]{0, -999}) {
            var data = java.nio.ByteBuffer.allocate(16).putLong(7).putInt(slot).array();
            check(java.util.Arrays.equals(menus.dispatch(p, 3005, data, data.length), new byte[]{0}));
            var click = (InventoryClickEvent)observed.removeFirst();
            check(click.getRawSlot() == slot && click.getView().getType() == InventoryType.CHEST);
            if (slot < 0) check(click.getSlotType() == InventoryType.SlotType.OUTSIDE);
        }
        when(api.menuSnapshot(42, false)).thenReturn(snapshot(0, "CRAFTING", 5));
        // Two stone stacks of two, with one remaining on the cursor.
        var drag = new byte[]{0, 0, 0, 0, 0, 5, 1, 0, 0, 1, 1, 0, 0, 2, 9, 2, 1, 0, 0, 45, 2, 1, 0, 0};
        check(java.util.Arrays.equals(menus.dispatch(p, 3006, drag, drag.length), new byte[]{0}));
        var dragEvent = (InventoryDragEvent)observed.removeFirst();
        check(dragEvent.getRawSlots().equals(java.util.Set.of(9, 45)));
        check(dragEvent.getOldCursor().getAmount() == 5 && dragEvent.getCursor().getAmount() == 1);
        check(dragEvent.getNewItems().get(45).getAmount() == 2);
        when(p.getGameMode()).thenReturn(GameMode.CREATIVE);
        var creative = new byte[]{0, 0, 0, 5, 0, 1, 1, 0, 0};
        check(java.util.Arrays.equals(menus.dispatch(p, 3007, creative, creative.length), new byte[]{0}));
        check(((InventoryCreativeEvent)observed.removeFirst()).getSlotType() == InventoryType.SlotType.ARMOR);
        veto.set(false);
        for (int action : new int[]{3006, 3007}) {
            var data = action == 3006 ? drag : creative;
            check(java.util.Arrays.equals(menus.dispatch(p, action, data, data.length), new byte[]{1, 1, 0}));
        }
        record Case(InventoryType type, int kind, int size, int slots) {}
        var cases = java.util.List.of(
            new Case(InventoryType.BARREL, 0, 27, 63),
            new Case(InventoryType.ENDER_CHEST, 0, 27, 63),
            new Case(InventoryType.HOPPER, 1, 5, 41),
            new Case(InventoryType.DISPENSER, 2, 9, 45),
            new Case(InventoryType.DROPPER, 2, 9, 45),
            new Case(InventoryType.FURNACE, 3, 3, 39),
            new Case(InventoryType.BLAST_FURNACE, 4, 3, 39),
            new Case(InventoryType.SMOKER, 5, 3, 39),
            new Case(InventoryType.WORKBENCH, 6, 10, 46),
            new Case(InventoryType.BREWING, 7, 5, 41),
            new Case(InventoryType.ENCHANTING, 8, 2, 38),
            new Case(InventoryType.ANVIL, 9, 3, 39),
            new Case(InventoryType.GRINDSTONE, 10, 3, 39),
            new Case(InventoryType.LOOM, 11, 4, 40),
            new Case(InventoryType.STONECUTTER, 12, 2, 38),
            new Case(InventoryType.CARTOGRAPHY, 13, 3, 39),
            new Case(InventoryType.SMITHING, 14, 4, 40),
            new Case(InventoryType.SMITHING_NEW, 14, 4, 40),
            new Case(InventoryType.BEACON, 15, 1, 37),
            new Case(InventoryType.MERCHANT, 16, 3, 39),
            new Case(InventoryType.LECTERN, 17, 1, 1),
            new Case(InventoryType.SHULKER_BOX, 18, 27, 63),
            new Case(InventoryType.CRAFTER, 19, 9, 46),
            new Case(InventoryType.PLAYER, 20, 36, 72)
        );
        when(api.openMenu(eq(42), anyInt(), anyInt(), anyInt(), any(), any())).thenAnswer(call -> {
            check(cases.stream().anyMatch(c -> c.kind() == (int) call.getArgument(2)
                && c.size() == (int) call.getArgument(3)));
            return 1;
        });
        when(api.closeMenu(eq(42), intThat(token -> token > 0))).thenReturn(1);
        for (var c : cases) {
            var inventory = new CraftInventoryCustom(null, c.type());
            check(PluginMenus.layout(inventory).kind() == c.kind());
            var view = p.openInventory(inventory);
            check(view.getType() == c.type() && view.getMenuType() == c.type().getMenuType());
            check(view.countSlots() == c.slots());
        }
        for (var type : new InventoryType[]{InventoryType.CRAFTING, InventoryType.CREATIVE, InventoryType.COMPOSTER}) {
            try {
                PluginMenus.layout(new CraftInventoryCustom(null, type));
                throw new AssertionError(type);
            } catch (IllegalArgumentException expected) {}
        }
        var malformed = mock(Inventory.class);
        when(malformed.getType()).thenReturn(InventoryType.FURNACE);
        when(malformed.getSize()).thenReturn(5);
        try {
            PluginMenus.layout(malformed);
            throw new AssertionError("Invalid furnace size accepted");
        } catch (IllegalArgumentException expected) {}
        Bootstrap.realStdoutPrintln("PASS native holder, slot edit, workstation request, tile update, and inventory layouts");
    }
    public static void main(String[] args) throws Exception {
        CraftAliases.install();
        net.minecraft.SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try {
            run();
        } catch (Throwable error) {
            error.printStackTrace(new PrintStream(new FileOutputStream(FileDescriptor.err)));
            System.exit(1);
        }
        System.exit(0);
    }
}
"#;
}
