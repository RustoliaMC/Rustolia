//! Inventory boats and carts use a normal ChestMenu or HopperMenu and follow an
//! entity instead of a block snapshot when the user or the boat moves.
use super::*;
use crate::nbt::{Compound, Tag};

pub(super) struct Screen {
    pub(super) id: i32,
    pub(super) uuid: [u8; 16],
    snapshot: Arc<Vec<Option<Item>>>,
}

// AbstractChestBoat inherits Entity.getDisplayName, including its
// show_entity hover payload and dashed UUID insertion.
fn title(boat: &world::Boat) -> Tag {
    let mut text = Compound::new();
    let display = match boat.name.as_deref() {
        Some(name) => {
            text.insert("text", Tag::String(name.into()));
            Tag::String(name.into())
        }
        None => {
            let key = format!("entity.{}", boat.kind.replace(':', "."));
            text.insert("translate", Tag::String(key.into()));
            Tag::Compound(text.clone())
        }
    };
    let mut hover = Compound::new();
    hover.insert("action", Tag::String("show_entity".into()));
    hover.insert("id", Tag::String(boat.kind.into()));
    let words = boat
        .uuid
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&bytes| i32::from_be_bytes(bytes))
        .collect();
    hover.insert("uuid", Tag::IntArray(words));
    hover.insert("name", display);
    text.insert("hover_event", Tag::Compound(hover));
    text.insert(
        "insertion",
        Tag::String(crate::play::operators::format_uuid(boat.uuid).into()),
    );
    Tag::Compound(text)
}

impl Player {
    fn boat_eye(&self) -> [f64; 3] {
        let mut eye = self.pose.pos;
        eye[1] += self.geometry().eye();
        eye
    }

    /// AbstractBoat gets first chance to board. An unavailable seat or
    /// secondary use opens storage. Spectators can inspect without swinging.
    pub(in crate::play::game) fn interact_boat_chest(
        &mut self,
        session: &mut Session<'_>,
        entity: i32,
        secondary: bool,
        offhand: bool,
    ) -> io::Result<bool> {
        let Some(boat) = session
            .world
            .find_boat(session.view.center, entity)
            .filter(|b| b.chest.is_some())
        else {
            return Ok(false);
        };
        let spectator = self.abilities.mode == GameMode::Spectator;
        if !boat.is_cart()
            && !spectator
            && !secondary
            && !boat.underwater()
            && boat.passengers().is_empty()
        {
            return Ok(false);
        }
        // ServerGamePacketListenerImpl accepts the entity's box at the
        // interaction range plus three, one block less than menu validity.
        let eye = self.boat_eye();
        let body = boat.body();
        let distance = (0..3)
            .map(|i| {
                let d = eye[i] - eye[i].clamp(body.min[i], body.max[i]);
                d * d
            })
            .sum::<f64>();
        let reach = if self.abilities.mode == GameMode::Creative {
            8.
        } else {
            6.
        };
        let border = session.world.border_at(session.level_time.game_time());
        let [x, _, z] = boat.pose.pos.map(f64::floor);
        let half = border.size * 0.5;
        if distance < reach * reach
            && x >= border.center_x - half
            && x < border.center_x + half
            && z >= border.center_z - half
            && z < border.center_z + half
            && self.open_boat_chest(session, &boat)?
            && !spectator
        {
            self.swing_interaction(session, offhand, true)?;
        }
        Ok(true)
    }

    pub(in crate::play::game) fn open_ridden_boat(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        // OPEN_INVENTORY acts on the actual vehicle, never a supplied
        // entity ID. Check the live passenger list in case of ejection.
        if let Some((id, uuid)) = self.ride.as_ref().and_then(|ride| ride.chest_boat())
            && let Some(boat) = session.world.find_boat(session.view.center, id)
            && boat.uuid == uuid
            && boat.passengers().contains(&session.slot.id)
        {
            self.open_boat_chest(session, &boat)?;
        }
        Ok(())
    }

    fn open_boat_chest(
        &mut self,
        session: &mut Session<'_>,
        boat: &world::Boat,
    ) -> io::Result<bool> {
        if self.dead()
            || self.sleeping_pos().is_some()
            || self.life.active.is_some()
            || self.menus.active.id() != 0
            || self.has_transient_items()
            || !boat.inventory_in_range(self.boat_eye(), self.abilities.mode == GameMode::Creative)
        {
            return Ok(false);
        }
        let Some((boat, generated)) = session.world.open_boat_contents(
            &session.view,
            session.slot,
            boat,
            self.abilities.mode == GameMode::Spectator,
        )?
        else {
            return Ok(false);
        };
        let Some(snapshot) = boat.chest.clone() else {
            return Ok(false);
        };
        if let Some(key) = generated {
            self.advance_event(session, crate::advancements::Event::Loot, key)?;
        }
        let items = snapshot.as_ref().clone();
        let id = self.menus.next_id;
        let menu = if boat.kind == world::Boat::HOPPER_CART {
            Menu::hopper(id, items)?
        } else {
            Menu::chest(id, 3, items)?
        };
        let packet = menu.open_with_title(title(&boat), session.registry)?;
        let pos = boat.pose.pos.map(|v| v.floor() as i32);
        if !self.prepare_inventory_open(
            session,
            &menu,
            pos,
            boat.name.as_deref().unwrap_or(boat.kind),
            if menu.is_hopper() { "HOPPER" } else { "CHEST" },
        )? {
            return Ok(true);
        }
        self.send_open_screen(session, packet)?;
        self.menus.boat = Some(Screen {
            id: boat.id,
            uuid: boat.uuid,
            snapshot,
        });
        self.menus.active = menu;
        self.sync_contents(session)?;
        session.world.chest_vehicle_event(
            &session.view,
            session.slot.id,
            boat.id,
            boat.uuid,
            true,
        )?;
        Ok(true)
    }

    pub(super) fn poll_boat_chest(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let eye = self.boat_eye();
        let screen = self.menus.boat.as_mut().expect("open chest boat");
        let Some(items) = session
            .world
            .find_boat(session.view.center, screen.id)
            .filter(|boat| {
                !self.waiting
                    && boat.uuid == screen.uuid
                    && boat.inventory_in_range(eye, self.abilities.mode == GameMode::Creative)
            })
            .and_then(|boat| boat.chest)
        else {
            return self.close_screen(session, true);
        };
        if Arc::ptr_eq(&items, &screen.snapshot) {
            return Ok(());
        }
        screen.snapshot = items.clone();
        if items.as_slice() == self.menus.active.container() {
            return Ok(());
        }
        self.sync_slots(session, items.as_ref().clone())
    }
}
