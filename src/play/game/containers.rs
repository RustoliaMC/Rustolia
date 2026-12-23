//! Container state lives on the player's connection. The owner publishes
//! shared container contents in the same immutable snapshot as the containing block.
use super::*;
use crate::chunk::{ChunkData, StorageGrid};
use crate::menu::{self, Click, Inventory, Menu};
use crate::play::events::{ContainerChanges, EnchantChange, LockCheck};
use crate::protocol::sound;
mod beacon;
mod boat;
mod crafter;
mod ender;
mod horse;
mod lectern;
mod merchant;
mod plugin;
pub(super) use roster::EnderChest;

// These values are shared with InventoryExtraEvents, independent of Bukkit ordinals.
#[derive(Clone, Copy, PartialEq)]
enum CloseReason {
    Player = 1,
    Plugin = 2,
    Unloaded = 3,
    Replaced = 4,
    Death = 5,
    CantUse = 6,
}

fn native_token() -> i32 {
    use std::sync::atomic::AtomicI32;
    static NEXT: AtomicI32 = AtomicI32::new(-1);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |token| {
        Some(token.checked_sub(1).unwrap_or(-1))
    })
    .unwrap()
}

impl PlayerEntities {
    pub(crate) fn reserve_menu_token() -> i32 {
        native_token()
    }
}

struct SharedMenu {
    barrel: Option<world::BarrelViewer>,
    timers: Option<[i32; 4]>,
    pos: [i32; 3],
    snapshot: Arc<ChunkData>,
}

pub(super) struct Containers {
    pub(super) active: Menu,
    token: i32,
    requested_token: Option<(i32, bool)>,
    virtual_station: bool,
    kind: &'static str,
    event_title: Option<String>,
    title_override: Option<Vec<u8>>,
    event_menu: Option<([i32; 3], String)>,
    // InventoryMenu keeps its own state ID while a different container is
    // active. Its grid and cursor have already been returned on open.
    inventory_state: u16,
    // A creative assignment can repopulate the personal grid while
    // another window is open. Its input slots never alias that window.
    hidden_grid: Option<Box<Menu>>,
    equipment_before: Option<Box<[Option<Item>; 5]>>,
    shared: Option<SharedMenu>,
    boat: Option<boat::Screen>,
    horse: Option<horse::Screen>,
    lid: Option<world::LidViewer>,
    double: Option<world::DoubleChest>,
    ender: Option<ender::Screen>,
    lectern: Option<lectern::Screen>,
    /// Private station inputs and previews belong to the active menu.
    station: Option<[i32; 3]>,
    plugin: Option<plugin::Screen>,
    last_station_sound: i64,
    close_overflow: Vec<Item>,
    creative_drop_until: i64,
    next_id: u8,
}

impl Containers {
    fn forced_open(&self) -> bool {
        self.requested_token.is_some_and(|(_, force)| force)
    }

    // TickThrottler(20, 1480) decays one point per server tick.
    pub(super) fn allow_creative_drop(&mut self, tick: i64) -> bool {
        if self.creative_drop_until.saturating_sub(tick) >= 1480 {
            return false;
        }
        self.creative_drop_until = self.creative_drop_until.max(tick).saturating_add(20);
        true
    }

    pub(super) fn token(&self) -> i32 {
        self.token
    }

    pub(super) fn publish(&self, slot: &roster::Slot, inventory: &Inventory) {
        let title = self
            .event_menu
            .as_ref()
            .map_or("", |(_, title)| title.as_str());
        let kind = if self.active.is_lectern() {
            "LECTERN"
        } else if self.active.is_beacon() {
            "BEACON"
        } else if self.active.is_crafter() {
            "CRAFTER"
        } else if self.active.trader().is_some() {
            "MERCHANT"
        } else if self.active.is_hopper() {
            "HOPPER"
        } else {
            self.kind
        };
        slot.refresh_menu(|view| view.update(self.token, &self.active, kind, title, inventory));
    }

    pub(super) fn cursor(&self) -> Option<&Item> {
        self.active.cursor()
    }

    fn return_to_inventory(&mut self) {
        if self.active.id() == 0 {
            self.inventory_state = self.active.state_id();
        }
        self.active = match self.hidden_grid.take() {
            Some(mut grid) => {
                grid.resume_inventory_at(self.inventory_state);
                *grid
            }
            None => Menu::inventory_at(self.inventory_state),
        };
        self.title_override = None;
        self.token = native_token();
        self.virtual_station = false;
        self.kind = "CRAFTING";
    }

    pub(super) fn personal_input(&self, index: usize) -> Option<Item> {
        let menu = if self.active.id() == 0 {
            &self.active
        } else {
            self.hidden_grid.as_deref()?
        };
        menu.crafting()[index].clone()
    }

    pub(super) fn edit_personal<T>(
        &mut self,
        edit: impl FnOnce(&mut Menu) -> io::Result<T>,
    ) -> io::Result<T> {
        if self.active.id() == 0 {
            return edit(&mut self.active);
        }
        let grid = self
            .hidden_grid
            .get_or_insert_with(|| Box::new(Menu::inventory()));
        grid.resume_inventory_at(self.inventory_state);
        let result = edit(grid);
        self.inventory_state = grid.state_id();
        result
    }

    pub(super) fn hidden_preview(
        &mut self,
        inventory: &Inventory,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<u8>> {
        debug_assert_ne!(self.active.id(), 0);
        self.edit_personal(|menu| menu.slot_sync(0, inventory, registry))
    }

    /// Keep the last visible equipment until the next container poll. A
    /// second command may change a slot back before it is broadcast.
    pub(super) fn queue_equipment(&mut self, before: &Inventory, after: &Inventory) {
        if self.active.id() != 0 && self.equipment_before.is_none() && before[36..] != after[36..] {
            self.equipment_before = Some(Box::new(std::array::from_fn(|i| before[36 + i].clone())));
        }
    }

    fn broadcast_equipment(
        &mut self,
        inventory: &Inventory,
        registry: &RegistrySnapshot,
        mut send: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let Some(before) = self.equipment_before.take() else {
            return Ok(());
        };
        debug_assert_ne!(self.active.id(), 0);
        // InventoryMenu.broadcastNonContainerSlotChanges visits equipment
        // head-first and the shield slot last, independently of active IDs.
        let mut menu = Menu::inventory_at(self.inventory_state);
        for slot in [5, 6, 7, 8, 45] {
            let index = menu.player_index(slot).expect("equipment slot");
            if before[index - 36] != inventory[index] {
                send(&menu.slot_sync(slot, inventory, registry)?)?;
            }
        }
        self.inventory_state = menu.state_id();
        Ok(())
    }
}

impl Default for Containers {
    fn default() -> Self {
        Self {
            active: Menu::inventory(),
            token: native_token(),
            requested_token: None,
            virtual_station: false,
            kind: "CRAFTING",
            event_title: None,
            title_override: None,
            event_menu: None,
            inventory_state: 0,
            hidden_grid: None,
            equipment_before: None,
            shared: None,
            boat: None,
            horse: None,
            lid: None,
            double: None,
            ender: None,
            lectern: None,
            station: None,
            plugin: None,
            last_station_sound: 0,
            close_overflow: Vec::new(),
            creative_drop_until: 0,
            next_id: 1,
        }
    }
}

fn settle(
    menu: Menu,
    inventory: Inventory,
    selected: usize,
    registry: &RegistrySnapshot,
    returned: impl FnMut(usize, &Item),
) -> io::Result<Option<Inventory>> {
    let (inventory, overflow) = settle_menu(menu, inventory, selected, registry, returned)?;
    Ok(overflow.is_empty().then_some(inventory))
}

fn settle_menu(
    mut menu: Menu,
    mut inventory: Inventory,
    selected: usize,
    registry: &RegistrySnapshot,
    returned: impl FnMut(usize, &Item),
) -> io::Result<(Inventory, Vec<Item>)> {
    menu.set_selected(selected)?;
    let overflow = menu.close_with_returns(&mut inventory, registry, returned)?;
    Ok((inventory, overflow))
}

// Ordinals of Bukkit ClickType and InventoryAction for result-slot clicks.
fn craft_click_codes(click: &Click, creative: bool) -> [i32; 2] {
    use menu::ContainerInput::*;
    match (click.input, click.button) {
        (Pickup, 0) => [0, 1],
        (Pickup, 1) => [2, 3],
        (QuickMove, 0) => [1, 13],
        (QuickMove, 1) => [3, 13],
        (Swap, 0..=8) => [7, 15],
        (Swap, 40) => [12, 15],
        (Clone, 2) => [6, if creative { 16 } else { 0 }],
        (Throw, 0) => [9, 12],
        (Throw, 1) => [10, 11],
        (PickupAll, _) => [8, 17],
        _ => [-1, -1],
    }
}

impl Session<'_> {
    pub(super) fn inventory_proposal(
        &self,
        action: ContainerAction,
        aux: [i32; 2],
        old: Option<Item>,
        cursor: Option<Item>,
        slots: Vec<(u8, Item)>,
    ) -> io::Result<Option<Option<Item>>> {
        let Some(handler) = self.world.container_events.clone() else {
            return Ok(Some(cursor));
        };
        let event = ContainerEvent {
            action,
            player: Some(self.slot.id),
            world: self.world.dimension(),
            pos: [0; 3],
            aux1: aux[0],
            aux2: aux[1],
            metadata: "",
        };
        let result = self.slot.on_owner(&self.world.live, move || {
            event.propose(&handler, old, cursor, slots)
        })?;
        Ok(result.filter(|stack| {
            stack
                .as_ref()
                .is_none_or(|item| menu::metadata(self.registry, item).is_ok())
        }))
    }

    fn workstation_event(
        &self,
        action: ContainerAction,
        pos: [i32; 3],
        aux: [i32; 2],
        metadata: String,
        inputs: &[Option<Item>],
        result: Option<Item>,
        cost: i32,
    ) -> io::Result<Option<(Option<Item>, i32)>> {
        let Some(handler) = self.world.container_events.clone() else {
            return Ok(Some((result, cost)));
        };
        let player = self.slot.id;
        let world = self.world.dimension();
        let mut machine = crate::furnace::MachineChange::new(cost, inputs);
        machine.total = inputs.len() as i32;
        machine.results.push(result);
        let changes = crate::play::events::ContainerChanges {
            machine,
            registry: self.world.registry.clone(),
            ..Default::default()
        };
        let reply = self.slot.on_owner(&self.world.live, move || {
            ContainerEvent {
                action, player: Some(player), world, pos,
                aux1: aux[0], aux2: aux[1], metadata: &metadata,
            }.dispatch(&handler, changes)
        })?;
        Ok(reply.and_then(|mut reply| {
            let result = reply.machine.results.pop()?;
            if let Some(item) = &result {
                menu::metadata(self.registry, item).ok()?;
            }
            Some((result, reply.machine.value))
        }))
    }

    fn craft_preparer(
        &self,
        pos: [i32; 3],
    ) -> impl Fn(&[Option<Item>], Option<String>, Option<&Item>) -> io::Result<Option<Item>> + '_ {
        move |grid, recipe, result| {
            let repair = recipe.as_deref() == Some("minecraft:repair_item");
            Ok(self.workstation_event(
                ContainerAction::PrepareCraft, pos, [i32::from(repair), 0],
                recipe.unwrap_or_default(), grid, result.cloned(), 0,
            )?.and_then(|(item, _)| item))
        }
    }

    fn prepare_station(&self, menu: &mut Menu, pos: [i32; 3]) -> io::Result<()> {
        if self.world.container_events.is_none() {
            return Ok(());
        }
        let action = if menu.is_anvil() {
            ContainerAction::PrepareAnvil
        } else if menu.is_grindstone() {
            ContainerAction::PrepareGrindstone
        } else if menu.is_smithing() {
            ContainerAction::PrepareSmithing
        } else if menu.is_stonecutter() || menu.is_loom() || menu.is_cartography() {
            ContainerAction::PrepareResult
        } else {
            return Ok(());
        };
        let (result, inputs) = menu.container().split_last().expect("station slots");
        let slot = inputs.len();
        let cost = menu.anvil_cost().unwrap_or_default();
        let name = if menu.is_anvil() { menu.anvil_use().name } else { None };
        let (edited, cost) = self.workstation_event(
            action, pos, [slot as i32, 0], name.unwrap_or_default(), inputs, result.clone(), cost,
        )?.unwrap_or((None, cost));
        menu.prepare_output(slot, edited);
        menu.prepare_anvil_cost(cost);
        Ok(())
    }

    fn furnace_experience(
        &self,
        pos: [i32; 3],
        mut item: Item,
        taken: u8,
        award: &mut crate::furnace::ResultAwards,
    ) -> io::Result<()> {
        if let (Some(handler), Some(registry)) = (
            self.world.container_events.clone(),
            self.world.registry.clone(),
        ) {
            let player = self.slot.id;
            let world = self.world.dimension();
            item.count = taken;
            let mut rolls = std::mem::take(&mut award.rolls);
            award.points = self.slot.on_owner(&self.world.live, move || {
                for xp in &mut rolls {
                    *xp = ContainerEvent::extraction_experience(
                        &handler, &registry, player, world, pos, &item, *xp,
                    );
                }
                rolls.retain(|xp| *xp > 0);
                rolls
            })?;
        }
        Ok(())
    }

    fn enchant_event(
        &self,
        action: ContainerAction,
        pos: [i32; 3],
        aux: i32,
        proposal: EnchantChange,
    ) -> io::Result<Option<EnchantChange>> {
        let (Some(handler), Some(registry)) = (
            self.world.container_events.clone(),
            self.world.registry.clone(),
        ) else {
            return Ok(Some(proposal));
        };
        let player = self.slot.id;
        let world = self.world.dimension();
        self.slot.on_owner(&self.world.live, move || {
            let preparing = action == ContainerAction::PrepareEnchant;
            let metadata = if preparing {
                proposal.item.id.clone()
            } else {
                proposal.offers[aux as usize].clue
                    .and_then(|clue| registry.name(crate::enchantments::REGISTRY, clue.id))
                    .unwrap_or_default()
                    .to_owned()
            };
            let event = ContainerEvent {
                action,
                player: Some(player),
                world,
                pos,
                aux1: if preparing { aux } else { proposal.cost },
                aux2: if preparing { 0 } else { aux },
                metadata: &metadata,
            };
            event.dispatch(&handler, ContainerChanges {
                enchant: Some(proposal),
                registry: Some(registry),
                ..Default::default()
            }).and_then(|reply| reply.enchant)
        })
    }

    fn prepare_enchanting(&self, active: &mut Menu, pos: [i32; 3], shelves: u8) -> io::Result<()> {
        if self.world.container_events.is_none() {
            return Ok(());
        }
        let (Some(item), Some(offers), Some(data)) = (
            active.container().first().and_then(Option::as_ref),
            active.enchanting_offers(),
            active.enchanting_data(),
        ) else {
            return Ok(());
        };
        let proposal = EnchantChange {
            item: item.clone(),
            lapis: active.container()[1].clone(),
            seed: data[3],
            offers: offers.clone(),
            cost: 0,
            enchantments: Vec::new(),
        };
        if let Some(reply) = self.enchant_event(ContainerAction::PrepareEnchant, pos, i32::from(shelves), proposal)? {
            active.edit_enchanting_offers(reply.offers, self.registry)?;
        } else {
            active.clear_enchanting_offers();
        }
        Ok(())
    }

    fn container_event(
        &self,
        action: ContainerAction,
        pos: [i32; 3],
        aux: [i32; 2],
        metadata: &str,
    ) -> io::Result<bool> {
        let Some(handler) = self.world.container_events.clone() else {
            return Ok(true);
        };
        let player = self.slot.id;
        let world = self.world.dimension();
        let metadata = metadata.to_owned();
        self.slot.on_owner(&self.world.live, move || {
            handler(ContainerEvent {
                action,
                player: Some(player),
                world,
                pos,
                aux1: aux[0],
                aux2: aux[1],
                metadata: &metadata,
            })
        })
    }
}

fn locked_message(grid: StorageGrid, label: Option<&str>) -> io::Result<Vec<u8>> {
    use crate::nbt::{Compound, Tag};
    let mut name = Compound::new();
    if let Some(label) = label {
        name.insert("text", Tag::String(label.into()));
    } else {
        let key = if grid.is_barrel() {
            "container.barrel"
        } else if grid.is_shulker() {
            "container.shulkerBox"
        } else if grid == StorageGrid::DISPENSER {
            "container.dispenser"
        } else if grid == StorageGrid::DROPPER {
            "container.dropper"
        } else if grid == StorageGrid::PLUGIN_HOPPER {
            "container.hopper"
        } else {
            "container.chest"
        };
        name.insert("translate", Tag::String(key.into()));
    }
    let mut message = Compound::new();
    message.insert("translate", Tag::String("container.isLocked".into()));
    message.insert("with", Tag::List(vec![Tag::Compound(name)]));
    crate::nbt::write_network(&Tag::Compound(message)).map_err(io::Error::other)
}

impl Player {
    /// ServerPlayerGameMode.useItem broadcasts through InventoryMenu even
    /// while another screen is active. Sword blocking can temporarily add
    /// its client-only component without changing the inventory stack.
    pub(super) fn sync_inventory_hand(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        active: bool,
    ) -> io::Result<()> {
        let menu_slot = match slot {
            0..=8 => 36 + slot,
            40 => 45,
            _ => return Err(invalid("invalid inventory hand")),
        };
        self.sync_inventory_slot(session, menu_slot, active.then_some(slot))
    }

    pub(super) fn sync_inventory_slot(
        &mut self,
        session: &mut Session<'_>,
        menu_slot: usize,
        blocking: Option<usize>,
    ) -> io::Result<()> {
        let packet = self.menus.edit_personal(|menu| {
            menu.slot_sync_blocking(menu_slot, &self.inventory, session.registry, blocking)
        })?;
        session.conn.send(menu::SET_SLOT, &packet)
    }

