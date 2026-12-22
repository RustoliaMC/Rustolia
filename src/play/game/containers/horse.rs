//! ServerPlayer.openHorseInventory sends a mount screen referencing the
//! tracked entity. The gear and any variable-width cargo remain with the mount.
use super::*;
use crate::mobs::Mob;

const MOUNT_SCREEN_OPEN: u32 = 42;

#[derive(Clone, Copy)]
pub(super) struct Screen {
    id: i32,
    uuid: [u8; 16],
}

impl Player {
    fn horse_in_range(
        &self,
        session: &Session<'_>,
        entity: i32,
        extra: f64,
    ) -> Option<(Arc<Vec<Mob>>, usize)> {
        if (session.world.copied() && !session.world.in_place_java()) || self.waiting || self.dead()
        {
            return None;
        }
        let mut eye = self.pose.pos;
        eye[1] += self.geometry().eye();
        let reach = extra
            + if self.abilities.mode == GameMode::Creative {
                5.
            } else {
                3.
            };
        session
            .world
            .mob_snapshot(session.view.center)
            .into_iter()
            .find_map(|group| {
                let (index, mob) = group.iter().enumerate().find(|(_, mob)| mob.id == entity)?;
                if !(mob.kind.horse_family() || mob.kind.nautilus())
                    || mob.health <= 0.
                    || mob.baby()
                    || !mob.horse.tamed
                {
                    return None;
                }
                let bounds = mob.body(mob.pose.pos);
                let distance = (0..3)
                    .map(|i| (eye[i] - eye[i].clamp(bounds.min[i], bounds.max[i])).powi(2))
                    .sum::<f64>();
                (distance < reach * reach).then_some((group, index))
            })
    }

    pub(in crate::play::game) fn open_horse(
        &mut self,
        session: &mut Session<'_>,
        entity: i32,
        riding: bool,
    ) -> io::Result<bool> {
        if self.abilities.mode == GameMode::Spectator
            || self.menus.active.id() != 0
            || self.sleeping_pos().is_some()
            || self.life.active.is_some()
            || self.has_transient_items()
        {
            return Ok(false);
        }
        let Some((group, index)) =
            self.horse_in_range(session, entity, if riding { 4. } else { 3. })
        else {
            return Ok(false);
        };
        let mob = &group[index];
        if mob.kind.camel() {
            // Camel.openCustomInventoryScreen also permits a bystander
            // interacting with a ridden mount using secondary use.
            if riding && !mob.rider_ids().contains(&Some(session.slot.id)) {
                return Ok(false);
            }
        } else if mob.passenger() != riding.then_some(session.slot.id) {
            return Ok(false);
        }
        let id = self.menus.next_id;
        let menu = Menu::horse(id, mob.kind, mob.horse_slots().cloned().collect())?;
        let mut bytes = menu.close_packet();
        // ClientboundMountScreenOpenPacket writes two VarInts, then a fixed Int.
        bytes.push(mob.horse.chest_columns(mob.kind));
        bytes.extend(entity.to_be_bytes());
        let pos = mob.pose.pos.map(|v| v.floor() as i32);
        if !self.prepare_inventory_open(session, &menu, pos, mob.kind.id(), "CHEST")? {
            return Ok(true);
        }
        session.conn.send(MOUNT_SCREEN_OPEN, &bytes)?;
        self.menus.horse = Some(Screen {
            id: entity,
            uuid: mob.uuid,
        });
        self.menus.active = menu;
        self.sync_contents(session)?;
        Ok(true)
    }

    pub(super) fn poll_horse(
        &mut self,
        session: &mut Session<'_>,
        screen: Screen,
    ) -> io::Result<()> {
        // AbstractMountInventoryMenu closes on death, loss of reach and
        // replacement of the backing storage, including attaching a chest.
        let Some((group, index)) = self.horse_in_range(session, screen.id, 4.) else {
            return self.close_screen(session, true);
        };
        let mob = &group[index];
        if mob.uuid != screen.uuid
            || mob.horse.slots.len() + 2 != self.menus.active.container().len()
        {
            return self.close_screen(session, true);
        }
        if !mob.horse_slots().eq(self.menus.active.container()) {
            self.sync_slots(session, mob.horse_slots().cloned().collect())?;
        }
        Ok(())
    }

    pub(super) fn write_horse(
        &self,
        session: &Session<'_>,
        screen: Screen,
        active: &Menu,
    ) -> io::Result<bool> {
        session.world.write_horse_contents(
            &session.view,
            session.slot,
            screen.id,
            screen.uuid,
            self.menus.active.container().to_vec(),
            active.container().to_vec(),
        )
    }
}
