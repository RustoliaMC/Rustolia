//! ChiseledBookShelfBlock uses the clicked face and the visible occupied
//! flag to select the action. Only main-hand use tries the empty-hand path.
use super::*;
use crate::chunk::Shelf;
use crate::play::world::ShelfAction;

impl Player {
    pub(super) fn use_shelf(
        &mut self,
        session: &mut Session<'_>,
        pos @ [x, y, z]: [i32; 3],
        state: &BlockState,
        hand: u32,
        face: usize,
        hit: [f64; 3],
    ) -> io::Result<bool> {
        let Some(facing) = state.property("facing") else {
            return Ok(false);
        };
        let Some(index) = Shelf::hit_slot(&facing.to_string_lossy(), face, hit) else {
            return Ok(false);
        };
        let held = if hand == 0 { self.selected } else { 40 };
        let occupied = state
            .property(Shelf::OCCUPIED[index])
            .is_some_and(|v| *v == "true");
        let insert = self.inventory[held]
            .as_ref()
            .filter(|item| !occupied && Shelf::accepts(item, session.registry));
        if insert.is_none() && (hand != 0 || !occupied) {
            return Ok(hand == 0);
        }
        if self.dead()
            || (session.world.copied() && !session.world.in_place_java())
            || self.has_transient_items()
            || self.menus.active.id() != 0
        {
            self.force_held_slot(session, held)?;
            return Ok(true);
        }
        let creative = self.abilities.mode == GameMode::Creative;
        let mut staged = self.inventory.clone();
        let action = if let Some(stack) = insert {
            let mut book = stack.clone();
            book.count = 1;
            if !creative {
                let held_stack = staged[held].as_mut().unwrap();
                held_stack.count -= 1;
                if held_stack.count == 0 {
                    staged[held] = None;
                }
            }
            ShelfAction::Insert(book)
        } else {
            let Some(snapshot) = session.view.chunk(ChunkPos::new(x >> 4, z >> 4)) else {
                return Ok(true);
            };
            let Ok(mut shelf) = snapshot.shelf(x, y, z, session.registry) else {
                return Ok(true);
            };
            // A hopper merge can leave the occupied bit set on an empty
            // slot. It must never be possible to take a second book.
            let Some(book) = shelf.slots[index].take() else {
                return Ok(true);
            };
            let left = crate::drops::give(&book, &mut staged, self.selected, session.registry)?;
            let overflow = (left != 0 && !creative)
                .then(|| (self.thrower(session), session.controls.cloned()));
            ShelfAction::Take { book, overflow }
        };
        if !session
            .world
            .change_shelf(&session.view, session.slot, pos, state, index, action)?
        {
            self.force_held_slot(session, held)?;
            return Ok(true);
        }
        // Publish the matching inventory before writing to a fallible socket.
        self.menus.queue_equipment(&self.inventory, &staged);
        let old = std::mem::replace(&mut self.inventory, staged);
        session.publish(self);
        session.flush()?;
        for (slot, previous) in old.iter().enumerate() {
            if previous != &self.inventory[slot] {
                self.send_slot(session.conn, session.registry, slot)?;
            }
        }
        Ok(true)
    }
}
