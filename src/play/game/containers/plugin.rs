//! A plugin menu keeps its Bukkit inventory on the JVM. The connection
//! owns the protocol menu and cursor, and exchanges authoritative slot
//! changes with Bukkit on the player's current owner.

use super::*;
use crate::play::roster::PluginMenuCallback;

const PULL: i32 = 3000;
const CLICK: i32 = 3001;
const COMMIT: i32 = 3002;
const CLOSE: i32 = 3003;
const DRAG: i32 = 3004;
pub(super) const PLAYER: u8 = 0;
pub(super) const REPLACED: u8 = 1;
const DISCONNECT: u8 = 2;
pub(super) const DEATH: u8 = 3;

pub(super) struct Screen {
    token: i32,
    callback: PluginMenuCallback,
}

impl Screen {
    fn call(
        &self,
        session: &Session<'_>,
        action: i32,
        encode: impl FnOnce(&mut Vec<u8>) -> io::Result<()>,
    ) -> io::Result<Option<Vec<u8>>> {
        let mut payload = self.token.to_be_bytes().to_vec();
        encode(&mut payload)?;
        let callback = self.callback.clone();
        session
            .slot
            .on_owner(&session.world.live, move || callback(action, payload))
    }
}

impl Player {
    pub(in crate::play::game) fn edit_native_menu_slots(
        &mut self,
        session: &mut Session<'_>,
        token: i32,
        slots: Vec<(usize, Option<Item>)>,
    ) -> io::Result<()> {
        if self.menus.token != token || self.menus.plugin.is_some() {
            return Ok(());
        }
        self.poll_menu(session)?;
        if self.menus.token != token {
            return Ok(());
        }
        if self.menus.lectern.is_some() {
            if let [(0, book)] = slots.as_slice() {
                self.edit_native_lectern_book(session, book.clone())?;
            }
            return Ok(());
        }
        self.apply_bundle_menu_edits(session, menu::EventMenuEdits { slots, ..Default::default() })
    }

    pub(in crate::play::game) fn open_plugin_menu(
        &mut self,
        session: &mut Session<'_>,
        token: i32,
        kind: menu::PluginMenuKind,
        title: crate::nbt::Tag,
        contents: Vec<Option<Item>>,
        callback: PluginMenuCallback,
    ) -> io::Result<()> {
        let id = self.menus.next_id;
        let ready = self.closing_inventory(session.registry, |_, _| {}).is_ok() && !self.dead();
        let screen = Screen { token, callback };
        if !ready {
            screen.call(session, CLOSE, |payload| {
                payload.push(REPLACED);
                Ok(())
            })?;
            return Ok(());
        }
        let menu = kind.create(id, contents)?;
        let packet = menu.open_type_for_plugin(kind, title, session.registry)?;
        self.close_screen_for(session, CloseReason::Replaced)?;
        self.menus.token = token;
        self.menus.kind = "CUSTOM";
        self.menus.next_id = 1 + id % 100;
        self.menus.active = menu;
        self.menus.plugin = Some(screen);
        session.conn.send(menu::OPEN_SCREEN, &packet)?;
        self.sync_contents(session)
    }

    pub(in crate::play::game) fn close_plugin_menu(
        &mut self,
        session: &mut Session<'_>,
        token: i32,
    ) -> io::Result<()> {
        if token == 0 || self.menus.token == token {
            self.close_screen_for(session, CloseReason::Plugin)?;
        }
        Ok(())
    }

