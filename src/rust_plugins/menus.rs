// SPDX-License-Identifier: GPL-3.0-only
use super::{
    live_imports::{component_tag, encode_component, item_from_abi, item_snapshot, player_reply},
    *,
};
use crate::{
    menu::{self, PluginMenuKind},
    player_data::Item,
    protocol::put_varint,
    protocol_game::{ItemStack as WireStack, PacketReader, WireCodec},
    registry::RegistrySnapshot,
};
use abi::{
    events::{InventoryClickData, InventoryViewData},
    inventory::View,
    item::ItemStack,
    text::TextComponent,
};
use std::sync::atomic::AtomicI32;

const CUSTOM: u64 = 1 << 63;
const PULL: i32 = 3000;
const CLICK: i32 = 3001;
const COMMIT: i32 = 3002;
pub(super) const CLOSE: i32 = 3003;
const DRAG: i32 = 3004;
const DENY: u8 = 0;
const ALLOW: u8 = 1;

pub(super) type MenuDispatcher = dyn Fn(EventKind, Payload) -> bool + Send + Sync;

#[derive(Default)]
pub(super) struct MenuRegistry {
    open: Mutex<BTreeMap<u64, Menu>>,
    dispatcher: OnceLock<Arc<MenuDispatcher>>,
}

pub(super) struct Menu {
    login: i32,
    viewer: Uuid,
    title: TextComponent,
    rows: u8,
    slots: Vec<Option<Item>>,
    pending: Option<Vec<u8>>,
}

pub(super) fn custom(handle: u64) -> bool {
    handle & CUSTOM != 0
}

fn handle(token: i32) -> u64 {
    CUSTOM | token as u64
}

fn slot_error() -> Error {
    invalid("menu slot out of bounds")
}

// Menu callbacks carry ordinary network stacks. PULL and the drag reply
// use the length-delimited stack codec, so reframe using the wire layout.
fn encode_delimited(stack: WireStack, out: &mut Vec<u8>) {
    let mut body = Vec::new();
    match stack {
        WireStack::Empty => body.push(0),
        WireStack::Present(stack) => {
            put_varint(&mut body, stack.count as usize);
            put_varint(&mut body, stack.item_id as usize);
            put_varint(&mut body, stack.components.added.len());
            put_varint(&mut body, stack.components.removed.len());
            for component in stack.components.added {
                put_varint(&mut body, component.type_id as usize);
                put_varint(&mut body, component.payload.len());
                body.extend(component.payload);
            }
            for id in stack.components.removed {
                put_varint(&mut body, id as usize);
            }
        }
    }
    put_varint(out, body.len());
    out.extend(body);
}

fn decode_stack(stack: WireStack, registry: &RegistrySnapshot) -> io::Result<Option<Item>> {
    let mut framed = Vec::new();
    encode_delimited(stack, &mut framed);
    Ok(menu::read_plugin_stacks(&framed, 1, registry)?
        .pop()
        .expect("decoded one stack"))
}

fn click_name(mode: u8, button: u8) -> Option<&'static str> {
    Some(match (mode, button) {
        (0 | 1, 0) => "left",
        (0 | 1, 1) => "right",
        (2, 0..=8) => "number-key",
        (2, 40) => "swap-offhand",
        (3, 2) => "middle",
        (4, 0) => "drop",
        (4, 1) => "control-drop",
        (6, _) => "double-click",
        _ => return None,
    })
}

impl Menu {
    pub(super) fn new(
        login: i32,
        viewer: Uuid,
        title: TextComponent,
        rows: u8,
    ) -> Result<Self, Error> {
        if !(1..=6).contains(&rows) {
            return Err(invalid("expected one to six chest rows"));
        }
        Ok(Self {
            login,
            viewer,
            title,
            rows,
            slots: vec![None; PluginMenuKind::Chest(rows).slots()],
            pending: None,
        })
    }