    /// InventoryMenu.forceHeldSlot resends the menu slot with a new state
    /// ID. The default for other open menus is a full synchronization.
    pub(super) fn force_held_slot(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
    ) -> io::Result<()> {
        if self.menus.active.id() != 0 {
            return self.sync_contents(session);
        }
        let menu_slot = if slot == 40 { 45 } else { 36 + slot };
        let blocking = self.blocking_sword();
        let packet = self.menus.active.slot_sync_blocking(
            menu_slot,
            &self.inventory,
            session.registry,
            blocking,
        )?;
        session.conn.send(menu::SET_SLOT, &packet)
    }

    pub(super) fn sync_contents(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let blocking = self.blocking_sword();
        let packet =
            self.menus
                .active
                .full_sync_blocking(&self.inventory, session.registry, blocking)?;
        session.conn.send(menu::SET_CONTENT, &packet)?;
        if session.player_details {
            self.menus.publish(session.slot, &self.inventory);
        }
        if let Some(screen) = &self.menus.lectern {
            self.sync_lectern_data(session, screen.page)?;
        } else if self.menus.boat.is_some() || self.menus.horse.is_some() {
            self.sync_inventory_hand(session, 40, self.blocking_sword() == Some(40))?;
        }
        Ok(())
    }

    pub(super) fn close_for_transfer(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if self.menus.active.id() != 0 {
            self.close_screen_for(session, CloseReason::Unloaded)?;
        }
        Ok(())
    }

    // A connection can own both an external window and creative grid
    // inputs. Only a normal return to inventory leaves those inputs live.
    fn settle_windows(
        &self,
        active: Menu,
        include_grid: bool,
        registry: &RegistrySnapshot,
        mut returned: impl FnMut(usize, &Item),
    ) -> io::Result<(Inventory, Vec<Item>)> {
        let (mut inventory, mut overflow) = settle_menu(
            active,
            self.inventory.clone(),
            self.selected,
            registry,
            &mut returned,
        )?;
        if include_grid && let Some(grid) = self.menus.hidden_grid.as_deref() {
            let (next, extra) =
                settle_menu(grid.clone(), inventory, self.selected, registry, returned)?;
            inventory = next;
            overflow.extend(extra);
        }
        Ok((inventory, overflow))
    }

    /// Save carried items and the transient station inputs as they would be
    /// returned on close. Do not disturb the open menu on periodic saves.
    pub(super) fn settled_inventory(&self, registry: &RegistrySnapshot) -> io::Result<Inventory> {
        // Overflow stays in the live menu until close or disconnect.
        self.settle_windows(self.menus.active.clone(), true, registry, |_, _| {})
            .map(|(inventory, _)| inventory)
    }

    fn closing_inventory(
        &self,
        registry: &RegistrySnapshot,
        returned: impl FnMut(usize, &Item),
    ) -> io::Result<Inventory> {
        let (inventory, overflow) =
            self.settle_windows(self.menus.active.clone(), true, registry, returned)?;
        overflow
            .is_empty()
            .then_some(inventory)
            .ok_or_else(|| invalid("no room for transient inventory"))
    }

    /// Death must also dispose of overflow when all regular slots are full.
    pub(super) fn death_inventory(
        &self,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Inventory, Vec<Item>)> {
        let (inventory, mut drops) =
            self.settle_windows(self.menus.active.clone(), true, registry, |_, _| {})?;
        drops.extend(self.menus.close_overflow.iter().cloned());
        Ok((inventory, drops))
    }

    pub(super) fn has_transient_items(&self) -> bool {
        !self.menus.close_overflow.is_empty()
            || self
                .menus
                .hidden_grid
                .as_deref()
                .is_some_and(|grid| grid.crafting().iter().any(Option::is_some))
            || self.menus.active.cursor().is_some()
            || self.menus.active.crafting().iter().any(Option::is_some)
            || (self.menus.station.is_some()
                && self.menus.active.container().iter().any(Option::is_some))
    }

    pub(super) fn release_openers(&mut self, session: &Session<'_>) -> io::Result<()> {
        self.notify_plugin_menu_closed(session, plugin::DEATH)?;
        self.notify_container_closed(
            session,
            if self.dead() {
                CloseReason::Death
            } else {
                CloseReason::CantUse
            },
        );
        self.release_menu_viewers(session)?;
        // Disconnect saves can only store personal slots. Normal death
        // already includes the transient stacks in its resolved drops.
        let external = self.menus.active.id() != 0;
        if !self.dead() && (external || self.has_transient_items()) {
            let (inventory, drops) = self.death_inventory(session.registry)?;
            let overflow = !drops.is_empty();
            if overflow {
                self.throw_items(session, drops)?;
            }
            if external || overflow {
                self.inventory = inventory;
                self.menus.close_overflow.clear();
                self.menus.hidden_grid = None;
                self.menus.return_to_inventory();
                if session.player_details {
                    self.menus.publish(session.slot, &self.inventory);
                }
            }
        }
        Ok(())
    }

    fn release_menu_viewers(&mut self, session: &Session<'_>) -> io::Result<()> {
        self.menus.lid = None;
        if let Some(boat) = self.menus.boat.take() {
            session.world.chest_vehicle_event(
                &session.view,
                session.slot.id,
                boat.id,
                boat.uuid,
                false,
            )?;
        }
        if let Some(shared) = &mut self.menus.shared
            && let Some(viewer) = shared.barrel.take()
        {
            session
                .world
                .release_barrel(&session.view, viewer, shared.snapshot.pos())?;
        }
        Ok(())
    }

    fn prepare_inventory_open(
        &mut self,
        session: &mut Session<'_>,
        menu: &Menu,
        pos: [i32; 3],
        title: &str,
        kind: &'static str,
    ) -> io::Result<bool> {
        let replacing = self.menus.active.id() != 0;
        if replacing {
            self.close_screen_for(session, CloseReason::Replaced)?;
        }
        let id = menu.id();
        let token = self.menus.requested_token.take().map_or_else(native_token, |(token, _)| token);
        if session.player_details {
            let mut opening = roster::MenuSnapshot::default();
            opening.update(token, menu, kind, title, &self.inventory);
            session.slot.opening_menu(Some(opening));
        }
        let decision = (|| -> io::Result<_> {
            if session.controls.is_some()
                && session
                    .control(PlayerControl::InventoryOpen {
                        id: u64::from(id),
                        title: title.to_owned(),
                    })?
                    .cancelled
            {
                return Ok(None);
            }
            let Some(handler) = session.world.container_events.clone() else {
                return Ok(Some(None));
            };
            let player = session.slot.id;
            let world = session.world.dimension();
            let title = title.to_owned();
            session.slot.on_owner(&session.world.live, move || {
                ContainerEvent {
                    action: ContainerAction::Open,
                    player: Some(player),
                    world,
                    pos,
                    aux1: i32::from(id),
                    aux2: 0,
                    metadata: &title,
                }
                .dispatch(&handler, Default::default())
                .map(|reply| reply.title)
            })
        })();
        if session.player_details {
            session.slot.opening_menu(None);
        }
        let Some(override_title) = decision? else {
            return Ok(false);
        };
        // Keep the personal crafting grid and cursor intact on veto.
        if !replacing {
            self.close_screen_for(session, CloseReason::Replaced)?;
        }
        self.menus.title_override = override_title;
        self.menus.event_title = session.controls.is_some().then(|| title.to_owned());
        self.menus.event_menu = Some((pos, title.to_owned()));
        self.menus.token = token;
        self.menus.kind = kind;
        self.menus.next_id = 1 + id % 100;
        Ok(true)
    }

    fn opening_packet(&mut self, mut packet: Vec<u8>) -> io::Result<Vec<u8>> {
        if let Some(title) = self.menus.title_override.take() {
            // Preserve both VarInts, especially specialized dispenser/dropper IDs.
            let mut text = packet.as_slice();
            crate::protocol::varint(&mut text, 5)?;
            crate::protocol::varint(&mut text, 5)?;
            packet.truncate(packet.len() - text.len());
            packet.extend(title);
        }
        Ok(packet)
    }

    fn send_open_screen(&mut self, session: &mut Session<'_>, packet: Vec<u8>) -> io::Result<()> {
        session
            .conn
            .send(menu::OPEN_SCREEN, &self.opening_packet(packet)?)
    }

    fn notify_container_closed(&mut self, session: &Session<'_>, reason: CloseReason) {
        let id = self.menus.active.id();
        if let Some((pos, title)) = self.menus.event_menu.take()
            && id != 0
        {
            if !session.slot.begin_menu_close(self.menus.token) {
                // The synchronous close listener may still be using the
                // backing inventory. Retire it only after that owner task.
                let _ = session.slot.on_owner(&session.world.live, || ());
                return;
            }
            let _ = session.container_event(
                ContainerAction::Close,
                pos,
                [i32::from(id), reason as i32],
                &title,
            );
        }
    }

    fn close_screen(&mut self, session: &mut Session<'_>, server: bool) -> io::Result<()> {
        self.close_screen_for(
            session,
            if server {
                CloseReason::CantUse
            } else {
                CloseReason::Player
            },
        )
    }

    fn close_screen_for(
        &mut self,
        session: &mut Session<'_>,
        reason: CloseReason,
    ) -> io::Result<()> {
        let server = reason != CloseReason::Player;
        // Inventory.placeItemBackInInventory sends one update per successful
        // insertion, cursor first and then the inputs in container order.
        // Collect the updates before changing the active menu.
        let mut updates = Vec::new();
        // BeaconMenu.removed returns the cursor but tosses a pending payment.
        // Periodic snapshots still return both to the saved inventory.
        let mut closing = self.menus.active.clone();
        let payment = closing.take_beacon_payment();
        let (inventory, mut overflow) = self.settle_windows(
            closing,
            reason == CloseReason::Replaced,
            session.registry,
            |index, item| updates.push((index, item.clone())),
        )?;
        overflow.extend(payment);
        self.notify_container_closed(session, reason);
        // Keep the shared custom-menu callback ABI. Java plugin closes
        // have already delivered the caller's exact reason synchronously.
        self.notify_plugin_menu_closed(
            session,
            if server {
                plugin::REPLACED
            } else {
                plugin::PLAYER
            },
        )?;
        self.broadcast_hidden_equipment(session)?;
        if server && self.menus.active.id() != 0 {
            session
                .conn
                .send(menu::CLOSE_SCREEN, &self.menus.active.close_packet())?;
        }
        self.release_menu_viewers(session)?;
        let id = self.menus.active.id();
        let title = self.menus.event_title.take();
        if reason == CloseReason::Replaced {
            self.menus.hidden_grid = None;
        }
        self.menus.return_to_inventory();
        let lectern = self.menus.lectern.take();
        self.menus.shared = None;
        self.menus.boat = None;
        self.menus.horse = None;
        self.menus.double = None;
        if self.menus.ender.take().is_some() {
            self.ender.close();
        }
        self.menus.station = None;
        self.inventory = inventory;
        if session.player_details {
            session.publish(self);
        }
        self.menus.close_overflow.extend(overflow);
        self.flush_close_overflow(session);
        if let Some(screen) = lectern {
            self.restore_lectern_inventory(session, screen)?;
        }
        if id != 0
            && let Some(title) = title
        {
            session.control(PlayerControl::InventoryClose {
                id: u64::from(id),
                title,
            })?;
        }
        for (index, item) in updates {
            self.send_slot_value(session.conn, session.registry, index, Some(&item))?;
        }
        Ok(())
    }

    fn flush_close_overflow(&mut self, session: &Session<'_>) {
        // A failed publication leaves the stacks with the player for retry.
        if !self.menus.close_overflow.is_empty()
            && self
                .throw_items(session, self.menus.close_overflow.clone())
                .is_ok()
        {
            self.menus.close_overflow.clear();
        }
    }

    pub(super) fn select_bundle(
        &mut self,
        session: &mut Session<'_>,
        slot: i32,
        index: i32,
    ) -> io::Result<()> {
        let menu = &self.menus.active;
        // CraftEventFactory omits the creative inventory's ambiguous slot
        // zero and deselection. The menu still processes those packets.
        if session.controls.is_some()
            && !(menu.id() == 0 && self.abilities.mode == GameMode::Creative)
            && index >= 0
            && let Ok(raw) = usize::try_from(slot)
            && let Some(Some(item)) = menu.slot(raw, &self.inventory)
            && item.is_bundle()
            && item.bundle_selection() != index
            && item
                .bundle_contents()
                .is_some_and(|entries| (index as usize) < entries.len())
        {
            let window = menu.id();
            let event = PlayerControl::BundleSelect {
                slot,
                kind: if menu.event_has_crafter_result() { "CRAFTER" } else { self.menus.kind },
                slots: menu.slot_count(),
                top: menu.event_top(&self.inventory),
                inventory: Box::new(self.inventory.clone()),
                cursor: menu.cursor().cloned(),
                selected: self.selected,
                previous: item.bundle_selection(),
                index,
            };
            let reply = self.life_event(session, event)?;
            if !reply.menu_edits.is_empty() {
                self.apply_bundle_menu_edits(session, reply.menu_edits)?;
                if self.menus.active.id() != window {
                    return Ok(());
                }
            }
        }
        self.menus
            .active
            .select_bundle(&mut self.inventory, slot, index);
        Ok(())
    }

    fn hidden_event_slots(&self, proposed: &Inventory) -> Vec<usize> {
        if self.menus.active.id() == 0 {
            return Vec::new();
        }
        (36..=40)
            .filter(|&slot| proposed[slot] != self.inventory[slot])
            .map(|slot| if slot == 40 { 45 } else { 44 - slot })
            .collect()
    }

    fn sync_hidden_event_slots(
        &mut self,
        session: &mut Session<'_>,
        slots: Vec<usize>,
    ) -> io::Result<()> {
        for slot in slots {
            let blocking = self.blocking_sword().filter(|&hand| slot == 45 && hand == 40);
            self.sync_inventory_slot(session, slot, blocking)?;
        }
        Ok(())
    }

    fn apply_event_title(&mut self, session: &mut Session<'_>, title: String) -> io::Result<()> {
        // The horse screen uses its own open packet and has no title field.
        if self.menus.active.id() == 0 || self.menus.horse.is_some() {
            return Ok(());
        }
        let packet = self.menus.active.event_title_packet(self.menus.kind, &title, session.registry)?;
        session.conn.send(menu::OPEN_SCREEN, &packet)?;
        if let Some((_, current)) = &mut self.menus.event_menu {
            *current = title;
        }
        Ok(())
    }

    fn apply_bundle_menu_edits(
        &mut self,
        session: &mut Session<'_>,
        mut edits: menu::EventMenuEdits,
    ) -> io::Result<()> {
        let title = edits.title.take();
        let mut active = self.menus.active.clone();
        let mut inventory = self.inventory.clone();
        let creative = self.abilities.mode == GameMode::Creative;
        if active.apply_event_edits(
            &mut inventory, edits, creative, session.world.recipes.as_deref(), session.registry,
        ).is_err() || settle(active.clone(), inventory.clone(), self.selected, session.registry, |_, _| {})?.is_none() {
            return Ok(());
        }
        if active.container() != self.menus.active.container() {
            if let Some(screen) = self.menus.horse
                && !self.write_horse(session, screen, &active)?
            {
                return self.poll_menu(session);
            }
            if let Some(boat) = &self.menus.boat
                && !session.world.write_boat_contents(
                    &session.view, session.slot, boat.id, self.mount_menu_reach(), boat.uuid,
                    self.menus.active.container().to_vec(), active.container().to_vec(),
                )?
            {
                return self.poll_menu(session);
            }
            if let Some(combined) = &self.menus.double {
                let Some(updated) = session.world.write_double_chest(
                    &session.view, combined, active.container().to_vec(),
                )? else {
                    return self.poll_menu(session);
                };
                self.menus.double = Some(updated);
            }
            if let Some(shared) = &mut self.menus.shared {
                let Some((updated, _)) = session.world.write_container(
                    &session.view, shared.pos, shared.snapshot.clone(), active.container().to_vec(), false,
                )? else {
                    return self.poll_menu(session);
                };
                shared.snapshot = updated;
            }
            if let Some(screen) = &mut self.menus.ender {
                let Some(revision) = self.ender.commit(screen.revision, active.container()) else {
                    return self.poll_menu(session);
                };
                screen.revision = revision;
            }
        }
        if self.menus.plugin.is_some() && !self.commit_plugin_click(session, &active)? {
            return self.poll_plugin_menu(session);
        }
        let personal = self.hidden_event_slots(&inventory);
        self.menus.queue_equipment(&self.inventory, &inventory);
        self.inventory = inventory;
        self.menus.active = active;
        if let Some(title) = title {
            self.apply_event_title(session, title)?;
        }
        self.sync_contents(session)?;
        self.sync_hidden_event_slots(session, personal)
    }