    pub(super) fn notify_plugin_menu_closed(
        &mut self,
        session: &Session<'_>,
        reason: u8,
    ) -> io::Result<()> {
        if let Some(screen) = self.menus.plugin.take() {
            session.publish(self);
            screen.call(session, CLOSE, |payload| {
                payload.push(reason);
                Ok(())
            })?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn disconnect_plugin_menu(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        self.notify_plugin_menu_closed(session, DISCONNECT)
    }

    pub(super) fn poll_plugin_menu(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let screen = self.menus.plugin.as_ref().expect("plugin screen");
        let Some(bytes) = screen.call(session, PULL, |_| Ok(()))? else {
            return Ok(());
        };
        let Some((&limit, contents)) = bytes.split_first() else {
            return Ok(());
        };
        let active = &mut self.menus.active;
        active.set_plugin_stack_limit(limit);
        if contents.is_empty() {
            return Ok(());
        }
        let Ok(items) =
            menu::read_plugin_stacks(contents, active.container().len(), session.registry)
        else {
            return Ok(());
        };
        let mut changed = false;
        for (slot, item) in items.into_iter().enumerate() {
            changed |= active.set_container_slot(slot, item)?;
        }
        if changed {
            self.sync_contents(session)?;
        }
        Ok(())
    }

    pub(super) fn allow_plugin_click(
        &mut self,
        session: &mut Session<'_>,
        click: &Click,
    ) -> io::Result<bool> {
        let active = &self.menus.active;
        if click.slot < -1 && click.slot != menu::OUTSIDE
            || click.slot >= active.slot_count() as i16
        {
            return Ok(false);
        }
        if click.input == menu::ContainerInput::QuickCraft {
            return Ok(self.abilities.mode != GameMode::Spectator);
        }
        session.publish(self);
        let screen = self.menus.plugin.as_ref().expect("plugin screen");
        let reply = screen.call(session, CLICK, |payload| {
            payload.extend_from_slice(&click.slot.to_be_bytes());
            payload.extend_from_slice(&[
                click.button as u8,
                click.input as u8,
                u8::from(active.dragging()),
            ]);
            menu::write_stack(payload, session.registry, active.cursor())
        })?;
        self.poll_plugin_menu(session)?;
        Ok(reply.as_deref() == Some(&[1]))
    }

    pub(super) fn plugin_drag_cursor(
        &self,
        session: &Session<'_>,
        next: &Menu,
        inventory: &menu::Inventory,
        drag: &menu::DragChanges,
    ) -> io::Result<Option<Option<Item>>> {
        if next
            .cursor()
            .is_some_and(|cursor| menu::metadata(session.registry, cursor).is_err())
        {
            return Ok(None);
        }
        session.publish(self);
        let screen = self.menus.plugin.as_ref().expect("plugin screen");
        let reply = screen.call(session, DRAG, |payload| {
            payload.push(u8::from(drag.right));
            menu::write_stack(payload, session.registry, self.menus.active.cursor())?;
            menu::write_stack(payload, session.registry, next.cursor())?;
            payload.push(drag.slots.len() as u8);
            for &slot in &drag.slots {
                payload.push(slot as u8);
                let item = next.slot(slot, inventory).expect("drag slot");
                menu::write_stack(payload, session.registry, item.as_ref())?;
            }
            Ok(())
        })?;
        let Some([1, stack @ ..]) = reply.as_deref() else {
            return Ok(None);
        };
        Ok(menu::read_plugin_stacks(stack, 1, session.registry)
            .ok()
            .map(|mut stacks| stacks.pop().expect("one cursor")))
    }

    pub(super) fn commit_plugin_click(
        &self,
        session: &Session<'_>,
        next: &Menu,
    ) -> io::Result<bool> {
        let current = &self.menus.active;
        let changed: Vec<_> = current
            .container()
            .iter()
            .zip(next.container())
            .enumerate()
            .filter(|(_, (before, after))| before != after)
            .collect();
        if changed.is_empty() && current.cursor() == next.cursor() {
            return Ok(true);
        }
        let screen = self.menus.plugin.as_ref().expect("plugin screen");
        let reply = screen.call(session, COMMIT, |payload| {
            menu::write_stack(payload, session.registry, next.cursor())?;
            payload.push(changed.len() as u8);
            for (slot, (before, after)) in changed {
                payload.push(slot as u8);
                menu::write_stack(payload, session.registry, before.as_ref())?;
                menu::write_stack(payload, session.registry, after.as_ref())?;
            }
            Ok(())
        })?;
        Ok(reply.as_deref() == Some(&[1]))
    }
}


#[test]
fn native_chest_menu_slot_edits_write_through_and_retire_with_the_token() -> io::Result<()> {
    use crate::nbt::Tag;

    const AT: [i32; 3] = [42, 64, 40];
    let players = Arc::new(std::sync::OnceLock::<PlayerEntities>::new());
    let lookup = players.clone();
    let item = Some(Item::new("diamond", 4)?);
    let expected = item.clone();
    let settings = PlaySettings {
        player_details: true,
        container_events: Some(Arc::new(move |event| {
            if event.action == ContainerAction::Open {
                let players = lookup.get().unwrap();
                let login = event.player.unwrap();
                let menu = players.plugin_menu_snapshot(login, true).unwrap();
                assert_eq!(event.pos, AT);
                assert_eq!(players.plugin_menu_slots(login, menu.token, vec![(4, expected.clone())]), Some(true));
            }
            true
        })),
        ..Default::default()
    };
    super::with_menu_fixture(
        &settings,
        |world, _, path| {
            let fields = [
                ("id", Tag::String("minecraft:chest".into())),
                ("x", Tag::Int(AT[0])),
                ("y", Tag::Int(AT[1])),
                ("z", Tag::Int(AT[2])),
                ("Items", Tag::List(vec![])),
            ].into_iter().collect();
            let block = crate::chunk::BlockState::new("minecraft:chest")
                .with_property("facing", "north").with_property("type", "single")
                .with_property("waterlogged", "false");
            super::save_menu_fixture(world, path, AT, block, fields)
        },
        |player, session| {
            let players = players.get_or_init(|| session.slot.roster.entities());
            player.abilities.mode = GameMode::Survival;
            assert!(player.open_chest(session, AT)?);
            let login = session.slot.id;
            let menu = players.plugin_menu_snapshot(login, false).unwrap();
            assert_eq!(menu.top[4], item);
            player.poll_commands(session)?;
            assert_eq!(player.menus.active.container()[4], item);
            let chunk = session.view.chunk(session.view.center).unwrap();
            assert_eq!(StorageGrid::SINGLE_CHEST.read(&chunk, AT, session.registry)?[4], item);
            player.close_screen(session, true)?;
            assert_eq!(players.plugin_menu_slots(login, menu.token, vec![(4, None)]), Some(false));
            Ok(())
        },
    )
}