    pub(super) fn get(&self, slot: u32) -> Result<Option<ItemStack>, Error> {
        Ok(self
            .slots
            .get(slot as usize)
            .ok_or_else(slot_error)?
            .as_ref()
            .map(item_snapshot))
    }

    pub(super) fn replace(&mut self, slot: u32, item: Option<Item>) -> Result<Option<Item>, Error> {
        Ok(std::mem::replace(
            self.slots.get_mut(slot as usize).ok_or_else(slot_error)?,
            item,
        ))
    }

    // The connection polls a stack limit followed by length-prefixed slot copies.
    fn encode(&self, registry: &RegistrySnapshot) -> Result<Vec<u8>, Error> {
        Self::encode_slots(&self.slots, registry)
    }

    fn encode_slots(slots: &[Option<Item>], registry: &RegistrySnapshot) -> Result<Vec<u8>, Error> {
        let mut out = vec![64];
        let mut stack = Vec::new();
        for item in slots {
            stack.clear();
            menu::write_stack(&mut stack, registry, item.as_ref())
                .map_err(|_| invalid("unsupported menu item"))?;
            encode_delimited(
                WireStack::decode(&stack).map_err(|_| invalid("invalid menu item"))?,
                &mut out,
            );
            if out.len() > 1024 * 1024 {
                return Err(invalid("menu contents too large"));
            }
        }
        menu::read_plugin_stacks(&out[1..], slots.len(), registry)
            .map_err(|_| invalid("invalid menu contents"))?;
        Ok(out)
    }
}

