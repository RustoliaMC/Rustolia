//! A viewer can see the dragon boss bar well outside entity tracking range.
//! Only the parent entity is paired. EnderDragon.recreateFromPacket assigns
//! the eight following IDs to the body parts on the client.
use super::thrown::Flight;
use super::*;
use crate::drops::wire;
use crate::nbt::Tag;
use crate::play::world::{Dragon, DragonTicket};
use crate::protocol::boss::{BOSS_EVENT, Bar, Color, remove_packet};

const DYING: i32 = 9;
const HOVERING: i32 = 10;

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    ticket: Option<DragonTicket>,
    seen: BTreeMap<i32, Seen>,
    bar: Option<Bar>,
    scanned: Option<i64>,
}

struct Seen {
    last: Dragon,
    flight: Flight<3>,
    revision: u32,
}

impl Tracker {
    pub(in crate::play::game) fn shown(&self, id: i32) -> bool {
        self.seen.contains_key(&id)
    }

    pub(in crate::play::game) fn reset(&mut self, conn: &mut Socket) -> io::Result<()> {
        self.ticket = None;
        self.seen.clear(); // A level change discards the old entity IDs.
        self.scanned = None;
        self.hide(conn)
    }

    fn hide(&mut self, conn: &mut Socket) -> io::Result<()> {
        if let Some(bar) = self.bar.take() {
            conn.send(BOSS_EVENT, &remove_packet(bar.id))?;
        }
        Ok(())
    }

    fn remove(&mut self, conn: &mut Socket) -> io::Result<()> {
        for seen in std::mem::take(&mut self.seen).into_values() {
            conn.send(wire::REMOVE_ENTITIES, &wire::remove(seen.last.id))?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
        broadcast: i32,
    ) -> io::Result<()> {
        let hidden = session.slot.visibility.hidden_mobs();
        if player.dead()
            || player.waiting
            || player.confirmed.is_none()
            || !player.client_load.ready()
        {
            self.remove(session.conn)?;
            return self.reset(session.conn);
        }
        let pos = player.pose.pos;
        session.world.refresh_dragon_ticket(&mut self.ticket, pos)?;
        if let Some(dragon) = session.world.fight_dragon() {
            if dragon.health <= 0. && dragon.death_ticks >= 200 {
                session.world.finish_end_fight()?;
                self.hide(session.conn)?;
                self.scanned = None;
            } else {
                self.boss(session.conn, pos, session.slot.tick(), &dragon)?;
            }
        } else {
            self.scanned = None;
            self.hide(session.conn)?;
        }
        // TrackingRange exempts the dragon from the ordinary monster range.
        let range = f64::from(
            (i32::from(session.world.view_distance()) * 16 * broadcast.clamp(10, 1000) / 100)
                .min(i32::from(session.send_distance()) * 16),
        );
        let visible: BTreeMap<_, _> = session
            .world
            .dragons()
            .into_iter()
            .filter(|dragon| !hidden.contains(&dragon.uuid))
            .filter(|dragon| {
                let dx = pos[0] - dragon.pose.pos[0];
                let dz = pos[2] - dragon.pose.pos[2];
                dragon.death_ticks < 200
                    && session.sent_chunk(dragon.pose.chunk())
                    && dx * dx + dz * dz <= range * range
            })
            .map(|d| (d.id, d))
            .collect();
        for (id, _) in self.seen.extract_if(.., |id, old| {
            visible.get(id).is_none_or(|d| old.last.uuid != d.uuid)
        }) {
            session
                .conn
                .send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
        }
        for (id, dragon) in visible {
            if let Some(seen) = self.seen.get_mut(&id) {
                seen.update(session, dragon)?;
            } else {
                self.seen.insert(id, Seen::pair(session, dragon)?);
            }
        }
        Ok(())
    }

    fn boss(
        &mut self,
        conn: &mut Socket,
        [x, y, z]: [f64; 3],
        tick: i64,
        dragon: &Dragon,
    ) -> io::Result<()> {
        if self.bar.as_ref().is_some_and(|bar| bar.id != dragon.boss) {
            self.hide(conn)?;
            self.scanned = None;
        }
        let progress = (dragon.health / 200.).clamp(0., 1.);
        // EnderDragonFight scans player membership every second. Health
        // changes are immediate for players already added to the event.
        if self
            .scanned
            .is_none_or(|last| tick.wrapping_sub(last) >= 20)
        {
            self.scanned = Some(tick);
            if x * x + (y - 128.).powi(2) + z * z > 192. * 192. {
                return self.hide(conn);
            }
            if self.bar.is_none() {
                let name = Tag::Compound(
                    [(
                        "translate",
                        Tag::String("entity.minecraft.ender_dragon".into()),
                    )]
                    .into_iter()
                    .collect(),
                );
                let mut bar = Bar::new(dragon.boss, name);
                bar.color = Color::Pink;
                bar.progress = progress;
                bar.music = true;
                bar.fog = true;
                conn.send(BOSS_EVENT, &bar.add_packet()?)?;
                self.bar = Some(bar);
            }
        }
        if let Some(bar) = &mut self.bar
            && bar.progress != progress
        {
            bar.progress = progress;
            conn.send(BOSS_EVENT, &bar.progress_packet())?;
        }
        Ok(())
    }
}

fn dying(dragon: &Dragon) -> bool {
    // A flying dragon first heads for the podium with one point of health.
    dragon.phase == DYING || dragon.health <= 0.
}

fn metadata(conn: &mut Socket, dragon: &Dragon, old: Option<&Dragon>) -> io::Result<()> {
    let mut bytes = wire::header(dragon.id);
    let start = bytes.len();
    if dying(dragon) != old.is_some_and(dying) {
        bytes.extend([6, 20, if dying(dragon) { 7 } else { 0 }]);
    }
    if dragon.health != old.map_or(1., |d| d.health) {
        bytes.extend([9, 3]);
        bytes.extend(dragon.health.to_be_bytes());
    }
    if dragon.phase != old.map_or(HOVERING, |d| d.phase) {
        bytes.extend([16, 1]);
        put_varint(&mut bytes, dragon.phase as usize);
    }
    if bytes.len() != start {
        bytes.push(0xff);
        conn.send(wire::SET_ENTITY_DATA, &bytes)?;
    }
    Ok(())
}

impl Seen {
    fn pair(session: &mut Session<'_>, dragon: Dragon) -> io::Result<Self> {
        let kind = session
            .registry
            .id("minecraft:entity_type", "minecraft:ender_dragon")
            .ok_or_else(|| invalid("missing dragon entity type"))?;
        let head = wire::pack_degrees(dragon.pose.rotation[0]);
        let spawn = wire::spawn_with_head(dragon.id, dragon.uuid, dragon.pose, kind, head);
        let conn = &mut *session.conn;
        conn.send(0, &[])?;
        conn.send(wire::ADD_ENTITY, &spawn)?;
        metadata(conn, &dragon, None)?;
        conn.send(0, &[])?;
        conn.send(
            wire::ENTITY_POSITION_SYNC,
            &wire::position(dragon.id, dragon.pose),
        )?;
        Ok(Self {
            last: dragon,
            flight: Flight::new(dragon.pose, dragon.ticks, 0),
            revision: 0,
        })
    }