    pub(super) fn handle_close(
        &mut self,
        session: &mut Session<'_>,
        data: &[u8],
    ) -> io::Result<()> {
        if menu::decode_close(data)? == i32::from(self.menus.active.id()) {
            self.close_screen(session, false)?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn edit_station_input(
        &mut self,
        session: &mut Session<'_>,
        token: i32,
        slot: usize,
        item: Option<Item>,
    ) -> io::Result<()> {
        // Window IDs wrap. Only apply the edit to the original opening.
        if token != self.menus.token {
            return Ok(());
        }
        let mut menu = self.menus.active.clone();
        let creative = self.abilities.mode == GameMode::Creative;
        if !menu.replace_station_input(slot, item, creative, session.registry)? {
            return Ok(());
        }
        if let Some(pos) = self.menus.station {
            if menu.is_workbench() {
                let Some(book) = session.world.recipes.as_deref() else { return Ok(()) };
                menu.preview(book, session.registry)?;
                menu.prepare_grid(book, Some(&session.craft_preparer(pos)))?;
            } else {
                session.prepare_station(&mut menu, pos)?;
            }
        }
        let data = if menu.is_anvil() {
            Some(menu.anvil_cost_packet()?)
        } else if menu.is_smithing() {
            Some(menu.smithing_error_packet()?)
        } else if menu.is_stonecutter() {
            Some(menu.stonecutter_data_packet()?)
        } else if menu.is_loom() {
            Some(menu.loom_data_packet()?)
        } else {
            None
        };
        self.menus.active = menu;
        self.sync_contents(session)?;
        if let Some(data) = data {
            session.conn.send(menu::SET_DATA, &data)?;
        }
        self.update_offers(session, None)
    }

    pub(in crate::play::game) fn open_requested_menu(
        &mut self,
        session: &mut Session<'_>,
        token: i32,
        station: Option<([i32; 3], &'static str)>,
        merchant: Option<(i32, [u8; 16])>,
        force: bool,
    ) -> io::Result<()> {
        self.menus.requested_token = Some((token, force));
        let result = self.open_requested_screen(session, station, merchant, force);
        self.menus.requested_token = None;
        if self.menus.token == token {
            self.menus.virtual_station = force && station.is_some();
        }
        result
    }

    fn open_requested_screen(
        &mut self,
        session: &mut Session<'_>,
        station: Option<([i32; 3], &'static str)>,
        merchant: Option<(i32, [u8; 16])>,
        force: bool,
    ) -> io::Result<()> {
        if let Some((entity, uuid)) = merchant {
            let Some((level, baby)) = session.world.mob_snapshot(session.view.center)
                .iter().flat_map(|group| group.iter())
                .find(|mob| mob.id == entity && mob.uuid == uuid)
                .map(|mob| (mob.villager.level, mob.baby()))
            else {
                return Ok(());
            };
            if force && self.menus.active.id() != 0 {
                self.close_screen_for(session, CloseReason::Replaced)?;
            }
            return self.open_merchant(session, entity, level, baby, false);
        }
        let Some((pos, name)) = station else { return Ok(()) };
        if !force && !session.view.block(pos).is_some_and(|block| {
            *block.name() == name
                || name == "minecraft:anvil" && crate::anvil::is_anvil(&block.name().to_string_lossy())
        }) {
            return Ok(());
        }
        match name {
            "minecraft:crafting_table" => self.open_workbench(session, pos)?,
            "minecraft:enchanting_table" => self.open_enchanting(session, pos)?,
            _ => self.open_combiner(session, pos, name)?,
        };
        Ok(())
    }

    pub(super) fn open_workbench(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        if (!self.in_reach(pos) && !self.menus.forced_open())
            || self.abilities.mode == GameMode::Spectator
            || session.world.recipes.is_none()
        {
            return Ok(false);
        }
        let id = self.menus.next_id;
        let mut menu = Menu::workbench(id)?;
        if let Some(maps) = &session.world.maps {
            menu.set_maps(maps.clone());
        }
        let title = "Crafting";
        let packet = menu.open_packet(title, session.registry)?;
        if !self.prepare_inventory_open(session, &menu, pos, title, "WORKBENCH")? {
            return Ok(true);
        }
        self.send_open_screen(session, packet)?;
        self.menus.station = Some(pos);
        self.menus.active = menu;
        self.sync_contents(session)?;
        self.stats
            .custom(session, "minecraft:interact_with_crafting_table", 1);
        Ok(true)
    }

    pub(super) fn open_combiner(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        block: &str,
    ) -> io::Result<bool> {
        // These stations own only transient player inputs. Anvil wear and
        // grindstone rewards still require the native world edit path.
        if (!session.world.supports_chests()
            && !matches!(
                block,
                "minecraft:cartography_table"
                    | "minecraft:loom"
                    | "minecraft:smithing_table"
                    | "minecraft:stonecutter"
            ))
            || (!self.in_reach(pos) && !self.menus.forced_open())
            || self.abilities.mode == GameMode::Spectator
        {
            return Ok(false);
        }
        let id = self.menus.next_id;
        let world = session.world;
        let r = session.registry;
        let (menu, screen, data, title) = match block {
            "minecraft:cartography_table" => {
                let Some(maps) = &world.maps else {
                    return Ok(false);
                };
                let menu = Menu::cartography(id, maps.clone())?;
                let screen = menu.open_cartography_packet(r)?;
                (menu, screen, None, "Cartography Table")
            }
            "minecraft:loom" => {
                let Some(patterns) = &world.loom else {
                    return Ok(false);
                };
                let menu = Menu::loom(id, patterns.clone())?;
                let screen = menu.open_loom_packet(r)?;
                let data = menu.loom_data_packet()?;
                (menu, screen, Some(data), "Loom")
            }
            "minecraft:stonecutter" => {
                let Some(tables) = &world.active_recipes().stonecutting else {
                    return Ok(false);
                };
                let menu = Menu::stonecutter(id, tables.clone())?;
                let screen = menu.open_stonecutter_packet(r)?;
                let data = menu.stonecutter_data_packet()?;
                (menu, screen, Some(data), "Stonecutter")
            }
            "minecraft:smithing_table" => {
                let Some(tables) = &world.active_recipes().smithing else {
                    return Ok(false);
                };
                let menu = Menu::smithing(id, tables.clone())?;
                let screen = menu.open_smithing_packet(r)?;
                let data = menu.smithing_error_packet()?;
                (menu, screen, Some(data), "Smithing Table")
            }
            "minecraft:grindstone" => {
                let Some(tables) = &world.grindstones else {
                    return Ok(false);
                };
                let menu = Menu::grindstone(id, tables.clone())?;
                let screen = menu.open_grindstone_packet(r)?;
                (menu, screen, None, "Grindstone")
            }
            name if crate::anvil::is_anvil(name) => {
                let Some(tables) = &world.anvils else {
                    return Ok(false);
                };
                let menu = Menu::anvil(id, tables.clone())?;
                let screen = menu.open_anvil_packet(r)?;
                let data = menu.anvil_cost_packet()?;
                (menu, screen, Some(data), "Anvil")
            }
            _ => return Ok(false),
        };
        if !self.prepare_inventory_open(
            session,
            &menu,
            pos,
            title,
            match title {
                "Cartography Table" => "CARTOGRAPHY",
                "Loom" => "LOOM",
                "Stonecutter" => "STONECUTTER",
                "Smithing Table" => "SMITHING",
                "Grindstone" => "GRINDSTONE",
                _ => "ANVIL",
            },
        )? {
            return Ok(true);
        }
        self.send_open_screen(session, screen)?;
        self.menus.station = Some(pos);
        self.menus.last_station_sound = 0;
        self.menus.active = menu;
        self.sync_contents(session)?;
        if let Some(data) = data {
            session.conn.send(menu::SET_DATA, &data)?;
        }
        self.stats.custom(
            session,
            match block {
                "minecraft:cartography_table" => "minecraft:interact_with_cartography_table",
                "minecraft:loom" => "minecraft:interact_with_loom",
                "minecraft:stonecutter" => "minecraft:interact_with_stonecutter",
                "minecraft:smithing_table" => "minecraft:interact_with_smithing_table",
                "minecraft:grindstone" => "minecraft:interact_with_grindstone",
                _ => "minecraft:interact_with_anvil",
            },
            1,
        );
        Ok(true)
    }

    pub(super) fn handle_rename(
        &mut self,
        session: &mut Session<'_>,
        data: &[u8],
    ) -> io::Result<()> {
        let name = menu::decode_rename(data)?;
        self.poll_menu(session)?;
        if self.abilities.mode != GameMode::Spectator
            && self.menus.active.rename(
                name,
                self.abilities.mode == GameMode::Creative,
                session.registry,
            )?
        {
            session.prepare_station(&mut self.menus.active, self.menus.station.unwrap_or_default())?;
            session
                .conn
                .send(menu::SET_DATA, &self.menus.active.anvil_cost_packet()?)?;
            self.sync_contents(session)?;
        }
        Ok(())
    }

    pub(super) fn open_enchanting(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        let [x, y, z] = pos;
        let Some(tables) = &session.world.enchanting else {
            return Ok(false);
        };
        if self.abilities.mode == GameMode::Spectator {
            return Ok(false);
        }
        let label = if self.menus.forced_open() {
            None
        } else {
            if !session.world.supports_chests() || !self.in_reach(pos) {
                return Ok(false);
            }
            let Some(snapshot) = session.view.chunk(ChunkPos::new(x >> 4, z >> 4)) else {
                return Ok(false);
            };
            let Ok(fields) = snapshot.enchanting_table(x, y, z) else {
                return Ok(false);
            };
            let Ok(label) = snapshot.machine_name(pos) else {
                return Ok(false);
            };
            if (session.world.copied() && !session.world.in_place_java() && label.is_some())
                || fields.get("components").is_some_and(
                    |tag| !matches!(tag, crate::nbt::Tag::Compound(values) if values.is_empty()),
                )
            {
                return Ok(false);
            }
            label
        };
        let id = self.menus.next_id;
        let menu = Menu::enchanting(
            id,
            tables.clone(),
            self.experience.seed,
            Self::bookshelves(session, pos),
        )?;
        let open = match label.as_deref() {
            Some(name) => menu.open_packet(name, session.registry)?,
            None => menu.open_enchanting_packet(session.registry)?,
        };
        if !self.prepare_inventory_open(
            session,
            &menu,
            pos,
            label.as_deref().unwrap_or("Enchanting"),
            "ENCHANTING",
        )? {
            return Ok(true);
        }
        self.send_open_screen(session, open)?;
        self.menus.station = Some(pos);
        self.menus.active = menu;
        self.sync_contents(session)?;
        self.update_offers(session, None)?;
        Ok(true)
    }

    fn bookshelves(session: &Session<'_>, pos: [i32; 3]) -> u8 {
        session.world.enchanting.as_ref().map_or(0, |tables| {
            tables.bookshelves(
                pos,
                session
                    .world
                    .reload
                    .get(session.world.full_chiseled_bookshelves, |s| {
                        s.full_chiseled_bookshelves
                    }),
                |at| session.registry.block_id(&session.view.block(at)?),
            )
        })
    }

    fn update_offers(
        &self,
        session: &mut Session<'_>,
        previous: Option<[i32; 10]>,
    ) -> io::Result<()> {
        if let Some(data) = self.menus.active.enchanting_data() {
            for (index, value) in data.into_iter().enumerate() {
                if previous.is_none_or(|p| p[index] != value) {
                    let packet = self
                        .menus
                        .active
                        .enchanting_data_packet(index as u8, value)?;
                    session.conn.send(menu::SET_DATA, &packet)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn handle_button(
        &mut self,
        session: &mut Session<'_>,
        data: &[u8],
    ) -> io::Result<()> {
        let (id, button) = Menu::decode_button_packet(data)?;
        if self.abilities.mode == GameMode::Spectator || id != i32::from(self.menus.active.id()) {
            return Ok(());
        }
        self.poll_menu(session)?;
        if id != i32::from(self.menus.active.id()) {
            return Ok(());
        }
        if self.menus.active.is_lectern() {
            if self.menus.plugin.is_some() {
                return Ok(());
            }
            return self.lectern_button(session, button);
        }
        if self.menus.active.is_loom() {
            let Some(pattern) = self.menus.active.loom_options().get(button as usize) else {
                return Ok(());
            };
            let selection = if let Some(handler) = session.world.paper_events.loom_select.clone() {
                let pattern = pattern.clone();
                session.publish(self);
                let actor = session.slot.actor();
                let replacement = session
                    .slot
                    .on_owner(&session.world.live, move || handler(actor, &pattern))?;
                replacement.and_then(|pattern| {
                    self.menus
                        .active
                        .loom_options()
                        .iter()
                        .position(|option| *option == pattern)
                        .map(|index| index as u32)
                })
            } else {
                Some(button)
            };
            // Restore the client's preview before sending any accepted result.
            self.sync_contents(session)?;
            session
                .conn
                .send(menu::SET_DATA, &self.menus.active.loom_data_packet()?)?;
            let Some(selection) = selection else {
                return Ok(());
            };
            let old_selection = self.menus.active.loom_selection();
            let old_result = self.menus.active.container()[3].clone();
            self.menus.active.select_loom(selection)?;
            session.prepare_station(&mut self.menus.active, self.menus.station.unwrap_or_default())?;
            if self.menus.active.container()[3] != old_result {
                let packet = self
                    .menus
                    .active
                    .slot_sync(3, &self.inventory, session.registry)?;
                session.conn.send(menu::SET_SLOT, &packet)?;
            }
            if self.menus.active.loom_selection() != old_selection {
                session
                    .conn
                    .send(menu::SET_DATA, &self.menus.active.loom_data_packet()?)?;
            }
            return Ok(());
        }
        if self.menus.active.is_stonecutter() {
            let active = &self.menus.active;
            let Some(choice) = active.stonecutter_options().get(button as usize) else {
                return Ok(());
            };
            if active.stonecutter_selection() == Some(button as i16) {
                return Ok(());
            }
            let selection = if let Some(handler) = session.world.paper_events.stonecutter_select.clone() {
                let recipe = choice.recipe.clone();
                session.publish(self);
                let actor = session.slot.actor();
                session
                    .slot
                    .on_owner(&session.world.live, move || handler(actor, &recipe))?
                    .map(|key| {
                        active.stonecutter_options().iter()
                            .position(|option| option.recipe == key)
                            .map_or(button, |index| index as u32)
                    })
            } else {
                Some(button)
            };
            if selection.is_some_and(|index| self.menus.active.select_stonecutter(index)) {
                session.prepare_station(&mut self.menus.active, self.menus.station.unwrap_or_default())?;
            }
            self.sync_contents(session)?;
            session.conn.send(
                menu::SET_DATA,
                &self.menus.active.stonecutter_data_packet()?,
            )?;
            return Ok(());
        }
        if !self.menus.active.is_enchanting() {
            return Ok(());
        }
        let mut active = self.menus.active.clone();
        let mut xp = self.experience;
        let mut random = self.random.clone();
        let station = self.menus.station;
        if !active.enchant_with(
            button,
            &mut xp,
            self.abilities.mode == GameMode::Creative,
            session.registry,
            &mut random,
            |item, offer| {
                let Some(pos) = station else {
                    return Ok(Some((item.clone(), offer.clone())));
                };
                let proposal = EnchantChange {
                    item: item.clone(),
                    lapis: self.menus.active.container()[1].clone(),
                    seed: self.experience.seed,
                    offers: self.menus.active.enchanting_offers().unwrap().clone(),
                    cost: offer.cost,
                    enchantments: offer.enchantments.clone(),
                };
                Ok(session.enchant_event(ContainerAction::Enchant, pos, button as i32, proposal)?
                    .map(|reply| (reply.item, crate::enchanting::Offer {
                        cost: reply.cost,
                        clue: offer.clue,
                        enchantments: reply.enchantments,
                    })))
            },
        )? {
            return Ok(());
        }
        // An enchanted book cannot stack with ordinary books. Ensure a
        // disconnect can return it before committing any items, XP or RNG.
        if settle(
            active.clone(),
            self.inventory.clone(),
            self.selected,
            session.registry,
            |_, _| {},
        )?
        .is_none()
        {
            return self.sync_contents(session);
        }
        if let Some(pos) = station {
            let shelves = Self::bookshelves(session, pos);
            active.set_bookshelves(shelves);
            active.refresh_offers(session.registry)?;
            session.prepare_enchanting(&mut active, pos, shelves)?;
        }
        let previous = std::mem::replace(&mut self.menus.active, active);
        self.experience = xp;
        self.random = random;
        self.advance_event(session, crate::advancements::Event::Enchant, "")?;
        for (index, item) in previous.container().iter().enumerate() {
            if item != &self.menus.active.container()[index] {
                let packet =
                    self.menus
                        .active
                        .slot_sync(index, &self.inventory, session.registry)?;
                session.conn.send(menu::SET_SLOT, &packet)?;
            }
        }
        self.update_offers(session, previous.enchanting_data())?;
        session
            .conn
            .send(crate::experience::SET_EXPERIENCE, &self.experience.packet())
    }

    fn check_lock(
        &mut self,
        session: &mut Session<'_>,
        grid: StorageGrid,
        snapshot: &ChunkData,
        pos: [i32; 3],
        origin: [f64; 3],
    ) -> io::Result<bool> {
        let Ok(lock) = grid.lock(snapshot, pos) else {
            return Ok(false);
        };
        let spectator = self.abilities.mode == GameMode::Spectator;
        // RandomizableContainerBlockEntity short-circuits before the event.
        if spectator && matches!(grid.pending_loot(snapshot, pos), Ok(Some(_))) {
            self.deny_spectator_loot(session)?;
            return Ok(false);
        }
        let matches = |key: Option<&Item>| {
            StorageGrid::unlocks(
                lock, key, spectator, session.registry, session.world.brewing().map(Arc::as_ref),
            )
        };
        let hand = self.inventory[self.selected].as_ref();
        let handler = session.world.container_events.clone();
        if handler.is_none() && matches(hand) {
            return Ok(true);
        }
        let Ok(label) = grid.menu_name(snapshot, pos) else {
            return Ok(false);
        };
        let defaults = |name: Option<&str>| -> io::Result<LockCheck> {
            Ok(LockCheck {
                key: None,
                allowed: None,
                message: Some(locked_message(grid, name)?),
                sound: Some(("minecraft:block.chest.locked".into(), sound::BLOCKS, 1., 1.)),
            })
        };
        let mut check = defaults(label.as_deref())?;
        if let Some(handler) = handler {
            check.key = hand.cloned();
            let world = session.world.dimension();
            let player = session.slot.id;
            let registry = session.world.registry.clone();
            let metadata = label.clone().unwrap_or_default();
            let decision = session.slot.on_owner(&session.world.live, move || {
                ContainerEvent {
                    action: ContainerAction::LockCheck,
                    player: Some(player),
                    world,
                    pos,
                    aux1: i32::from(spectator),
                    aux2: 0,
                    metadata: &metadata,
                }
                .dispatch(&handler, ContainerChanges {
                    lock: Some(check),
                    registry,
                    ..Default::default()
                })
                .and_then(|reply| reply.lock)
            })?;
            if let Some(reply) = decision {
                if reply.allowed.unwrap_or_else(|| matches(reply.key.as_ref())) {
                    return Ok(true);
                }
                check = reply;
            } else {
                check = defaults(label.as_deref())?;
            }
        }

        if spectator {
            self.deny_spectator_loot(session)?;
            return Ok(false);
        }
        self.menus.next_id = 1 + self.menus.next_id % 100;
        if let Some(mut message) = check.message {
            message.push(1);
            session.conn.send(124, &message)?;
        }
        if let Some((name, source, volume, pitch)) = check.sound {
            if let Some(id) = session.registry.id("minecraft:sound_event", &name) {
                session.world.effects.sound_at(origin, id, source, volume, pitch, None);
            } else if let Some(players) = session.world.effects.recipients.get() {
                let seed = crate::random::RandomSource::next_long(&mut self.random);
                let payload = sound::direct(&name, source, origin, volume, pitch, seed);
                players.broadcast(
                    origin,
                    f64::from(volume.max(1.)) * 16.,
                    Packet { id: sound::SOUND, payload },
                );
            }
            session.flush_effects(true)?;
        }
        Ok(false)
    }

    fn deny_spectator_loot(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        // ServerPlayer.openMenu allocates an ID before the provider
        // refuses to roll loot for a spectator. Blocked chests have
        // already returned before obtaining a provider.
        self.menus.next_id = 1 + self.menus.next_id % 100;
        let mut message = chat::translated("container.spectatorCantOpen", true)?;
        message.push(1); // Overlay, even when chat is hidden.
        session.conn.send(124, &message)?;
        Ok(())
    }

    fn container_loot_source(&self, session: &Session<'_>) -> Option<(i32, f32)> {
        Some((
            session.slot.id,
            self.attribute_value(crate::attributes::Key::Luck) as f32,
        ))
    }

    fn open_loot(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        snapshot: Arc<ChunkData>,
    ) -> io::Result<Option<Arc<ChunkData>>> {
        let Some(updated) = session.world.unpack_loot(
            &session.view,
            pos,
            snapshot,
            self.container_loot_source(session),
        )? else {
            return Ok(None);
        };
        // Only the opener who won the race consumed a loot table.
        if let Some(table) = updated.generated {
            self.advance_event(session, crate::advancements::Event::Loot, &table)?;
        }
        Ok(Some(updated.snapshot))
    }

    pub(super) fn open_chest(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        let [x, y, z] = pos;
        if !self.in_reach(pos) {
            return Ok(false);
        }
        let Some(mut snapshot) = session.world.storage_snapshot(&session.view, pos)? else {
            return Ok(false);
        };
        let Some(grid) = snapshot
            .block(x, y, z)
            .and_then(|block| StorageGrid::for_block(block, session.world.barrel_rows))
        else {
            return Ok(false);
        };
        let blocked = |session: &Session<'_>, [x, y, z]: [i32; 3]| {
            session.world.sitting_cat([x, y, z])
                || !session.world.allow_blocked_chests()
                    && session.view.block([x, y + 1, z]).is_some_and(|state| {
                        session
                            .registry
                            .chunk_metadata(&state)
                            .is_none_or(|m| m.redstone_conductor)
                    })
        };
        if grid.is_shulker() && !session.world.shulker_access(&session.view, pos)? {
            return Ok(true);
        }
        if !grid.is_shulker()
            && !grid.is_barrel()
            && !grid.is_dispenser_menu()
            && blocked(session, pos)
        {
            return Ok(true);
        }
        if !grid.is_half()
            && !self.check_lock(session, grid, &snapshot, pos, pos.map(|v| f64::from(v) + 0.5))?
        {
            return Ok(true);
        }
        let staged_copy = session.world.copied() && !session.world.in_place_java();
        let source = if self.abilities.mode == GameMode::Spectator {
            None
        } else {
            self.container_loot_source(session)
        };
        if !grid.is_half() && !staged_copy {
            let Ok(roll) = session.world.opening_loot(grid, &snapshot, pos, source) else {
                return Ok(false);
            };
            if roll.is_some() {
                if self.abilities.mode == GameMode::Spectator {
                    self.deny_spectator_loot(session)?;
                    return Ok(true);
                }
                let Some(updated) = self.open_loot(session, pos, snapshot)? else {
                    return Ok(false);
                };
                snapshot = updated;
            }
        }
        let (double, items) = if grid.is_half() {
            let Some(pair) =
                crate::chunk::ChestPair::from_half(pos, snapshot.block(x, y, z).unwrap())
            else {
                return Ok(false);
            };
            if blocked(session, pair.partner(pos).unwrap()) {
                return Ok(true);
            }
            let Some(mut combined) = session.world.double_chest(&session.view, pair)? else {
                return Ok(false);
            };
            let [a, b] = pair.positions();
            let center = std::array::from_fn(|i| (f64::from(a[i]) + f64::from(b[i]) + 1.) / 2.);
            for (half, at) in combined.snapshots.iter().zip(pair.positions()) {
                if !self.check_lock(session, grid, half, at, center)? {
                    return Ok(true);
                }
            }
            if !staged_copy {
                let Ok(rolls) = session.world.opening_double_loot(&combined, source) else {
                    return Ok(false);
                };
                if rolls.iter().any(Option::is_some) {
                    if self.abilities.mode == GameMode::Spectator {
                        self.deny_spectator_loot(session)?;
                        return Ok(true);
                    }
                    let Some((opened, generated)) = session.world.unpack_double_chest(
                        &session.view,
                        &combined,
                        rolls,
                        self.container_loot_source(session),
                    )? else {
                        return Ok(false);
                    };
                    for roll in generated.into_iter().flatten() {
                        self.advance_event(session, crate::advancements::Event::Loot, &roll.table)?;
                    }
                    combined = opened;
                }
            }
            let Ok(items) = combined.slots(session.registry) else {
                return Ok(false);
            };
            (Some(combined), items)
        } else {
            let Ok(items) = grid.read(&snapshot, pos, session.registry) else {
                return Ok(false);
            };
            (None, items)
        };
        let Ok(label) = double.as_ref().map_or_else(
            || grid.menu_name(&snapshot, pos),
            world::DoubleChest::menu_name,
        ) else {
            return Ok(false);
        };
        let id = self.menus.next_id;
        let (rows, title) = if double.is_some() {
            (6, "Large Chest")
        } else if grid.is_barrel() {
            (grid.rows(), "Barrel")
        } else if grid.is_shulker() {
            (grid.rows(), "Shulker Box")
        } else if grid == StorageGrid::DISPENSER {
            (grid.rows(), "Dispenser")
        } else if grid == StorageGrid::DROPPER {
            (grid.rows(), "Dropper")
        } else {
            (grid.rows(), "Chest")
        };
        let menu = if grid.is_shulker() {
            Menu::shulker_box(id, items)?
        } else {
            Menu::chest(id, rows, items)?
        };
        let packet = if grid.is_dispenser_menu() {
            menu.open_dispenser_packet(
                grid == StorageGrid::DROPPER,
                label.as_deref(),
                session.registry,
            )?
        } else if grid.is_shulker() && label.is_none() {
            menu.open_shulker_packet(session.registry)?
        } else {
            menu.open_packet(label.as_deref().unwrap_or(title), session.registry)?
        };
        if !self.prepare_inventory_open(
            session,
            &menu,
            pos,
            label.as_deref().unwrap_or(title),
            match title {
                "Barrel" => "BARREL",
                "Dispenser" => "DISPENSER",
                "Dropper" => "DROPPER",
                "Shulker Box" => "SHULKER_BOX",
                _ => "CHEST",
            },
        )? {
            return Ok(true);
        }
        let barrel = if grid.is_barrel() && self.abilities.mode != GameMode::Spectator {
            let Some(viewer) = session
                .world
                .open_barrel((&session.view, session.slot.id), pos)?
            else {
                return Ok(false);
            };
            Some(viewer)
        } else {
            None
        };
        if !grid.is_barrel()
            && !grid.is_dispenser_menu()
            && self.abilities.mode != GameMode::Spectator
        {
            let source = if grid.is_shulker() {
                world::OpenLid::Shulker(pos)
            } else if let Some(menu) = &double {
                world::OpenLid::Double(menu.pair)
            } else if let Some(name) = snapshot
                .block(x, y, z)
                .and_then(crate::chunk::ChestPair::material)
                && crate::chunk::ChestPair::named_variant(name)
            {
                world::OpenLid::Variant(pos, name)
            } else {
                world::OpenLid::Single(pos)
            };
            let Some(viewer) = session
                .world
                .open_lid((&session.view, session.slot.id), source)?
            else {
                return Ok(false);
            };
            self.menus.lid = Some(viewer);
        }
        session.flush_effects(true)?;
        self.send_open_screen(session, packet)?;
        self.menus.double = double;
        self.menus.shared = (!grid.is_half()).then_some(SharedMenu {
            barrel,
            pos,
            snapshot,
            timers: None,
        });
        self.menus.active = menu;
        self.sync_contents(session)?;
        self.stats.custom(
            session,
            if grid == StorageGrid::DISPENSER {
                "minecraft:inspect_dispenser"
            } else if grid == StorageGrid::DROPPER {
                "minecraft:inspect_dropper"
            } else if grid.is_shulker() {
                "minecraft:open_shulker_box"
            } else if grid.is_barrel() {
                "minecraft:open_barrel"
            } else if grid.is_trapped() {
                "minecraft:trigger_trapped_chest"
            } else {
                "minecraft:open_chest"
            },
            1,
        );
        Ok(true)
    }

    pub(super) fn open_hopper(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        if !self.in_reach(pos) {
            return Ok(false);
        }
        let Some(mut snapshot) = session.world.storage_snapshot(&session.view, pos)? else {
            return Ok(false);
        };
        if !self.check_lock(
            session, StorageGrid::PLUGIN_HOPPER, &snapshot, pos, pos.map(|v| f64::from(v) + 0.5),
        )? {
            return Ok(true);
        }
        let source = if self.abilities.mode == GameMode::Spectator {
            None
        } else {
            self.container_loot_source(session)
        };
        let Ok(roll) =
            session
                .world
                .opening_loot(StorageGrid::PLUGIN_HOPPER, &snapshot, pos, source)
        else {
            return Ok(false);
        };
        if roll.is_some() {
            if self.abilities.mode == GameMode::Spectator {
                self.deny_spectator_loot(session)?;
                return Ok(true);
            }
            let Some(updated) = self.open_loot(session, pos, snapshot)? else {
                return Ok(false);
            };
            snapshot = updated;
        }
        let [x, y, z] = pos;
        let Ok(hopper) = snapshot.hopper(x, y, z, session.registry) else {
            return Ok(false);
        };
        let Ok(label) = snapshot.machine_name(pos) else {
            return Ok(false);
        };
        let id = self.menus.next_id;
        let menu = Menu::hopper(id, hopper.slots.into())?;
        let open = match label.as_deref() {
            Some(name) => menu.open_packet(name, session.registry)?,
            None => menu.open_hopper_packet(session.registry)?,
        };
        if !self.prepare_inventory_open(
            session,
            &menu,
            pos,
            label.as_deref().unwrap_or("Hopper"),
            "HOPPER",
        )? {
            return Ok(true);
        }
        self.send_open_screen(session, open)?;
        self.menus.shared = Some(SharedMenu {
            barrel: None,
            pos,
            snapshot,
            timers: None,
        });
        self.menus.active = menu;
        self.sync_contents(session)?;
        self.stats.custom(session, "minecraft:inspect_hopper", 1);
        Ok(true)
    }

    pub(super) fn open_brewing(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        let [x, y, z] = pos;
        let Some(tables) = session.world.brewing() else {
            return Ok(false);
        };
        if !self.in_reach(pos) {
            return Ok(false);
        }
        let Some(snapshot) = session.world.storage_snapshot(&session.view, pos)? else {
            return Ok(false);
        };
        let Ok(stand) = snapshot.brewing_stand(x, y, z, session.registry) else {
            return Ok(false);
        };
        let Ok(label) = snapshot.machine_name(pos) else {
            return Ok(false);
        };
        let id = self.menus.next_id;
        let menu = Menu::brewing(id, &stand, tables.clone())?;
        let open = match label.as_deref() {
            Some(name) => menu.open_packet(name, session.registry)?,
            None => menu.open_brewing_packet(session.registry)?,
        };
        if !self.prepare_inventory_open(
            session,
            &menu,
            pos,
            label.as_deref().unwrap_or("Brewing Stand"),
            "BREWING",
        )? {
            return Ok(true);
        }
        self.send_open_screen(session, open)?;
        self.menus.shared = Some(SharedMenu {
            barrel: None,
            pos,
            snapshot,
            timers: None,
        });
        self.menus.active = menu;
        self.sync_contents(session)?;
        self.update_timers(session, stand.data())?;
        self.stats
            .custom(session, "minecraft:interact_with_brewingstand", 1);
        Ok(true)
    }

    pub(super) fn open_furnace(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        use crate::furnace::FurnaceKind;
        let [x, y, z] = pos;
        let Some(tables) = session.world.furnaces() else {
            return Ok(false);
        };
        if !self.in_reach(pos) {
            return Ok(false);
        }
        let Some(snapshot) = session.world.storage_snapshot(&session.view, pos)? else {
            return Ok(false);
        };
        let Ok(furnace) = snapshot.furnace(x, y, z, session.registry) else {
            return Ok(false);
        };
        let Ok(label) = snapshot.machine_name(pos) else {
            return Ok(false);
        };
        let id = self.menus.next_id;
        let menu = Menu::furnace(id, &furnace, tables.clone())?;
        let title = match furnace.kind() {
            FurnaceKind::Furnace => "Furnace",
            FurnaceKind::BlastFurnace => "Blast Furnace",
            FurnaceKind::Smoker => "Smoker",
        };
        let title = label.as_deref().unwrap_or(title);
        let packet = menu.open_packet(title, session.registry)?;
        if !self.prepare_inventory_open(
            session,
            &menu,
            pos,
            title,
            match furnace.kind() {
                FurnaceKind::Furnace => "FURNACE",
                FurnaceKind::BlastFurnace => "BLAST_FURNACE",
                FurnaceKind::Smoker => "SMOKER",
            },
        )? {
            return Ok(true);
        }
        self.send_open_screen(session, packet)?;
        self.menus.shared = Some(SharedMenu {
            barrel: None,
            pos,
            snapshot,
            timers: None,
        });
        self.menus.active = menu;
        self.sync_contents(session)?;
        self.update_timers(session, furnace.data())?;
        self.stats.custom(
            session,
            match furnace.kind() {
                FurnaceKind::Furnace => "minecraft:interact_with_furnace",
                FurnaceKind::BlastFurnace => "minecraft:interact_with_blast_furnace",
                FurnaceKind::Smoker => "minecraft:interact_with_smoker",
            },
            1,
        );
        Ok(true)
    }

    fn update_timers(&mut self, session: &mut Session<'_>, timers: [i32; 4]) -> io::Result<()> {
        let previous = self.menus.shared.as_mut().unwrap().timers.replace(timers);
        for (index, value) in timers.into_iter().enumerate() {
            if previous.is_none_or(|p| p[index] != value) {
                let packet = if self.menus.active.is_brewing() {
                    self.menus.active.brewing_data_packet(index as u8, value)?
                } else {
                    self.menus.active.furnace_data_packet(index as u8, value)?
                };
                session.conn.send(menu::SET_DATA, &packet)?;
            }
        }
        Ok(())
    }

    fn broadcast_hidden_equipment(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        self.menus
            .broadcast_equipment(&self.inventory, session.registry, |packet| {
                session.conn.send(menu::SET_SLOT, packet)
            })
    }

    pub(super) fn refresh_recipe_menu(
        &mut self,
        session: &mut Session<'_>,
        tables: &world::RecipeTables,
    ) -> io::Result<()> {
        let menu = &mut self.menus.active;
        if menu.is_stonecutter() || menu.is_smithing() {
            // A station selection is an index into the previous table.
            return self.close_screen(session, true);
        }
        if !menu.crafting().is_empty()
            && let Some(book) = &tables.crafting
        {
            menu.preview(book, tables.registry.as_deref().unwrap_or(session.registry))?;
            if session.world.container_events.is_some() {
                menu.prepare_grid(book, Some(&session.craft_preparer(self.menus.station.unwrap_or_default())))?;
            }
            let packet = menu.slot_sync(0, &self.inventory, session.registry)?;
            session.conn.send(menu::SET_SLOT, &packet)?;
        }
        Ok(())
    }

    pub(super) fn refresh_crafting_limit(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let state = self
            .recipe_book
            .as_ref()
            .map(|book| book.state.lock().unwrap());
        let menu = &mut self.menus.active;
        if let Some(book) = &session.world.recipes
            && menu.crafting_limit(
                session.client_rules.limited_crafting,
                state.as_ref().map(|state| &state.saved.known),
                book,
                session.registry,
            )?
        {
            drop(state);
            if session.world.container_events.is_some() {
                menu.prepare_grid(book, Some(&session.craft_preparer(self.menus.station.unwrap_or_default())))?;
            }
            let packet = menu.slot_sync(0, &self.inventory, session.registry)?;
            session.conn.send(menu::SET_SLOT, &packet)?;
        }
        Ok(())
    }

    /// Poll a shared pointer instead of copying the container every game tick.
    /// Ignore unrelated block edits and notify other viewers of changed slots.
    pub(super) fn poll_menu(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        self.flush_close_overflow(session);
        self.refresh_crafting_limit(session)?;
        self.broadcast_hidden_equipment(session)?;
        if self.menus.plugin.is_some() {
            return self.poll_plugin_menu(session);
        }
        if self
            .menus
            .lid
            .as_ref()
            .is_some_and(world::LidViewer::removed)
        {
            return self.close_screen(session, true);
        }
        if let Some(screen) = self.menus.ender {
            return self.poll_ender(session, screen);
        }
        if self.menus.lectern.is_some() {
            return self.poll_lectern(session);
        }
        if self.menus.boat.is_some() {
            return self.poll_boat_chest(session);
        }
        if let Some(screen) = self.menus.horse {
            return self.poll_horse(session, screen);
        }
        if self.menus.active.trader().is_some() {
            return self.poll_merchant(session);
        }
        if let Some(pos) = self.menus.station {
            let active = &self.menus.active;
            if active.is_beacon() {
                return self.poll_beacon(session, pos);
            }
            let valid = session.view.block(pos).is_some_and(|state| {
                if active.is_workbench() {
                    *state.name() == "minecraft:crafting_table"
                } else if active.is_enchanting() {
                    *state.name() == "minecraft:enchanting_table"
                } else if active.is_cartography() {
                    *state.name() == "minecraft:cartography_table"
                } else if active.is_stonecutter() {
                    *state.name() == "minecraft:stonecutter"
                } else if active.is_loom() {
                    *state.name() == "minecraft:loom"
                } else if active.is_smithing() {
                    *state.name() == "minecraft:smithing_table"
                } else if active.is_grindstone() {
                    *state.name() == "minecraft:grindstone"
                } else {
                    active.is_anvil() && crate::anvil::is_anvil(&state.name().to_string_lossy())
                }
            });
            if self.waiting || (!self.menus.virtual_station && (!self.within_range(pos, 4.) || !valid)) {
                return self.close_screen(session, true);
            }
        }
        if let Some(double) = &self.menus.double {
            if self.waiting
                || double
                    .pair
                    .positions()
                    .iter()
                    .any(|&p| !self.within_range(p, 4.))
            {
                return self.close_screen(session, true);
            }
            if !double.changed(&session.view) {
                return Ok(());
            }
            let Some(next) = session.world.double_chest(&session.view, double.pair)? else {
                return self.close_screen(session, true);
            };
            let Ok(items) = next.slots(session.registry) else {
                return self.close_screen(session, true);
            };
            self.menus.double = Some(next);
            return self.sync_slots(session, items);
        }
        let Some(shared) = &self.menus.shared else {
            return Ok(());
        };
        let [x, y, z] = shared.pos;
        if self.waiting
            || !self.within_range(shared.pos, 4.)
            || shared
                .barrel
                .as_ref()
                .is_some_and(world::BarrelViewer::removed)
        {
            return self.close_screen(session, true);
        }
        let Some(snapshot) = session.view.chunk(shared.snapshot.pos()) else {
            return self.close_screen(session, true);
        };
        if Arc::ptr_eq(&snapshot, &shared.snapshot) {
            return Ok(());
        }
        if self.menus.active.is_crafter() {
            return self.poll_crafter(session, snapshot);
        }
        let items = if self.menus.active.is_hopper() {
            if session.world.copied()
                && !session.world.in_place_java()
                && !snapshot.accepts_copied_hopper(shared.pos, session.registry)
            {
                return self.close_screen(session, true);
            }
            let Ok(hopper) = snapshot.hopper(x, y, z, session.registry) else {
                return self.close_screen(session, true);
            };
            hopper.slots.into()
        } else if self.menus.active.is_brewing() {
            let Ok(stand) = snapshot.brewing_stand(x, y, z, session.registry) else {
                return self.close_screen(session, true);
            };
            self.update_timers(session, stand.data())?;
            stand.slots().to_vec()
        } else if self.menus.active.is_furnace() {
            let Ok(furnace) = snapshot.furnace(x, y, z, session.registry) else {
                return self.close_screen(session, true);
            };
            if shared.snapshot.block(x, y, z).map(BlockState::name)
                != snapshot.block(x, y, z).map(BlockState::name)
            {
                return self.close_screen(session, true);
            }
            self.update_timers(session, furnace.data())?;
            furnace.slots().to_vec()
        } else {
            let Some(grid) = shared
                .snapshot
                .block(x, y, z)
                .and_then(|block| StorageGrid::for_block(block, session.world.barrel_rows))
            else {
                return self.close_screen(session, true);
            };
            if grid == StorageGrid::SINGLE_CHEST
                && shared.snapshot.block(x, y, z).map(BlockState::name)
                    != snapshot.block(x, y, z).map(BlockState::name)
            {
                return self.close_screen(session, true);
            }
            let Ok(items) = grid.read(&snapshot, shared.pos, session.registry) else {
                return self.close_screen(session, true);
            };
            items
        };
        self.menus.shared.as_mut().unwrap().snapshot = snapshot;
        self.sync_slots(session, items)
    }

    fn sync_slots(
        &mut self,
        session: &mut Session<'_>,
        items: Vec<Option<Item>>,
    ) -> io::Result<()> {
        for (index, stack) in items.into_iter().enumerate() {
            if self.menus.active.set_container_slot(index, stack)? {
                let packet =
                    self.menus
                        .active
                        .slot_sync(index, &self.inventory, session.registry)?;
                session.conn.send(menu::SET_SLOT, &packet)?;
            }
        }
        Ok(())
    }

    fn resync_click(&mut self, session: &mut Session<'_>, click: &Click) -> io::Result<()> {
        if !click.prediction_valid() {
            self.menus.active.reset_drag();
        }
        self.sync_contents(session)?;
        if click.button == 40 && self.menus.boat.is_none() && self.menus.horse.is_none() {
            // sendAllDataToRemote also restores the predicted offhand.
            self.sync_inventory_hand(session, 40, self.blocking_sword() == Some(40))?;
        }
        Ok(())
    }

    pub(super) fn handle_place_recipe(
        &mut self,
        session: &mut Session<'_>,
        mut data: &[u8],
    ) -> io::Result<()> {
        let container = varint(&mut data, 5)?;
        let display = varint(&mut data, 5)?;
        let [use_max] = read(&mut data)?;
        end(data)?;
        if self.abilities.mode == GameMode::Spectator {
            return Ok(());
        }
        self.poll_menu(session)?;
        let world = session.world;
        let cooking = self.menus.active.is_furnace();
        let Some(tables) = self.recipe_book.as_ref().and_then(|book| book.placement_tables()) else {
            return Ok(());
        };
        let book = tables.crafting.as_deref();
        let entry = if cooking {
            tables.cooking.as_ref()
                .and_then(|tables| tables.display(display))
                .filter(|entry| self.menus.active.accepts_cooking_recipe(&entry.recipe))
        } else if !self.menus.active.crafting().is_empty() {
            book.and_then(|book| book.display(display))
        } else {
            None
        };
        let Some(entry) = entry else {
            return Ok(());
        };
        if container != u32::from(self.menus.active.id())
            || self
                .recipe_book
                .as_ref()
                .is_none_or(|state| !state.contains(&entry.recipe))
        {
            return Ok(());
        }
        // ServerGamePacketListenerImpl checks ownership of the clicked
        // display before the event. A redirect selects another registered
        // recipe for placement, but ghost feedback keeps the clicked display.
        let mut make_all = use_max != 0;
        let mut redirect = None;
        if session.controls.is_some() {
            let reply = self.life_event(
                session,
                PlayerControl::RecipeClick {
                    recipe: entry.recipe.clone(),
                    make_all,
                },
            )?;
            if reply.cancelled {
                return Ok(());
            }
            if let Some(LifeChange::RecipeClick {
                recipe,
                make_all: all,
            }) = reply.life
            {
                let accepted = if cooking {
                    self.menus.active.accepts_cooking_recipe(&recipe)
                } else {
                    book.is_some_and(|book| !book.displays_for(&recipe).is_empty())
                };
                if !accepted {
                    return Ok(());
                }
                redirect = Some(recipe);
                make_all = all;
            }
        }
        let mut active = self.menus.active.clone();
        let mut inventory = self.inventory.clone();
        active.set_selected(self.selected)?;
        let recipe = redirect.as_deref().unwrap_or(&entry.recipe);
        let (previews, ghost) = if cooking {
            let ghost =
                active.place_cooking_recipe(&mut inventory, recipe, make_all, session.registry)?;
            (Vec::new(), ghost)
        } else {
            let prepare = session.craft_preparer(self.menus.station.unwrap_or_default());
            active.place_prepared_recipe(
                &mut inventory,
                recipe,
                make_all,
                book.expect("crafting display"),
                session.registry,
                if session.world.container_events.is_some() {
                    Some(&prepare)
                } else {
                    None
                },
            )?
        };
        let mut timers = None;
        if cooking && active.container() != self.menus.active.container() {
            let Some(shared) = &mut self.menus.shared else {
                return Ok(());
            };
            let Some((snapshot, _)) = world.write_menu_slots(
                &session.view,
                shared.pos,
                shared.snapshot.clone(),
                active.container().to_vec(),
                world::ContainerEdit::PlaceRecipe,
            )?
            else {
                // A competing viewer or cooking tick won. Discard both
                // staged changes before refreshing the authoritative slots.
                return self.poll_menu(session);
            };
            let [x, y, z] = shared.pos;
            timers = Some(([x, y, z], snapshot.clone()));
            shared.snapshot = snapshot;
        }
        // The furnace input is slot 0. Only crafting has a separate preview.
        let changed: Vec<_> = (usize::from(!cooking)..active.slot_count())
            .filter(|&i| active.slot(i, &inventory) != self.menus.active.slot(i, &self.inventory))
            .collect();
        self.menus.queue_equipment(&self.inventory, &inventory);
        self.inventory = inventory;
        self.menus.active = active;
        for preview in previews {
            session.conn.send(menu::SET_SLOT, &preview)?;
        }
        if ghost {
            session.conn.send(
                crate::crafting::PLACE_GHOST_RECIPE,
                &entry.ghost(self.menus.active.id()),
            )?;
        }
        let blocking = self.blocking_sword();
        for i in changed {
            let packet = self.menus.active.slot_sync_blocking(
                i,
                &self.inventory,
                session.registry,
                blocking,
            )?;
            session.conn.send(menu::SET_SLOT, &packet)?;
        }
        if let Some(([x, y, z], snapshot)) = timers {
            self.update_timers(session, snapshot.furnace(x, y, z, session.registry)?.data())?;
        }
        Ok(())
    }

    pub(super) fn handle_click(
        &mut self,
        session: &mut Session<'_>,
        data: &[u8],
    ) -> io::Result<()> {
        let mut click = Click::decode(data, session.registry)?;
        if self.menus.active.id() != click.container_id {
            return Ok(());
        }
        self.poll_menu(session)?;
        if self.menus.active.id() != click.container_id {
            return Ok(());
        }
        let creative = self.abilities.mode == GameMode::Creative;
        if let Some(pickup) = self.menus.active.single_drag_click(&click, creative) {
            self.menus.active.reset_drag();
            click = pickup;
        }
        if session.controls.is_some() && self.menus.plugin.is_none() {
            let active = &self.menus.active;
            if click.slot >= active.slot_count() as i16
                || click.slot < -1 && click.slot != menu::OUTSIDE
            {
                return self.resync_click(session, &click);
            }
            if session.player_details && click.input != menu::ContainerInput::QuickCraft {
                session.publish(self);
            }
            let clicked = usize::try_from(click.slot)
                .ok()
                .and_then(|slot| active.slot(slot, &self.inventory))
                .cloned()
                .flatten();
            if session
                .control(PlayerControl::InventoryClick {
                    id: u64::from(active.id()),
                    slot: i32::from(click.slot),
                    button: click.button as u8,
                    mode: click.input as u8,
                    clicked,
                    cursor: active.cursor().cloned(),
                })?
                .cancelled
            {
                self.menus.active.reset_drag();
                return self.resync_click(session, &click);
            }
        }
        if self.menus.plugin.is_some() && !self.allow_plugin_click(session, &click)? {
            return self.resync_click(session, &click);
        }
        if self.menus.active.is_lectern()
            || self.abilities.mode == GameMode::Spectator && self.menus.plugin.is_none()
        {
            return self.resync_click(session, &click);
        }
        // Taking a crafting result can allocate a map ID while evaluating the click.
        // Ask before staging the click as well as before committing its inventory changes.
        if session.world.container_events.is_some()
            && self.menus.active.is_craft_click(&click)
            && let Some(book) = &session.world.recipes
        {
            let pos = self
                .menus
                .station
                .unwrap_or_else(|| self.pose.pos.map(|v| v.floor() as i32));
            let recipe = self.menus.active.crafting_recipe_name(book);
            if !session.container_event(
                ContainerAction::Craft,
                pos,
                craft_click_codes(&click, creative),
                recipe.as_deref().unwrap_or_default(),
            )? {
                self.menus.active.reset_drag();
                return self.resync_click(session, &click);
            }
        }
        let mut inventory = self.inventory.clone();
        let mut active = self.menus.active.clone();
        active.set_selected(self.selected)?;
        let enchanting = self.menus.station.filter(|_| active.is_enchanting());
        let shelves = enchanting.map_or(0, |pos| Self::bookshelves(session, pos));
        if enchanting.is_some() {
            active.set_bookshelves(shelves);
        }
        let mut xp = self.experience;
        let pos = self.menus.station.unwrap_or_else(|| self.pose.pos.map(|v| v.floor() as i32));
        let smith_click = active.is_smithing()
            && click.slot == 3
            && click.input != menu::ContainerInput::QuickCraft
            && active.container()[3].is_some()
            && session.world.container_events.is_some();
        if smith_click {
            let Some((edited, _)) = session.workstation_event(
                ContainerAction::Smith, pos, craft_click_codes(&click, creative), String::new(),
                &active.container()[..3], active.container()[3].clone(), 0,
            )? else {
                self.menus.active.reset_drag();
                return self.resync_click(session, &click);
            };
            if active.container()[3] != edited {
                active.edit_smith_result(edited);
            }
        }
        let mut changes = if active.is_anvil() {
            active.click_anvil(&mut inventory, &click, creative, session.registry, &mut xp)?
        } else {
            let prepare = session.craft_preparer(pos);
            active.click_internal(
                &mut inventory,
                &click,
                creative,
                session.registry,
                session.world.recipes.as_deref(),
                None,
                if session.world.container_events.is_some() {
                    Some(&prepare)
                } else {
                    None
                },
            )?
        };
        if changes.ignored {
            return if click.prediction_valid() {
                Ok(())
            } else {
                self.resync_click(session, &click)
            };
        }

        if let Some(drag) = &changes.drag
            && (self.menus.plugin.is_some() || session.world.container_events.is_some())
        {
            // End the sequence even if a listener vetoes the whole proposal.
            self.menus.active.reset_drag();
            let decision = if self.menus.plugin.is_some() {
                self.plugin_drag_cursor(session, &active, &inventory, drag)?
            } else {
                session.publish(self);
                let mut slots = Vec::with_capacity(drag.slots.len());
                for &slot in &drag.slots {
                    let Some(Some(item)) = active.slot(slot, &inventory) else {
                        return self.resync_click(session, &click);
                    };
                    slots.push((slot as u8, item.clone()));
                }
                session.inventory_proposal(
                    ContainerAction::Drag,
                    [i32::from(active.id()), i32::from(drag.right)],
                    self.menus.active.cursor().cloned(),
                    active.cursor().cloned(),
                    slots,
                )?
            };
            let Some(cursor) = decision else {
                if self.menus.plugin.is_some() {
                    self.poll_plugin_menu(session)?;
                }
                return self.resync_click(session, &click);
            };
            active.set_plugin_cursor(cursor);
            changes.resync = true;
        }

        if smith_click {
            // SmithItemEvent can clear or change the clicked stack even when
            // the cursor cannot accept it. Correct the client's prediction.
            changes.resync = true;
        }
        if session.world.container_events.is_some()
            && let Some(pos) = self.menus.station
            && active.container() != self.menus.active.container()
            && (!smith_click || active.container()[..3] != self.menus.active.container()[..3])
        {
            let before = active.container().last().cloned();
            session.prepare_station(&mut active, pos)?;
            if active.container().last() != before.as_ref() {
                changes.resync = true;
            }
        }

        if let Some(pos) = enchanting
            && active.container() != self.menus.active.container()
        {
            session.prepare_enchanting(&mut active, pos, shelves)?;
        }

        // Prepare every drop before any owner can debit a shared slot
        // or apply a station side effect. A failed edit discards the batch.
        let drops = if changes.dropped.is_empty() {
            None
        } else {
            match self.prepare_menu_drops(session, changes.dropped.clone()) {
                Ok(batch) => Some(batch),
                Err(_) => {
                    self.menus.active.reset_drag();
                    return self.resync_click(session, &click);
                }
            }
        };
        if !changes.traded.is_empty()
            && !self.buy_trade(session, &click, &mut active, &mut inventory, &mut changes)?
        {
            self.poll_menu(session)?;
            self.resync_click(session, &click)?;
            return self.send_trades(session);
        }
        let mut furnace_awards = crate::furnace::ResultAwards::default();
        let mut edited_machine = None;
        if let Some(screen) = self.menus.horse
            && active.container() != self.menus.active.container()
            && !self.write_horse(session, screen, &active)?
        {
            self.poll_menu(session)?;
            if self.menus.horse.is_none() {
                return Ok(());
            }
            return self.resync_click(session, &click);
        }
        if let Some(boat) = &self.menus.boat
            && active.container() != self.menus.active.container()
            && !session.world.write_boat_contents(
                &session.view,
                session.slot,
                boat.id,
                self.mount_menu_reach(),
                boat.uuid,
                self.menus.active.container().to_vec(),
                active.container().to_vec(),
            )?
        {
            // Neither the staged player inventory nor the cursor may be
            // committed if another viewer or a broken boat won the race.
            self.poll_menu(session)?;
            if self.menus.boat.is_none() {
                return Ok(());
            }
            return self.resync_click(session, &click);
        }
        if let Some(combined) = &self.menus.double
            && active.container() != self.menus.active.container()
        {
            let Some(updated) = session.world.write_double_chest(
                &session.view,
                combined,
                active.container().to_vec(),
            )?
            else {
                self.poll_menu(session)?;
                return self.resync_click(session, &click);
            };
            self.menus.double = Some(updated);
        }
        if let Some(shared) = &mut self.menus.shared
            && active.container() != self.menus.active.container()
        {
            let updated = session.world.write_container(
                &session.view,
                shared.pos,
                shared.snapshot.clone(),
                active.container().to_vec(),
                changes.furnace_taken != 0,
            )?;
            let Some((snapshot, award)) = updated else {
                self.poll_menu(session)?;
                return self.resync_click(session, &click);
            };
            if active.is_brewing() || active.is_furnace() {
                edited_machine = Some((shared.pos, snapshot.clone()));
            }
            shared.snapshot = snapshot;
            furnace_awards = award;
            if changes.furnace_taken != 0
                && let Some(item) = &self.menus.active.container()[2]
            {
                session.furnace_experience(
                    shared.pos,
                    item.clone(),
                    changes.furnace_taken,
                    &mut furnace_awards,
                )?;
            }
        }
        if let Some(award) = changes.grindstone_taken {
            if self.menus.virtual_station {
                let amount = award.sample(&mut self.random);
                if amount > 0 {
                    session.world.award_experience(
                        &session.view, self.pose.pos, vec![amount],
                        crate::experience::OrbOrigin::Grindstone(session.slot.profile_id),
                    )?;
                }
            } else if !session.world.grindstone_award(
                &session.view,
                session.slot,
                self.menus.station.expect("active grindstone"),
                award,
            )? {
                return self.close_screen(session, true);
            }
        }
        let mut event_title = None;
        let mut event_slots = Vec::new();
        if changes.anvil_taken {
            use crate::random::RandomSource;
            let pos = self.menus.station.expect("active anvil");
            let mut random = self.random.clone();
            let damage = !creative && random.next_float() < 0.12;
            if !self.menus.virtual_station {
                let Some(reply) = session.world.wear_anvil(
                    &session.view, session.slot, pos, damage, active.anvil_use(),
                    Box::new(inventory.clone()), active.cursor().cloned(), self.selected,
                )? else {
                    self.poll_menu(session)?;
                    return self.resync_click(session, &click);
                };
                if !reply.menu.is_empty() || reply.cost.is_some() || reply.repair_items.is_some()
                    || reply.maximum_cost.is_some() || reply.bypass_levels.is_some() {
                    let title = reply.menu.title.clone();
                    let mut edited = active.clone();
                    let mut items = inventory.clone();
                    if edited.apply_anvil_event(&mut items, reply, creative, session.registry).is_ok()
                        && settle(edited.clone(), items.clone(), self.selected, session.registry, |_, _| {})?.is_some()
                    {
                        active = edited;
                        event_slots = self.hidden_event_slots(&items);
                        inventory = items;
                        changes.resync = true;
                        event_title = title;
                    }
                }
            }
            self.random = random;
            self.experience = xp;
        }
        if let Some(screen) = &mut self.menus.ender {
            let Some(revision) = self.ender.commit(screen.revision, active.container()) else {
                self.poll_menu(session)?;
                return self.resync_click(session, &click);
            };
            screen.revision = revision;
        }
        if self.menus.plugin.is_some() && !self.commit_plugin_click(session, &active)? {
            self.poll_plugin_menu(session)?;
            return self.resync_click(session, &click);
        }
        if let Some(drops) = drops {
            drops.publish(changes.dropped.len());
        }
        // A forced offhand send doesn't update InventoryMenu.remoteSlots.
        // The next container poll publishes actual changes independently.
        self.menus.queue_equipment(&self.inventory, &inventory);
        self.inventory = inventory;
        let loom_selection = self.menus.active.loom_selection();
        let selection = self.menus.active.stonecutter_selection();
        let smithing_error = self.menus.active.smithing_error();
        let previous_cost = self.menus.active.anvil_cost();
        let previous = self.menus.active.enchanting_data();
        let merchant_changed =
            active.trader().is_some() && active.container() != self.menus.active.container();
        let purchases = self
            .menus
            .active
            .trader()
            .filter(|_| !changes.traded.is_empty())
            .map(|m| (m.offers.clone(), self.menus.active.cursor().is_none()));
        self.menus.active = active;
        if let Some(title) = event_title {
            self.apply_event_title(session, title)?;
        }
        if session.player_details {
            session.publish(self);
        }
        if changes.brewed_potion {
            self.advance_event(session, crate::advancements::Event::Brew, "")?;
        }
        if let Some((offers, empty_cursor)) = purchases {
            self.award_trades(session, &click, &offers, empty_cursor, &changes.traded)?;
            self.send_trades(session)?;
        } else if merchant_changed {
            self.trade_feedback(session)?;
        }
        if let Some(cue) = changes.bundle_sound
            && let Some(id) = session.registry.id("minecraft:sound_event", cue)
        {
            use crate::random::RandomSource;
            let (volume, pitch) = if cue == "minecraft:item.bundle.insert_fail" {
                (1., 1.)
            } else {
                (0.8, 0.8 + self.random.next_float() * 0.4)
            };
            session.world.effects.sound_at(
                self.pose.pos,
                id,
                crate::protocol::sound::PLAYERS,
                volume,
                pitch,
                Some(session.slot.id),
            );
        }
        if loom_selection != self.menus.active.loom_selection() {
            session
                .conn
                .send(menu::SET_DATA, &self.menus.active.loom_data_packet()?)?;
        }
        if let Some(recipe) = &changes.station_recipe {
            self.award_recipes(session, std::iter::once(recipe.as_str()))?;
            self.advance_event(session, crate::advancements::Event::Craft, recipe)?;
            if self.menus.active.is_smithing()
                && let Some(pos) = self.menus.station
            {
                // SmithingMenu.onTake uses LevelEvent.SOUND_SMITHING_TABLE_USED.
                session.world.effects.level_event(pos, 1044);
            }
        }
        if changes.loom_taken
            || changes.cartography_taken
            || (changes.station_recipe.is_some() && self.menus.active.is_stonecutter())
        {
            let cue = if changes.cartography_taken {
                "minecraft:ui.cartography_table.take_result"
            } else if changes.loom_taken {
                "minecraft:ui.loom.take_result"
            } else {
                "minecraft:ui.stonecutter.take_result"
            };
            let now = session.level_time.game_time();
            if self.menus.last_station_sound != now
                && let Some(sound) = session.registry.id("minecraft:sound_event", cue)
            {
                let pos = self.menus.station.expect("active station");
                session.world.effects.block_sound(pos, sound, 1., 1., None);
                self.menus.last_station_sound = now;
            }
        }
        if selection != self.menus.active.stonecutter_selection() {
            session.conn.send(
                menu::SET_DATA,
                &self.menus.active.stonecutter_data_packet()?,
            )?;
        }
        if smithing_error != self.menus.active.smithing_error() {
            session
                .conn
                .send(menu::SET_DATA, &self.menus.active.smithing_error_packet()?)?;
        }
        if previous_cost != self.menus.active.anvil_cost() {
            session
                .conn
                .send(menu::SET_DATA, &self.menus.active.anvil_cost_packet()?)?;
        }
        if changes.anvil_taken && !creative {
            session
                .conn
                .send(crate::experience::SET_EXPERIENCE, &self.experience.packet())?;
        }
        if previous.is_some() {
            self.update_offers(session, previous)?;
        }
        if let Some(([x, y, z], snapshot)) = edited_machine {
            let timers = if self.menus.active.is_brewing() {
                snapshot.brewing_stand(x, y, z, session.registry)?.data()
            } else {
                snapshot.furnace(x, y, z, session.registry)?.data()
            };
            self.update_timers(session, timers)?;
        }
        for item in changes.paid_crafts {
            session.workstation_event(
                ContainerAction::ItemCrafted, pos, [0; 2], String::new(), &[], Some(item), 0,
            )?;
        }
        for (key, count) in &changes.crafted_items {
            self.stats
                .increment(session, statistics::CRAFTED, key, *count);
        }
        session.world.award_experience(
            &session.view,
            self.pose.pos,
            furnace_awards.points,
            crate::experience::OrbOrigin::Furnace(Some(session.slot.profile_id)),
        )?;
        if !furnace_awards.recipes.is_empty() {
            self.award_recipes(session, furnace_awards.recipes.iter().map(String::as_str))?;
        }
        // Replay slotChangedCraftingGrid only once the click is committed.
        // CraftItemEvent then forces the menu and personal offhand before
        // handleContainerClick applies the client's predicted hashes.
        let mut awards = changes.crafted.iter().peekable();
        for (i, item) in changes.crafting_previews.iter().enumerate() {
            // ResultSlot.checkTakeAchievements runs before removing the
            // first ingredient, but never for previews or creative clones.
            if let Some((_, recipe)) = awards.next_if(|(index, _)| *index == i) {
                self.award_recipes(session, std::iter::once(recipe.as_str()))?;
                self.advance_event(session, crate::advancements::Event::Craft, recipe)?;
            }
            let packet = self
                .menus
                .active
                .crafting_slot_sync(item.as_ref(), session.registry)?;
            session.conn.send(menu::SET_SLOT, &packet)?;
        }
        if changes.craft_event {
            self.sync_contents(session)?;
            self.sync_inventory_hand(session, 40, self.blocking_sword() == Some(40))?;
        }
        if changes.resync {
            self.resync_click(session, &click)?;
            if (changes.craft_event || !changes.crafting_previews.is_empty()) && click.button != 40
            {
                self.sync_inventory_hand(session, 40, self.blocking_sword() == Some(40))?;
            }
        } else {
            let blocking = self.blocking_sword();
            for index in changes.corrections {
                let packet = self.menus.active.slot_sync_blocking(
                    index,
                    &self.inventory,
                    session.registry,
                    blocking,
                )?;
                session.conn.send(menu::SET_SLOT, &packet)?;
            }
            if changes.correct_cursor {
                session.conn.send(
                    menu::SET_CURSOR_ITEM,
                    &self.menus.active.cursor_sync(session.registry)?,
                )?;
            }
        }
        self.sync_hidden_event_slots(session, event_slots)?;
        if click.button == 40 && self.menus.active.id() != 0 {
            // ServerGamePacketListenerImpl.handleContainerClick sends
            // InventoryMenu slot 45 after corrections even if F did nothing.
            self.sync_inventory_hand(session, 40, self.blocking_sword() == Some(40))?;
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn hidden_inventory_updates_keep_their_own_state_across_screens() -> io::Result<()> {
    let registry = &RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut menus = Containers {
        active: Menu::inventory_at(32767),
        ..Containers::default()
    };
    let mut inventory: Inventory = std::array::from_fn(|_| None);
    inventory[36] = Some(Item::new("iron_boots", 1)?);
    inventory[39] = Some(Item::new("iron_helmet", 1)?);
    inventory[40] = Some(Item::new("oak_log", 1)?);
    menus.return_to_inventory();
    menus.active = Menu::workbench(7)?;
    menus.active.full_sync(&inventory, registry)?;
    let cleared = std::array::from_fn(|_| None);
    menus.queue_equipment(&inventory, &cleared);
    assert_eq!(menus.hidden_preview(&cleared, registry)?, [0, 0, 0, 0, 0]);
    let mut packets = Vec::new();
    menus.broadcast_equipment(&cleared, registry, |packet| {
        packets.push(packet.to_vec());
        Ok(())
    })?;
    assert_eq!(
        packets,
        [[0, 1, 0, 5, 0], [0, 2, 0, 8, 0], [0, 3, 0, 45, 0]]
    );
    assert_eq!(menus.active.state_id(), 1);
    menus.return_to_inventory();
    assert_eq!(
        menus.active.slot_sync(0, &cleared, registry)?,
        [0, 4, 0, 0, 0]
    );
    Ok(())
}

#[cfg(test)]
pub(super) fn with_menu_session(
    settings: &PlaySettings,
    test: impl FnOnce(&mut Player, &mut Session<'_>) -> io::Result<()>,
) -> io::Result<()> {
    with_menu_fixture(settings, |_, _, _| Ok(()), test)
}

#[cfg(test)]
fn with_menu_fixture(
    settings: &PlaySettings,
    prepare: impl FnOnce(&World, &RegistrySnapshot, &std::path::Path) -> io::Result<()>,
    test: impl FnOnce(&mut Player, &mut Session<'_>) -> io::Result<()>,
) -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::assets_path::resolve(
        crate::registry::VANILLA_SNAPSHOT,
    ))?);
    let (mut world, executor) = World::configured(root.path(), settings)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    prepare(&world, &registry, root.path())?;
    let time = time::Time::start(root.path(), &registry, &world, None)?;
    let roster = Roster::default();
    let profile = Profile {
        id: [7; 16],
        name: "InventoryTest".into(),
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let (view, _) = world.watch(world.spawn().chunk())?;
    let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, settings, view);
    let mut player = Player {
        pose: world.spawn(),
        waiting: false,
        ..Player::default()
    };
    if settings.player_details {
        player.refresh_effect_invisibility();
        slot.attach_ender(&world, &player.ender);
        session.publish(&player);
    }
    test(&mut player, &mut session)?;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn loom_button_resyncs_vetoes_and_applies_only_selectable_replacements() -> io::Result<()> {
    let (send, receive) = std::sync::mpsc::channel();
    let replacement = Arc::new(std::sync::OnceLock::<String>::new());
    let settings = PlaySettings {
        paper_events: crate::play::PaperEvents {
            loom_select: Some(Arc::new({
                let replacement = replacement.clone();
                let calls = Mutex::new(0);
                move |_, proposed| {
                    send.send(proposed.to_owned()).unwrap();
                    let mut calls = calls.lock().unwrap();
                    *calls += 1;
                    match *calls {
                        1 => None,
                        2 => Some("minecraft:flower".into()),
                        _ => replacement.get().cloned(),
                    }
                }
            })),
            ..Default::default()
        },
        ..Default::default()
    };
    with_menu_session(&settings, |player, session| {
        let patterns = Arc::new(crate::loom::Patterns::load(session.registry)?);
        let mut loom = Menu::loom(7, patterns)?;
        player.inventory[9] = Some(Item::new("white_banner", 1)?);
        player.inventory[10] = Some(Item::new("red_dye", 1)?);
        for slot in 4..=5 {
            let click = Click::new(
                7,
                loom.state_id().into(),
                slot,
                0,
                menu::ContainerInput::QuickMove,
            );
            loom.click(&mut player.inventory, &click, false, session.registry)?;
        }
        let original = loom.loom_options()[0].clone();
        replacement.set(loom.loom_options()[1].clone()).unwrap();
        assert!(!loom.loom_options().iter().any(|key| key == "minecraft:flower"));
        assert!(loom.select_loom(0)?);
        let selection = loom.loom_selection();
        let result = loom.container()[3].clone();
        player.menus.active = loom;
        player.handle_button(session, &[7, 127])?;
        assert!(receive.try_recv().is_err());
        for _ in 0..2 {
            let state = player.menus.active.state_id();
            player.handle_button(session, &[7, 0])?;
            assert_eq!(player.menus.active.loom_selection(), selection);
            assert_eq!(player.menus.active.container()[3], result);
            assert_ne!(player.menus.active.state_id(), state);
        }
        player.handle_button(session, &[7, 0])?;
        assert_eq!(player.menus.active.loom_selection(), Some(1));
        let layers = player.menus.active.container()[3].as_ref().unwrap().banner_patterns()?;
        assert_eq!(&layers[0].pattern, replacement.get().unwrap());
        assert_eq!(receive.try_iter().collect::<Vec<_>>(), vec![original; 3]);
        Ok(())
    })
}

#[test]
fn stonecutter_button_veto_and_replacement_use_authoritative_selection() -> io::Result<()> {
    let (send, receive) = std::sync::mpsc::channel();
    let replies = Arc::new(Mutex::new(std::collections::VecDeque::new()));
    let settings = PlaySettings {
        paper_events: crate::play::PaperEvents {
            stonecutter_select: Some(Arc::new({
                let replies = replies.clone();
                move |actor, key| {
                    send.send((actor.id, key.to_owned())).unwrap();
                    replies.lock().unwrap().pop_front().unwrap()
                }
            })),
            ..Default::default()
        },
        ..Default::default()
    };
    with_menu_session(&settings, |player, session| {
        let tables = crate::stonecutter::Stonecutters::load(
            crate::assets_path::resolve(crate::stonecutter::VANILLA_STONECUTTER),
            session.registry,
        )?;
        let mut cutter = Menu::stonecutter(7, Arc::new(tables))?;
        player.inventory[9] = Some(Item::new("stone", 1)?);
        let input = Click::new(7, i32::from(cutter.state_id()), 2, 0, menu::ContainerInput::QuickMove);
        cutter.click(&mut player.inventory, &input, false, session.registry)?;
        let choices = cutter.stonecutter_options().to_vec();
        assert!(choices.len() >= 3);
        assert!(cutter.select_stonecutter(1));
        player.menus.active = cutter;
        replies.lock().unwrap().extend([
            None,
            Some(choices[2].recipe.clone()),
            Some("minecraft:unavailable_recipe".into()),
        ]);

        player.handle_button(session, &[7, 1])?;
        player.handle_button(session, &[7, 127])?;
        assert!(receive.try_recv().is_err());
        let state = player.menus.active.state_id();
        player.handle_button(session, &[7, 0])?;
        assert_ne!(player.menus.active.state_id(), state);
        assert_eq!(player.menus.active.stonecutter_selection(), Some(1));
        assert_eq!(player.menus.active.container()[1].as_ref(), Some(&choices[1].result));
        player.handle_button(session, &[7, 0])?;
        assert_eq!(player.menus.active.stonecutter_selection(), Some(2));
        assert_eq!(player.menus.active.container()[1].as_ref(), Some(&choices[2].result));
        player.handle_button(session, &[7, 0])?;
        assert_eq!(player.menus.active.stonecutter_selection(), Some(0));
        assert_eq!(player.menus.active.container()[1].as_ref(), Some(&choices[0].result));
        assert_eq!(
            receive.try_iter().collect::<Vec<_>>(),
            vec![(session.slot.id, choices[0].recipe.clone()); 3]
        );
        Ok(())
    })
}

#[test]
fn workstation_proposals_carry_inputs_edits_and_smith_veto() -> io::Result<()> {
    use ContainerAction::*;
    let settings = PlaySettings {
        container_events: Some(Arc::new(|event| {
            assert!(event.player.is_some());
            event.edit_changes(|change| {
                let machine = &mut change.machine;
                assert_eq!(machine.inputs.len(), machine.total as usize);
                assert_eq!(machine.results.len(), 1);
                match event.action {
                    PrepareCraft | PrepareAnvil | PrepareSmithing | PrepareGrindstone | PrepareResult => {
                        machine.results[0].clone_from(&machine.inputs[0]);
                        machine.value = 2;
                    }
                    Smith => return false,
                    ItemCrafted => assert!(machine.inputs.is_empty()),
                    _ => panic!("unexpected workstation event"),
                }
                true
            })
        })),
        ..Default::default()
    };
    with_menu_session(&settings, |_, session| {
        let output = Some(Item::new("diamond", 1)?);
        let send = |action, inputs: &[Option<Item>]| {
            session.workstation_event(action, [0; 3], [0; 2], String::new(), inputs, output.clone(), 4)
        };
        for (action, count) in [
            (PrepareCraft, 4), (PrepareCraft, 9), (PrepareAnvil, 2), (PrepareSmithing, 3),
            (PrepareGrindstone, 2), (PrepareResult, 1),
        ] {
            let mut inputs = vec![None; count];
            assert_eq!(send(action, &inputs)?, Some((None, 2)));
            inputs[0] = Some(Item::new("stone", 1)?);
            assert_eq!(send(action, &inputs)?, Some((inputs[0].clone(), 2)));
        }
        assert!(send(Smith, &[None, None, None])?.is_none());
        assert_eq!(send(ItemCrafted, &[])?, Some((output.clone(), 4)));
        Ok(())
    })
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn container_events_cancel_open_and_notify_close_at_the_same_position() -> io::Result<()> {
    let (send, receive) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        container_events: Some(Arc::new(move |event| {
            send.send((
                event.action,
                event.player,
                event.world,
                event.pos,
                event.aux1,
                event.metadata.to_owned(),
            ))
            .unwrap();
            event.metadata != "Blocked"
        })),
        ..PlaySettings::default()
    };
    with_menu_session(&settings, |player, session| {
        let pos = [-3, 72, 19];
        let id = player.menus.next_id;
        let cursor = Item::new("stone", 3)?;
        player.menus.active.set_plugin_cursor(Some(cursor.clone()));
        assert!(!player.prepare_inventory_open(
            session,
            &Menu::workbench(id)?,
            pos,
            "Blocked",
            "WORKBENCH"
        )?);
        assert_eq!(player.menus.active.id(), 0);
        assert_eq!(player.menus.next_id, id);
        assert_eq!(player.menus.cursor(), Some(&cursor));
        assert!(player.prepare_inventory_open(
            session,
            &Menu::workbench(id)?,
            pos,
            "Crafting",
            "WORKBENCH"
        )?);
        player.menus.active = Menu::workbench(id)?;
        player.close_screen(session, false)?;
        assert_eq!(
            receive.try_iter().collect::<Vec<_>>(),
            [
                (ContainerAction::Open, "Blocked"),
                (ContainerAction::Open, "Crafting"),
                (ContainerAction::Close, "Crafting"),
            ]
            .map(|(action, title)| (
                action,
                Some(session.slot.id),
                session.world.dimension(),
                pos,
                i32::from(id),
                title.to_owned()
            ))
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn full_chest_pickup_failed_throw_and_close_preserve_the_stack() -> io::Result<()> {
    with_menu_session(&PlaySettings::default(), |player, session| {
        let stack = Item::new("diamond", 3)?;
        player.inventory[..36].fill(Some(Item::new("stone", 64)?));
        let before = player.inventory.clone();
        player.menus.active = Menu::chest(7, 1, vec![Some(stack.clone())])?;

        // An out-of-range ID with the same low byte must not address the chest.
        player.handle_click(session, &[0x87, 2, 0, 0, 0, 0, 0, 0, 0])?;
        player.handle_close(session, &[0x87, 2])?;
        player.handle_button(session, &[255, 255, 255, 255, 15, 0])?;
        assert_eq!(player.menus.active.id(), 7);
        assert!(player.menus.active.cursor().is_none());
        assert_eq!(player.menus.active.container()[0].as_ref(), Some(&stack));

        player.handle_click(session, &[7, 0, 0, 0, 0, 0, 0, 0])?;
        assert_eq!(player.menus.active.cursor(), Some(&stack));
        assert!(player.menus.active.container()[0].is_none());
        assert_eq!(player.inventory, before);
        assert_eq!(player.settled_inventory(session.registry)?, before);

        let state = player.menus.active.state_id();
        let [hi, lo] = menu::OUTSIDE.to_be_bytes();
        let mut drag_start = vec![7];
        put_varint(&mut drag_start, usize::from(state));
        drag_start.extend([hi, lo, 0, 5, 129, 1]);
        for index in 0..129i16 {
            drag_start.extend(index.to_be_bytes());
            drag_start.push(0);
        }
        drag_start.push(0);
        player.handle_click(session, &drag_start)?;
        assert_ne!(player.menus.active.state_id(), state);
        player.handle_click(session, &[7, 0, 0, 0, 1, 5, 0, 0])?;
        player.handle_click(session, &[7, 0, hi, lo, 2, 5, 0, 0])?;
        assert_eq!(player.menus.active.cursor(), Some(&stack));
        assert!(player.menus.active.container()[0].is_none());

        let pos = player.pose.pos;
        let center = session.view.center;
        player.pose.pos[0] += 4096.;
        player.handle_click(session, &[7, 0, hi, lo, 0, 0, 0, 0])?;
        assert_eq!(player.menus.active.cursor(), Some(&stack));
        assert!(session.world.drops(center, 0).items.is_empty());

        player.pose.pos = pos;
        player.handle_close(session, &[7])?;
        assert_eq!(player.menus.active.id(), 0);
        assert!(player.menus.active.cursor().is_none());
        assert!(player.menus.close_overflow.is_empty());
        assert_eq!(player.inventory, before);
        let drops = session.world.drops(center, 0).items;
        assert_eq!(drops.len(), 1);
        assert_eq!(drops.values().next().unwrap().item(), Some(&stack));
        Ok(())
    })
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn beacon_selection_recovers_from_closed_menu_and_missing_payment() -> io::Result<()> {
    with_menu_session(&PlaySettings::default(), |player, session| {
        let before = player.inventory.clone();
        let unknown = [1, 255, 255, 255, 255, 15, 0];
        player.select_beacon(session, &unknown)?;
        assert_eq!(player.menus.active.id(), 0);
        assert_eq!(player.inventory, before);

        let [x, y, z] = player.pose.pos.map(|v| v.floor() as i32);
        let pos = [x + 1, y, z];
        assert!(session.world.set_block(
            &session.view,
            pos,
            BlockState::new(crate::chunk::BEACON),
        )?);
        player.menus.active = Menu::beacon(7)?;
        player.menus.station = Some(pos);
        player.select_beacon(session, &[0, 0])?;
        assert_eq!(player.menus.active.id(), 7);
        assert_ne!(player.menus.active.state_id(), 0);
        assert!(player.menus.active.beacon_payment().is_none());
        assert_eq!(player.inventory, before);

        let payment = Item::new("diamond", 1)?;
        player
            .menus
            .active
            .set_beacon_payment(Some(payment.clone()));
        player.select_beacon(session, &unknown)?;
        assert_eq!(player.menus.active.beacon_payment(), Some(&payment));
        assert_eq!(player.inventory, before);
        Ok(())
    })
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn rejected_creative_stack_proposals_leave_the_current_slot_intact() -> io::Result<()> {
    with_menu_session(&PlaySettings::default(), |player, session| {
        let item = |name| session.registry.id("minecraft:item", name).unwrap() as usize;
        let component = |name| {
            session
                .registry
                .id("minecraft:data_component_type", name)
                .unwrap() as usize
        };
        let stone = item("minecraft:stone");
        let apple = item("minecraft:apple");
        let stack_size = component("minecraft:max_stack_size");
        let food = component("minecraft:food");
        let original = Some(Item::new("diamond", 3)?);
        player.inventory[0] = original.clone();
        let mut duplicate_add = vec![2, 0];
        for _ in 0..2 {
            put_varint(&mut duplicate_add, stack_size);
            duplicate_add.extend([1, 32]);
        }
        let mut duplicate_remove = vec![0, 2];
        put_varint(&mut duplicate_remove, food);
        put_varint(&mut duplicate_remove, food);
        let mut invalid_value = vec![1, 0];
        put_varint(&mut invalid_value, stack_size);
        invalid_value.extend([1, 0]);

        for (id, patch) in [
            (u32::MAX as usize, vec![0, 0]),
            (stone, duplicate_add),
            (apple, duplicate_remove),
            (stone, invalid_value),
        ] {
            let mut body = vec![0, 36, 1];
            put_varint(&mut body, id);
            body.extend(patch);
            player.creative_slot(&body, session)?;
            assert_eq!(player.inventory[0], original);
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn native_personal_hotbar_pre_click_cancel_split_deposit_and_cursor_write() -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    let veto = AtomicBool::new(true);
    let settings = PlaySettings {
        player_details: true,
        controls: Some(Arc::new(move |_, event| {
            let mut reply = ControlReply::default();
            if let PlayerControl::InventoryClick {
                id: 0,
                slot,
                button,
                mode,
                clicked,
                cursor,
            } = event
            {
                tx.send((slot, button, mode, clicked, cursor)).unwrap();
                reply.cancelled = veto.swap(false, Ordering::Relaxed);
            }
            reply
        })),
        ..Default::default()
    };
    with_menu_session(&settings, |player, session| {
        let id = session.slot.id;
        let owner = session.slot.roster.entities();
        let view = || owner.plugin_menu_snapshot(id, false).unwrap();
        let stack = |n| Some(Item::new("diamond", n).unwrap());
        player.abilities.mode = GameMode::Survival;
        player.inventory[0] = stack(5);
        session.publish(player);
        for (raw, button, before, cursor, after) in [
            (36, 0, stack(5), None, None),
            (36, 0, stack(5), None, stack(5)),
            (37, 0, None, stack(5), None),
            (37, 1, stack(5), None, stack(3)),
        ] {
            player.handle_click(session, &[0, 0, 0, raw, button, 0, 0, 0])?;
            assert_eq!(
                rx.try_recv().unwrap(),
                (i32::from(raw), button, 0, before, cursor)
            );
            assert_eq!(view().cursor, after);
        }
        assert_eq!(player.inventory[1], stack(2));
        let token = view().token;
        assert_eq!(owner.plugin_menu_cursor(id, token, stack(4)), Some(true));
        assert_eq!(view().cursor, stack(4));
        player.poll_commands(session)?;
        assert_eq!(player.menus.cursor(), stack(4).as_ref());
        player.handle_close(session, &[0])?;
        assert_eq!(view().cursor, None);
        assert_eq!(owner.plugin_menu_cursor(id, token, stack(1)), Some(false));
        // Close merges with the remainder before looking for empty slots.
        assert_eq!(player.inventory[1], stack(6));
        Ok(())
    })
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn native_chest_close_payload_distinguishes_client_plugin_and_disconnect() -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    let settings = PlaySettings {
        player_details: true,
        container_events: Some(Arc::new(move |event| {
            if event.action == ContainerAction::Close {
                tx.send((event.aux1, event.aux2)).unwrap();
            }
            true
        })),
        ..Default::default()
    };
    with_menu_session(&settings, |player, session| {
        for reason in [
            CloseReason::Player,
            CloseReason::Plugin,
            CloseReason::CantUse,
        ] {
            let id = player.menus.next_id;
            let menu = Menu::chest(id, 3, vec![])?;
            assert!(player.prepare_inventory_open(
                session,
                &menu,
                [40, 67, 40],
                "Storage",
                "CHEST"
            )?);
            player.menus.active = menu;
            player.sync_contents(session)?;
            player.handle_close(session, &[id + 1])?;
            assert!(rx.try_recv().is_err());
            match reason {
                CloseReason::Player => player.handle_close(session, &[id])?,
                CloseReason::Plugin => player.close_plugin_menu(session, 0)?,
                _ => player.release_openers(session)?,
            }
            assert_eq!(rx.try_recv().unwrap(), (i32::from(id), reason as i32));
            assert!(rx.try_recv().is_err());
            let view = session
                .slot
                .roster
                .entities()
                .plugin_menu_snapshot(session.slot.id, false);
            assert_eq!(view.unwrap().window, 0);
        }
        Ok(())
    })
}

#[cfg(test)]
mod inventory_event_tests {
    use super::*;

    fn stone(count: u8) -> Item {
        Item::new("stone", count).unwrap()
    }

    fn event(action: ContainerAction, slot: i32) -> ContainerEvent<'static> {
        ContainerEvent {
            action,
            player: Some(42),
            world: BuiltinDimension::Overworld,
            pos: [0; 3],
            aux1: slot,
            aux2: 0,
            metadata: "",
        }
    }

    #[test]
    fn creative_proposal_distinguishes_veto_clear_and_replacement() {
        let creative = event(ContainerAction::Creative, 36);
        let clear: ContainerEvents = Arc::new(|e| {
            e.edit_inventory(|old, next, slots| {
                assert_eq!(old, Some(&stone(1)));
                assert_eq!(next, Some(&stone(2)));
                assert!(slots.is_empty());
                Some(None)
            })
        });
        assert_eq!(
            creative.propose(&clear, Some(stone(1)), Some(stone(2)), vec![]),
            Some(None)
        );
        let deny: ContainerEvents = Arc::new(|e| e.edit_inventory(|_, _, _| None));
        assert_eq!(creative.propose(&deny, Some(stone(2)), None, vec![]), None);
        let replace: ContainerEvents =
            Arc::new(|e| e.edit_inventory(|_, _, _| Some(Some(stone(3)))));
        assert_eq!(
            creative.propose(&replace, None, Some(stone(1)), vec![]),
            Some(Some(stone(3)))
        );
        assert!(!creative.edit_inventory(|_, _, _| panic!("event already finished")));
    }

    #[test]
    fn drag_cursor_edits_are_scoped_to_the_owner_callback() {
        let drag = event(ContainerAction::Drag, 7);
        let handler: ContainerEvents = Arc::new(|e| {
            let nested = event(ContainerAction::Creative, 36);
            let deny: ContainerEvents = Arc::new(|_| false);
            assert_eq!(nested.propose(&deny, None, Some(stone(9)), vec![]), None);
            e.edit_inventory(|old, next, slots| {
                assert_eq!(old, Some(&stone(5)));
                assert_eq!(next, Some(&stone(1)));
                assert_eq!(slots, [(0, stone(2)), (30, stone(2))]);
                Some(None)
            })
        });
        assert_eq!(
            drag.propose(
                &handler,
                Some(stone(5)),
                Some(stone(1)),
                vec![(0, stone(2)), (30, stone(2))]
            ),
            Some(None)
        );
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn native_click_veto_prevents_top_pickup_and_outside_drop() -> io::Result<()> {
        let (tx, rx) = mpsc::channel();
        let settings = PlaySettings {
            controls: Some(Arc::new(move |_, event| {
                if let PlayerControl::InventoryClick {
                    id,
                    slot,
                    clicked,
                    cursor,
                    ..
                } = event
                {
                    tx.send((id, slot, clicked, cursor)).unwrap();
                }
                ControlReply {
                    cancelled: true,
                    ..Default::default()
                }
            })),
            ..Default::default()
        };
        with_menu_session(&settings, |player, session| {
            player.abilities.mode = GameMode::Survival;
            player.menus.active = Menu::chest(7, 1, vec![Some(stone(3))])?;
            player.handle_click(session, &[7, 0, 0, 0, 0, 0, 0, 0])?;
            assert_eq!(rx.try_recv().unwrap(), (7, 0, Some(stone(3)), None));
            assert_eq!(player.menus.active.container()[0], Some(stone(3)));
            assert!(player.menus.active.cursor().is_none());
            let [hi, lo] = menu::OUTSIDE.to_be_bytes();
            for window in [7, 0] {
                if window == 0 {
                    player.menus.active = Menu::inventory();
                }
                player.menus.active.set_plugin_cursor(Some(stone(5)));
                player.handle_click(session, &[window, 0, hi, lo, 1, 0, 0, 0])?;
                assert_eq!(
                    rx.try_recv().unwrap(),
                    (u64::from(window), -999, None, Some(stone(5)))
                );
                assert_eq!(player.menus.active.cursor(), Some(&stone(5)));
                assert!(session.world.drops(session.view.center, 0).items.is_empty());
            }
            Ok(())
        })
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn native_drag_veto_then_replacement_is_atomic_across_both_inventories() -> io::Result<()> {
        let (tx, rx) = mpsc::channel();
        let veto = AtomicBool::new(true);
        let settings = PlaySettings {
            player_details: true,
            container_events: Some(Arc::new(move |event| {
                if event.action != ContainerAction::Drag {
                    return true;
                }
                event.edit_inventory(|old, next, slots| {
                    tx.send((
                        event.aux1,
                        event.aux2,
                        old.cloned(),
                        next.cloned(),
                        slots.to_vec(),
                    ))
                    .unwrap();
                    (!veto.fetch_xor(true, Ordering::Relaxed)).then(|| Some(stone(2)))
                })
            })),
            ..Default::default()
        };
        with_menu_session(&settings, |player, session| {
            player.abilities.mode = GameMode::Survival;
            for (id, first, last, mode) in [(0, 9, 45, 0), (7, 0, 35, 4)] {
                player.menus.active = if id == 0 {
                    Menu::inventory()
                } else {
                    Menu::hopper(id, vec![None; 5])?
                };
                player.menus.active.set_plugin_cursor(Some(stone(5)));
                let before = player.inventory.clone();
                for denied in [true, false] {
                    let [hi, lo] = menu::OUTSIDE.to_be_bytes();
                    for (h, l, step) in [(hi, lo, 0), (0, first, 1), (0, last, 1), (hi, lo, 2)] {
                        player.handle_click(session, &[id, 0, h, l, mode + step, 5, 0, 0])?;
                    }
                    let count = if mode == 0 { 2 } else { 1 };
                    assert_eq!(
                        rx.try_recv().unwrap(),
                        (
                            i32::from(id),
                            i32::from(mode >> 2),
                            Some(stone(5)),
                            Some(stone(5 - count * 2)),
                            vec![(first, stone(count)), (last, stone(count))]
                        )
                    );
                    assert!(rx.try_recv().is_err());
                    assert!(!player.menus.active.dragging());
                    if denied {
                        assert_eq!(player.inventory, before);
                        assert_eq!(player.menus.active.cursor(), Some(&stone(5)));
                        assert!(player.menus.active.container().iter().all(Option::is_none));
                    } else {
                        assert_eq!(player.menus.active.cursor(), Some(&stone(2)));
                        for raw in [first, last] {
                            assert_eq!(
                                player.menus.active.slot(raw as usize, &player.inventory),
                                Some(&Some(stone(count)))
                            );
                        }
                    }
                }
            }
            Ok(())
        })
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn creative_slot_veto_insert_clear_replace_and_skip_unchanged() -> io::Result<()> {
        let (tx, rx) = mpsc::channel();
        let settings = PlaySettings {
            container_events: Some(Arc::new(move |event| {
                if event.action != ContainerAction::Creative {
                    return true;
                }
                event.edit_inventory(|old, next, _| {
                    tx.send((event.aux1, old.cloned(), next.cloned())).unwrap();
                    match next.map(|stack| stack.count) {
                        Some(2) => Some(Some(stone(3))),
                        Some(4) => Some(None),
                        _ => None,
                    }
                })
            })),
            ..Default::default()
        };
        with_menu_session(&settings, |player, session| {
            player.abilities.mode = GameMode::Creative;
            player.inventory[0] = Some(stone(1));
            let id = session
                .registry
                .id("minecraft:item", "minecraft:stone")
                .unwrap();
            for (count, expected) in [(1, 1), (5, 1), (0, 1), (2, 3), (4, 0)] {
                let mut packet = vec![0, 36, count];
                if count != 0 {
                    put_varint(&mut packet, id as usize);
                    packet.extend([0, 0]);
                }
                let old = player.inventory[0].clone();
                player.creative_slot(&packet, session)?;
                if count != 1 {
                    assert_eq!(
                        rx.try_recv().unwrap(),
                        (36, old, (count > 0).then(|| stone(count)))
                    );
                }
                assert!(rx.try_recv().is_err());
                assert_eq!(player.inventory[0], (expected > 0).then(|| stone(expected)));
            }
            Ok(())
        })
    }
}

#[test]
fn opening_title_preserves_specialized_screen_ids_and_is_single_use() -> io::Result<()> {
    let mut player = Player::default();
    let title = crate::nbt::write_network(&crate::nbt::Tag::String("Savings".into())).unwrap();
    player.menus.title_override = Some(title.clone());
    let packet = vec![5, 129, 1, 8, 0, 1, b'A'];
    assert_eq!(
        player.opening_packet(packet.clone())?,
        [&packet[..3], &title].concat()
    );
    assert_eq!(player.opening_packet(packet.clone())?, packet);
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn replacement_closes_before_beacon_candidate_and_veto_leaves_inventory() -> io::Result<()> {
    let players = Arc::new(std::sync::OnceLock::<PlayerEntities>::new());
    let lookup = players.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        player_details: true,
        container_events: Some(Arc::new(move |event| {
            let current = lookup.get().unwrap();
            let id = event.player.unwrap();
            let opening = event.action == ContainerAction::Open;
            let view = current.plugin_menu_snapshot(id, opening).unwrap();
            tx.send((event.action, view.kind, view.top.len(), event.aux2))
                .unwrap();
            if opening {
                assert_eq!(current.plugin_menu_snapshot(id, false).unwrap().window, 0);
                assert!(event.edit_changes(|change| {
                    change.title = Some(vec![8, 0, 1, b'B']);
                    true
                }));
            }
            view.kind != "BEACON"
        })),
        ..Default::default()
    };
    with_menu_session(&settings, |player, session| {
        let owner = players.get_or_init(|| session.slot.roster.entities());
        let pos = [40, 68, 40];
        let first = Menu::workbench(1)?;
        assert!(player.prepare_inventory_open(session, &first, pos, "Workbench", "WORKBENCH")?);
        assert_eq!(
            player.menus.title_override.as_deref(),
            Some(&[8, 0, 1, b'B'][..])
        );
        player.menus.active = first;
        player.sync_contents(session)?;
        assert!(!player.prepare_inventory_open(
            session,
            &Menu::beacon(2)?,
            pos,
            "Beacon",
            "BEACON"
        )?);
        assert_eq!(player.menus.active.id(), 0);
        assert!(owner.plugin_menu_snapshot(session.slot.id, true).is_none());
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [
                (ContainerAction::Open, "WORKBENCH", 10, 0),
                (
                    ContainerAction::Close,
                    "WORKBENCH",
                    10,
                    CloseReason::Replaced as i32
                ),
                (ContainerAction::Open, "BEACON", 1, 0)
            ]
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn furnace_extraction_edits_each_recipe_roll_including_zero() -> io::Result<()> {
    let settings = PlaySettings {
        container_events: Some(Arc::new(|event| {
            assert_eq!(event.action, ContainerAction::FurnaceExtract);
            assert_eq!(event.aux1, 2);
            event.edit_changes(|change| {
                assert_eq!(change.machine.inputs[0].as_ref().unwrap().count, 2);
                change.machine.value = if event.aux2 == 0 { 7 } else { 0 };
                true
            })
        })),
        ..Default::default()
    };
    with_menu_session(&settings, |_, session| {
        let mut award = crate::furnace::ResultAwards {
            rolls: vec![0, 6],
            points: vec![6],
            ..Default::default()
        };
        session.furnace_experience([40, 68, 40], Item::new("iron_ingot", 4)?, 2, &mut award)?;
        assert_eq!(award.points, [7]);
        Ok(())
    })
}

#[test]
#[ignore = "requires the vanilla registry and furnace snapshots"]
fn partial_furnace_result_click_spawns_only_overridden_experience() -> io::Result<()> {
    use crate::furnace::{Furnace, FurnaceKind, Furnaces, VANILLA_FURNACES};
    use crate::nbt::Tag;
    const POS: [i32; 3] = [42, 64, 40];
    let (tx, rx) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        container_events: Some(Arc::new(move |event| {
            if event.action != ContainerAction::FurnaceExtract {
                return true;
            }
            event.edit_changes(|change| {
                tx.send((
                    event.player,
                    event.pos,
                    event.aux1,
                    event.aux2,
                    change.machine.inputs[0].clone(),
                ))
                .unwrap();
                change.machine.value = 7;
                true
            })
        })),
        ..Default::default()
    };
    with_menu_fixture(
        &settings,
        |world, registry, path| {
            let tables = Arc::new(Furnaces::load(VANILLA_FURNACES, registry)?);
            let mut furnace = Furnace::new(FurnaceKind::Furnace);
            furnace.set_slots(
                &[None, None, Some(Item::new("gold_ingot", 4)?)],
                &tables,
                registry,
            )?;
            world.install_cooking(tables);
            let mut entity = furnace.to_nbt(POS, registry)?;
            entity.insert(
                "RecipesUsed",
                Tag::Compound(
                    [("minecraft:gold_ingot_from_smelting_raw_gold", Tag::Int(4))]
                        .into_iter()
                        .collect(),
                ),
            );
            let state = crate::chunk::BlockState::new("minecraft:furnace")
                .with_property("lit", "false")
                .with_property("facing", "north");
            save_menu_fixture(world, path, POS, state, entity)
        },
        |player, session| {
            player.abilities.mode = GameMode::Survival;
            assert!(player.open_furnace(session, POS)?);
            let id = player.menus.active.id();
            player.handle_click(session, &[id, 0, 0, 2, 1, 0, 0, 0])?;
            assert_eq!(
                rx.try_recv().unwrap(),
                (
                    Some(session.slot.id),
                    POS,
                    2,
                    4,
                    Some(Item::new("gold_ingot", 2)?)
                )
            );
            assert_eq!(
                player.menus.active.container()[2],
                Some(Item::new("gold_ingot", 2)?)
            );
            player.handle_click(session, &[id, 0, 0, 2, 0, 0, 0, 0])?;
            assert!(player.menus.active.container()[2].is_none());
            assert!(rx.try_recv().is_err());
            let drops = session.world.drops(session.view.center, 0);
            assert_eq!(
                drops
                    .orbs
                    .values()
                    .map(|orb| orb.value() * orb.count())
                    .sum::<i32>(),
                7
            );
            Ok(())
        },
    )
}

#[cfg(test)]
fn save_menu_fixture(
    world: &World,
    path: &std::path::Path,
    [x, y, z]: [i32; 3],
    state: crate::chunk::BlockState,
    entity: crate::nbt::Compound,
) -> io::Result<()> {
    let key = world.spawn().chunk();
    let mut chunk = crate::storage::flat_chunk(key);
    chunk.set_block(x, y, z, state).map_err(io::Error::other)?;
    let mut fields = chunk.into_nbt();
    fields.insert(
        "block_entities",
        crate::nbt::Tag::List(vec![crate::nbt::Tag::Compound(entity)]),
    );
    crate::storage::replace_inline(
        path,
        crate::storage::RegionChunk {
            chunk: key,
            timestamp: 1,
            compression: crate::storage::Compression::Deflate,
            bytes: &crate::nbt::write_file(&fields).map_err(io::Error::other)?,
        },
    )
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn spectator_cannot_roll_named_hopper_or_shulker_before_survival_open() -> io::Result<()> {
    use crate::chunk::BlockState;
    use crate::nbt::Tag;
    const POS: [i32; 3] = [42, 64, 40];
    for hopper in [true, false] {
        let state = if hopper {
            BlockState::new(crate::chunk::HOPPER)
                .with_property("facing", "down")
                .with_property("enabled", "false")
        } else {
            BlockState::new("minecraft:blue_shulker_box").with_property("facing", "up")
        };
        let grid = StorageGrid::loot_grid(&state).unwrap();
        with_menu_fixture(
            &PlaySettings::default(),
            |world, _, path| {
                let mut fields = crate::terrain::structure::GeneratedChest {
                    pos: POS,
                    loot_table: "minecraft:chests/jungle_temple_dispenser",
                    loot_seed: 13,
                }
                .to_nbt();
                fields.insert("id", Tag::String(grid.entity_id().into()));
                fields.insert("CustomName", Tag::String("Arrows".into()));
                fields.insert("example:marker", Tag::Long(123));
                save_menu_fixture(world, path, POS, state, fields)
            },
            |player, session| {
                let open = |player: &mut Player, session: &mut Session<'_>| {
                    if hopper {
                        player.open_hopper(session, POS)
                    } else {
                        player.open_chest(session, POS)
                    }
                };
                player.abilities.mode = GameMode::Spectator;
                assert!(open(player, session)?);
                assert_eq!(player.menus.active.id(), 0);
                let snapshot = session.view.chunk(session.view.center).unwrap();
                assert!(grid.pending_loot(&snapshot, POS)?.is_some());
                player.abilities.mode = GameMode::Survival;
                assert!(open(player, session)?);
                assert_eq!(player.menus.active.container().len(), grid.capacity());
                let mut rng = crate::random::LegacyRandomSource::new(13);
                let items = crate::loot::treasure::jungle_dispenser_items(&mut rng)?;
                let expected =
                    crate::loot::treasure::fill_datapack_slots(&mut rng, items, grid.capacity())?;
                assert_eq!(player.menus.active.container(), expected);
                let current = session.view.chunk(session.view.center).unwrap();
                assert!(grid.pending_loot(&current, POS)?.is_none());
                let (_, fields) = current
                    .find_block_entity_id(POS, grid.entity_id())?
                    .unwrap();
                assert_eq!(fields.get("example:marker"), Some(&Tag::Long(123)));
                assert_eq!(grid.menu_name(&current, POS)?.as_deref(), Some("Arrows"));
                player.close_screen(session, true)?;
                Ok(())
            },
        )?;
    }
    Ok(())
}

#[test]
fn storage_checks_the_main_hand_and_paper_overrides_before_opening() -> io::Result<()> {
    use crate::nbt::{Tag, snbt};
    use std::io::Cursor;
    const POS: [i32; 3] = [42, 64, 40];
    let (sender, received) = mpsc::channel();
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let settings = PlaySettings {
        container_events: Some(Arc::new(move |event| {
            sender.send(event.action).unwrap();
            if event.action != ContainerAction::LockCheck {
                return true;
            }
            assert_eq!(event.pos, POS);
            event.edit_changes(|changes| {
                let check = changes.lock.as_mut().unwrap();
                match calls.fetch_add(1, Ordering::Relaxed) {
                    0 => assert!(check.key.is_none()),
                    1 => check.key = Some(Item::new("stone", 1).unwrap()),
                    2 => check.allowed = Some(false),
                    3 => check.allowed = Some(true),
                    _ => {}
                }
                true
            })
        })),
        ..Default::default()
    };
    with_menu_fixture(
        &settings,
        |world, _, path| {
            let state = BlockState::new("minecraft:dispenser")
                .with_property("facing", "north")
                .with_property("triggered", "false");
            let mut fields = snbt::compound(
                r#"{id:"minecraft:dispenser",Items:[],CustomName:"Vault",lock:{items:"minecraft:stone"}}"#,
            )?;
            for (key, value) in ["x", "y", "z"].into_iter().zip(POS) {
                fields.insert(key, Tag::Int(value));
            }
            save_menu_fixture(world, path, POS, state, fields)
        },
        |player, session| {
            player.abilities.mode = GameMode::Survival;
            player.inventory[player.selected] = None;
            player.inventory[40] = Some(Item::new("stone", 1)?);
            session.world.effects.attach(session.slot.roster.entities())?;
            session.publish(player);
            session.slot.set_mob_active(true);
            assert!(player.open_chest(session, POS)?);
            assert_eq!(player.menus.active.id(), 0);
            assert_eq!(received.try_iter().collect::<Vec<_>>(), [ContainerAction::LockCheck]);
            session.conn.flush_packets()?;
            let transport::Transport::Memory(stream) = session.conn.stream() else {
                unreachable!()
            };
            let mut client = Connection::new(Cursor::new(stream.get_ref().clone()));
            let overlay = client.receive()?;
            assert_eq!(overlay.id, 124);
            let mut expected = locked_message(StorageGrid::DISPENSER, Some("Vault"))?;
            expected.push(1);
            assert_eq!(overlay.payload, expected);
            let cue = client.receive()?;
            assert_eq!(cue.id, sound::SOUND);
            let id = session.registry.id("minecraft:sound_event", "minecraft:block.chest.locked").unwrap();
            assert_eq!(crate::protocol::varint(&mut cue.payload.as_slice(), 5)?, id + 1);

            for (mode, held, opens) in [
                (GameMode::Survival, false, true),  // Custom key
                (GameMode::Spectator, false, false), // Explicit denial
                (GameMode::Survival, false, true),  // Explicit allowance
                (GameMode::Survival, true, true),   // Main hand
                (GameMode::Spectator, false, true), // Spectator bypass
            ] {
                player.abilities.mode = mode;
                player.inventory[player.selected] = held.then_some(Item::new("stone", 1)?);
                assert!(player.open_chest(session, POS)?);
                assert_eq!(player.menus.active.id() != 0, opens);
                assert_eq!(received.try_recv().unwrap(), ContainerAction::LockCheck);
                if opens {
                    assert_eq!(received.try_recv().unwrap(), ContainerAction::Open);
                    player.close_screen(session, true)?;
                    assert_eq!(received.try_recv().unwrap(), ContainerAction::Close);
                }
            }
            Ok(())
        },
    )
}