impl MenuRegistry {
    pub(super) fn insert(&self, menu: Menu) -> Result<u64, Error> {
        // Tokens are compared across plugins on the connection.
        static NEXT: AtomicI32 = AtomicI32::new(1);
        let token = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| unavailable())?;
        let mut open = self.open.lock().map_err(|_| unavailable())?;
        if open.len() >= MAX_REGISTRATIONS && !open.values().any(|m| m.login == menu.login) {
            return Err(unavailable());
        }
        open.insert(handle(token), menu);
        Ok(handle(token))
    }

    #[cfg(test)]
    pub(super) fn contains(&self, id: u64) -> bool {
        self.open.lock().unwrap().contains_key(&id)
    }

    /// The manager should be captured weakly because it owns this registry.
    /// Returning true vetoes an open, click or drag. Close notifications are observational.
    pub(super) fn set_dispatcher(&self, dispatcher: Arc<MenuDispatcher>) {
        let _ = self.dispatcher.set(dispatcher);
    }

    fn cancelled(&self, kind: EventKind, payload: Payload) -> bool {
        self.dispatcher
            .get()
            .is_some_and(|send| send(kind, payload))
    }

    fn notify_closed(&self, id: u64) {
        let Some(menu) = self.open.lock().ok().and_then(|mut open| open.remove(&id)) else {
            return;
        };
        self.cancelled(
            EventKind::InventoryClose,
            Payload::InventoryClose(InventoryViewData {
                player: menu.viewer,
                inventory: id,
                title: menu.title,
            }),
        );
    }

    #[cfg(test)]
    pub(super) fn callback(&self, id: u64, action: i32) -> Option<Vec<u8>> {
        if action == CLOSE {
            self.notify_closed(id);
        }
        None
    }

    fn handle_callback(
        &self,
        id: u64,
        action: i32,
        data: &[u8],
        registry: &RegistrySnapshot,
        inventory: &[Option<Item>],
    ) -> Option<Vec<u8>> {
        let mut input = PacketReader::new(data, None).ok()?;
        if i32::read(&mut input).ok()? != id as i32 {
            return None;
        }
        match action {
            PULL => {
                input.finish().ok()?;
                self.open.lock().ok()?.get_mut(&id)?.pending.take()
            }
            CLOSE => {
                if matches!(u8::read(&mut input), Ok(0..=3)) && input.finish().is_ok() {
                    self.notify_closed(id);
                }
                None
            }
            CLICK | COMMIT | DRAG => Some(
                self.handle_transfer(id, action, input, registry, inventory)
                    .unwrap_or_else(|| vec![DENY]),
            ),
            _ => None,
        }
    }

    fn handle_transfer(
        &self,
        id: u64,
        action: i32,
        mut input: PacketReader<'_, '_>,
        registry: &RegistrySnapshot,
        inventory: &[Option<Item>],
    ) -> Option<Vec<u8>> {
        if action == COMMIT {
            return self.commit(id, input, registry).then(|| vec![ALLOW]);
        }
        if action == CLICK {
            let slot = i32::from(i16::read(&mut input).ok()?);
            let button = u8::read(&mut input).ok()?;
            let mode = u8::read(&mut input).ok()?;
            // This field reports an active quick-craft sequence. Shift is quick move.
            bool::read(&mut input).ok()?;
            let cursor = decode_stack(WireStack::read(&mut input).ok()?, registry).ok()?;
            input.finish().ok()?;
            let click = click_name(mode, button)?;
            // CLICK includes the cursor only. The clicked slot comes from the
            // authoritative menu or the player inventory published by its owner.
            let event = self.open.lock().ok()?.get(&id)?.click_data(
                id,
                slot,
                click,
                mode == menu::ContainerInput::QuickMove as u8,
                cursor.as_ref().map(item_snapshot),
                inventory,
            )?;
            return (!self.cancelled(EventKind::InventoryClick, Payload::InventoryClick(event)))
                .then(|| vec![ALLOW]);
        }

        let right = bool::read(&mut input).ok()?;
        let cursor = decode_stack(WireStack::read(&mut input).ok()?, registry).ok()?;
        let next_cursor = WireStack::read(&mut input).ok()?;
        let count = u8::read(&mut input).ok()?;
        let mut slots = BTreeSet::new();
        for _ in 0..count {
            let slot = u8::read(&mut input).ok()?;
            WireStack::read(&mut input).ok()?;
            if !slots.insert(slot) {
                return None;
            }
        }
        input.finish().ok()?;

        let click = if right { "right-drag" } else { "left-drag" };
        let cursor = cursor.as_ref().map(item_snapshot);
        let events = {
            let open = self.open.lock().ok()?;
            let menu = open.get(&id)?;
            slots
                .into_iter()
                .map(|slot| {
                    menu.click_data(id, i32::from(slot), click, false, cursor.clone(), inventory)
                })
                .collect::<Option<Vec<_>>>()?
        };
        for event in events {
            if self.cancelled(EventKind::InventoryClick, Payload::InventoryClick(event)) {
                return None;
            }
        }
        // The connection commits the proposed slots separately, after this veto.
        let mut reply = vec![ALLOW];
        encode_delimited(next_cursor, &mut reply);
        Some(reply)
    }

    fn commit(
        &self,
        id: u64,
        mut input: PacketReader<'_, '_>,
        registry: &RegistrySnapshot,
    ) -> bool {
        let apply = || -> Option<()> {
            WireStack::read(&mut input).ok()?; // The connection owns the cursor.
            let count = u8::read(&mut input).ok()?;
            let mut open = self.open.lock().ok()?;
            let menu = open.get_mut(&id)?;
            let mut slots = menu.slots.clone();
            let mut touched = BTreeSet::new();
            let mut current = Vec::new();
            for _ in 0..count {
                let slot = usize::from(u8::read(&mut input).ok()?);
                let before = WireStack::read(&mut input).ok()?;
                let after = WireStack::read(&mut input).ok()?;
                let expected = menu.slots.get(slot)?;
                current.clear();
                menu::write_stack(&mut current, registry, expected.as_ref()).ok()?;
                if !touched.insert(slot) || WireStack::decode(&current).ok()? != before {
                    return None;
                }
                slots[slot] = decode_stack(after, registry).ok()?;
            }
            input.finish().ok()?;
            if menu.pending.is_some() {
                menu.pending = Some(Menu::encode_slots(&slots, registry).ok()?);
            }
            menu.slots = slots;
            Some(())
        };
        apply().is_some()
    }

    pub(super) fn access<T>(
        &self,
        backend: &Backend,
        id: u64,
        f: impl FnOnce(&mut Menu) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut open = self.open.lock().map_err(|_| unavailable())?;
        let menu = open.get_mut(&id).ok_or(Error::Retired)?;
        if backend.owned_player(menu.viewer)? != menu.login {
            return Err(Error::Retired);
        }
        f(menu)
    }

    pub(super) fn open(
        self: &Arc<Self>,
        backend: &Backend,
        viewer: Uuid,
        title: TextComponent,
        rows: u8,
        items: Vec<(u32, ItemStack)>,
    ) -> Result<u64, Error> {
        let login = backend.owned_player(viewer)?;
        let tag = component_tag(&title)?;
        encode_component(&tag)?;
        let mut menu = Menu::new(login, viewer, title, rows)?;
        if items.len() > menu.slots.len() {
            return Err(invalid("too many menu items"));
        }
        for (slot, item) in items {
            if menu
                .replace(slot, Some(item_from_abi(&backend.live.registry, item)?))?
                .is_some()
            {
                return Err(invalid("duplicate menu slot"));
            }
        }
        menu.encode(&backend.live.registry)?;
        self.open_with(menu, |id, contents| {
            let weak = Arc::downgrade(self);
            let live = Arc::downgrade(&backend.live);
            player_reply(backend.live.players.plugin_open_menu(
                login,
                id as i32,
                PluginMenuKind::Chest(rows),
                tag,
                contents,
                Arc::new(move |action, data| {
                    let menus = weak.upgrade()?;
                    let live = live.upgrade()?;
                    let details = matches!(action, CLICK | DRAG)
                        .then(|| live.players.details(login))
                        .flatten();
                    let inventory = details.as_ref().map_or(&[][..], |d| &d.inventory[..]);
                    menus.handle_callback(id, action, &data, &live.registry, inventory)
                }),
            ))
        })
    }

    pub(super) fn open_with(
        &self,
        menu: Menu,
        submit: impl FnOnce(u64, Vec<Option<Item>>) -> Result<(), Error>,
    ) -> Result<u64, Error> {
        let player = menu.viewer;
        let title = menu.title.clone();
        let id = self.insert(menu)?;
        // Dispatch without the registry lock so listeners can inspect and edit slots.
        let result = if self.cancelled(
            EventKind::InventoryOpen,
            Payload::InventoryOpen(InventoryViewData {
                player,
                inventory: id,
                title,
            }),
        ) {
            Err(Error::Denied)
        } else {
            let contents = self
                .open
                .lock()
                .map_err(|_| unavailable())?
                .get(&id)
                .ok_or(Error::Retired)?
                .slots
                .clone();
            submit(id, contents)
        };
        if let Err(error) = result {
            self.open.lock().map_err(|_| unavailable())?.remove(&id);
            return Err(error);
        }
        Ok(id)
    }

    pub(super) fn close(&self, backend: &Backend, viewer: Uuid) -> Result<(), Error> {
        let login = backend.owned_player(viewer)?;
        self.close_with(login, |token| {
            if token == 0 {
                backend.live.players.plugin_close_any_menu(login)
            } else {
                backend.live.players.plugin_close_menu(login, token)
            }
        })
    }

    pub(super) fn close_with(
        &self,
        login: i32,
        submit: impl FnOnce(i32) -> Option<bool>,
    ) -> Result<(), Error> {
        let token = self
            .open
            .lock()
            .map_err(|_| unavailable())?
            .iter()
            .rev()
            .find(|(_, m)| m.login == login)
            .map_or(0, |(&id, _)| id as i32);
        player_reply(submit(token))
    }
}