    fn update(&mut self, session: &mut Session<'_>, dragon: Dragon) -> io::Result<()> {
        let hit = self.last.hurts != dragon.hurts;
        if self.last.command_swing.sequence != dragon.command_swing.sequence
            && let Some(animation) = dragon.command_swing.animation
        {
            session.conn.send(123, &animation.body(dragon.id))?;
        }
        let conn = &mut *session.conn;
        if hit {
            let damage = match (dragon.crystal, dragon.attacker) {
                (Some(_), Some(_)) => "minecraft:player_explosion",
                (Some(_), None) => "minecraft:explosion",
                (None, _) => "minecraft:player_attack",
            };
            let kind = session
                .registry
                .id("minecraft:damage_type", damage)
                .ok_or_else(|| invalid("missing dragon damage type"))?;
            let mut bytes = wire::header(dragon.id);
            put_varint(&mut bytes, kind as usize);
            let source = |id: i32| id as usize + 1;
            put_varint(&mut bytes, dragon.attacker.map_or(0, source));
            put_varint(
                &mut bytes,
                dragon.crystal.or(dragon.attacker).map_or(0, source),
            );
            bytes.push(0);
            conn.send(25, &bytes)?;
        }
        if dying(&dragon) && !dying(&self.last) {
            let mut event = dragon.id.to_be_bytes().to_vec();
            event.push(3);
            conn.send(crate::armor::ENTITY_EVENT, &event)?;
        }
        if hit || self.last.health != dragon.health || self.last.phase != dragon.phase {
            self.revision = self.revision.wrapping_add(1);
        }
        // Canvas's SET_ENTITY_MOTION filter always exempts EnderDragon.
        self.flight.update(
            dragon.id,
            dragon.pose,
            dragon.ticks,
            self.revision,
            false,
            &mut |id, data| conn.send(id, data),
        )?;
        metadata(conn, &dragon, Some(&self.last))?;
        if hit {
            conn.send(
                wire::SET_ENTITY_MOTION,
                &wire::motion(dragon.id, dragon.pose.motion),
            )?;
        }
        self.last = dragon;
        Ok(())
    }
}
