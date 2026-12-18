// SPDX-License-Identifier: GPL-3.0-only
use super::{
    live_imports::{component_tag, encode_component, item_from_abi, item_snapshot, player_reply},
    *,
};
use crate::{
    menu::{self, PluginMenuKind},
    player_data::Item,
    protocol::put_varint,
    registry::RegistrySnapshot,
};
use abi::{inventory::View, item::ItemStack, text::TextComponent};
use std::sync::atomic::AtomicI32;

const CUSTOM: u64 = 1 << 63;
const PULL: i32 = 3000;
pub(super) const CLOSE: i32 = 3003;

#[derive(Default)]
pub(super) struct MenuRegistry {
    open: Mutex<BTreeMap<u64, Menu>>,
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
        let mut out = vec![64];
        let mut stack = Vec::new();
        for item in &self.slots {
            stack.clear();
            menu::write_stack(&mut stack, registry, item.as_ref())
                .map_err(|_| invalid("unsupported menu item"))?;
            put_varint(&mut out, stack.len());
            out.extend_from_slice(&stack);
            if out.len() > 1024 * 1024 {
                return Err(invalid("menu contents too large"));
            }
        }
        menu::read_plugin_stacks(&out[1..], self.slots.len(), registry)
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

    pub(super) fn callback(&self, id: u64, action: i32) -> Option<Vec<u8>> {
        let mut open = self.open.lock().ok()?;
        match action {
            PULL => open.get_mut(&id)?.pending.take(),
            CLOSE => {
                open.remove(&id);
                None
            }
            // Deny client transfers, including drags, from plugin-controlled slots.
            _ => None,
        }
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
        let contents = menu.slots.clone();
        let id = self.insert(menu)?;
        let weak = Arc::downgrade(self);
        let result = player_reply(backend.live.players.plugin_open_menu(
            login,
            id as i32,
            PluginMenuKind::Chest(rows),
            tag,
            contents,
            Arc::new(move |action, _| weak.upgrade()?.callback(id, action)),
        ));
        let mut open = self.open.lock().map_err(|_| unavailable())?;
        if let Err(error) = result {
            open.remove(&id);
            return Err(error);
        }
        open.retain(|key, m| *key == id || m.login != login);
        Ok(id)
    }

    pub(super) fn close(&self, backend: &Backend, viewer: Uuid) -> Result<(), Error> {
        let login = backend.owned_player(viewer)?;
        let mut open = self.open.lock().map_err(|_| unavailable())?;
        let id = *open
            .iter()
            .find(|(_, m)| m.login == login)
            .ok_or(Error::Retired)?
            .0;
        player_reply(backend.live.players.plugin_close_menu(login, id as i32))?;
        open.remove(&id);
        Ok(())
    }
}

impl Menu {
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