impl Menu {
    fn click_data(
        &self,
        id: u64,
        slot: i32,
        click: &str,
        shift: bool,
        cursor: Option<ItemStack>,
        inventory: &[Option<Item>],
    ) -> Option<InventoryClickData> {
        let clicked = match slot {
            -1 => None,
            slot if slot == i32::from(menu::OUTSIDE) => None,
            slot if (0..self.slots.len() as i32).contains(&slot) => {
                self.slots[slot as usize].as_ref()
            }
            slot if (self.slots.len() as i32..self.slots.len() as i32 + 36).contains(&slot) => {
                let offset = slot as usize - self.slots.len();
                inventory.get((offset + 9) % 36).and_then(Option::as_ref)
            }
            _ => return None,
        };
        Some(InventoryClickData {
            player: self.viewer,
            inventory: id,
            slot,
            click: click.into(),
            shift,
            clicked: clicked.map(item_snapshot),
            cursor,
        })
    }

    pub(super) fn view(&self, id: u64) -> View {
        View {
            id,
            title: self.title.clone(),
            size: PluginMenuKind::Chest(self.rows).slots() as u32,
            viewers: vec![self.viewer],
        }
    }

    pub(super) fn set(
        &mut self,
        registry: &RegistrySnapshot,
        slot: u32,
        stack: Option<ItemStack>,
    ) -> Result<(), Error> {
        let item = stack
            .map(|item| item_from_abi(registry, item))
            .transpose()?;
        let previous = self.replace(slot, item)?;
        match self.encode(registry) {
            Ok(bytes) => {
                self.pending = Some(bytes);
                Ok(())
            }
            Err(error) => {
                self.replace(slot, previous)?;
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> io::Result<RegistrySnapshot> {
        RegistrySnapshot::load(crate::assets_path::resolve(
            crate::registry::VANILLA_SNAPSHOT,
        ))
    }

    fn menu() -> Menu {
        Menu::new(1, (0, 1), plain("Test Chest".into()), 1).unwrap()
    }

    fn callback_bytes(id: u64, body: &[u8]) -> Vec<u8> {
        let mut bytes = (id as i32).to_be_bytes().to_vec();
        bytes.extend(body);
        bytes
    }

    #[test]
    fn click_veto_preserves_slots_and_allow_commits_authoritative_transfer() -> io::Result<()> {
        let registry = registry()?;
        let stone = Item::new("minecraft:stone", 3)?;
        let cursor = Item::new("minecraft:dirt", 2)?;

        for cancelled in [true, false] {
            let menus = MenuRegistry::default();
            let mut menu = menu();
            menu.replace(0, Some(stone.clone())).unwrap();
            let id = menus.insert(menu).unwrap();
            let dispatched = Arc::new(AtomicBool::new(false));
            let seen = dispatched.clone();
            menus.set_dispatcher(Arc::new(move |kind, payload| {
                assert_eq!(kind, EventKind::InventoryClick);
                let Payload::InventoryClick(event) = payload else {
                    panic!("expected an inventory click");
                };
                assert_eq!(event.inventory, id);
                assert_eq!(event.player, (0, 1));
                assert_eq!(event.slot, 0);
                assert_eq!(event.click, "right");
                assert!(event.shift);
                assert_eq!(event.clicked.unwrap().count, 3);
                assert_eq!(event.cursor.unwrap().count, 2);
                seen.store(true, Ordering::Relaxed);
                cancelled
            }));

            let mut click = callback_bytes(id, &[0, 0, 1, 1, 0]);
            menu::write_stack(&mut click, &registry, Some(&cursor))?;
            let response = menus.handle_callback(id, CLICK, &click, &registry, &[]);
            assert_eq!(response, Some(vec![u8::from(!cancelled)]));
            assert!(dispatched.load(Ordering::Relaxed));
            assert_eq!(
                menus.open.lock().unwrap()[&id].slots[0],
                Some(stone.clone())
            );

            if response.as_deref() == Some(&[ALLOW]) {
                let mut commit = callback_bytes(id, &[]);
                menu::write_stack(&mut commit, &registry, Some(&stone))?;
                commit.extend([1, 0]);
                menu::write_stack(&mut commit, &registry, Some(&stone))?;
                menu::write_stack(&mut commit, &registry, Some(&cursor))?;
                assert_eq!(
                    menus.handle_callback(id, COMMIT, &commit, &registry, &[]),
                    Some(vec![ALLOW])
                );
                assert_eq!(
                    menus.handle_callback(id, COMMIT, &commit, &registry, &[]),
                    Some(vec![DENY])
                );
            }
            let expected = if cancelled { &stone } else { &cursor };
            assert_eq!(
                menus.open.lock().unwrap()[&id].slots[0].as_ref(),
                Some(expected)
            );
        }
        Ok(())
    }

    #[test]
    fn drag_veto_denies_the_whole_proposal() -> io::Result<()> {
        let menus = MenuRegistry::default();
        let registry = registry()?;
        let id = menus.insert(menu()).unwrap();
        let cursor = Item::new("minecraft:stone", 2)?;
        let placed = Item::new("minecraft:stone", 1)?;
        let mut drag = callback_bytes(id, &[1]);
        menu::write_stack(&mut drag, &registry, Some(&cursor))?;
        menu::write_stack(&mut drag, &registry, None)?;
        drag.push(2);
        for slot in [0, 1] {
            drag.push(slot);
            menu::write_stack(&mut drag, &registry, Some(&placed))?;
        }
        let seen = Arc::new(Mutex::new(Vec::new()));
        let dispatched = seen.clone();
        menus.set_dispatcher(Arc::new(move |kind, payload| {
            assert_eq!(kind, EventKind::InventoryClick);
            let Payload::InventoryClick(event) = payload else {
                panic!("expected an inventory click");
            };
            assert_eq!(event.click, "right-drag");
            assert_eq!(event.cursor.unwrap().count, 2);
            assert!(event.clicked.is_none());
            dispatched.lock().unwrap().push(event.slot);
            event.slot == 1
        }));

        assert_eq!(
            menus.handle_callback(id, DRAG, &drag, &registry, &[]),
            Some(vec![DENY])
        );

        let allowed = MenuRegistry::default();
        let allowed_id = allowed.insert(menu()).unwrap();
        drag[..4].copy_from_slice(&(allowed_id as i32).to_be_bytes());
        let response = allowed.handle_callback(allowed_id, DRAG, &drag, &registry, &[]);
        assert_eq!(response, Some(vec![ALLOW, 1, 0]));
        assert_eq!(*seen.lock().unwrap(), [0, 1]);
        assert!(
            menus.open.lock().unwrap()[&id]
                .slots
                .iter()
                .all(Option::is_none)
        );
        Ok(())
    }

    #[test]
    fn close_notifies_once_and_removes_only_the_closed_menu() -> io::Result<()> {
        let menus = MenuRegistry::default();
        let registry = registry()?;
        let id = menus.insert(menu()).unwrap();
        let other = menus.insert(menu()).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let dispatched = seen.clone();
        menus.set_dispatcher(Arc::new(move |kind, payload| {
            assert_eq!(kind, EventKind::InventoryClose);
            let Payload::InventoryClose(event) = payload else {
                panic!("expected an inventory close");
            };
            assert_eq!(event.player, (0, 1));
            assert_eq!(text::to_plain(&event.title), "Test Chest");
            dispatched.lock().unwrap().push(event.inventory);
            true
        }));
        let close = callback_bytes(id, &[0]);

        assert!(
            menus
                .handle_callback(id, CLOSE, &close, &registry, &[])
                .is_none()
        );
        assert!(
            menus
                .handle_callback(id, CLOSE, &close, &registry, &[])
                .is_none()
        );
        assert_eq!(*seen.lock().unwrap(), [id]);
        assert!(!menus.contains(id));
        assert!(menus.contains(other));
        Ok(())
    }
}
