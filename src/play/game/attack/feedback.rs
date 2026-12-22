//! Player.attackVisualEffects and damageStatsAndHearts from the pinned server.
use super::*;
use crate::protocol::sound;
use crate::random::RandomSource;

mod smash;

const ANIMATE: u32 = 2;
const LEVEL_PARTICLES: u32 = 48;

fn sound_id(session: &Session<'_>, name: &str) -> io::Result<u32> {
    session
        .registry
        .id("minecraft:sound_event", name)
        .ok_or_else(|| invalid("missing attack sound"))
}

impl Player {
    pub(in crate::play::game) fn sync_attack_speed(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let key = crate::attributes::Key::AttackSpeed;
        if self.equipment_attribute_keys.contains(&key) || self.equipment_affected(key) {
            return self.publish_attributes(session);
        }
        let mut body = crate::drops::wire::header(session.slot.id);
        body.push(1);
        let held = self.inventory[self.selected]
            .as_ref()
            .and_then(|item| held_speed(&item.id));
        self.life.effects.attack_speed().write(
            &mut body,
            session.registry,
            held,
            session
                .world
                .combat_settings()
                .restore_old_attack_delay_mechanics,
        )?;
        session.conn.send(crate::armor::UPDATE_ATTRIBUTES, &body)
    }

    pub(super) fn attack_sound_peers(&self, session: &Session<'_>, name: &str) -> io::Result<u32> {
        let id = sound_id(session, name)?;
        session.world.effects.sound_at(
            self.pose.pos,
            id,
            sound::PLAYERS,
            1.,
            1.,
            Some(session.slot.id),
        );
        Ok(id)
    }

    /// Paper plays to other players through the level and sends a separate
    /// packet to the attacker using the player's own random source.
    pub(super) fn attack_sound(&mut self, session: &mut Session<'_>, name: &str) -> io::Result<()> {
        let id = self.attack_sound_peers(session, name)?;
        session.conn.send(
            sound::SOUND,
            &sound::packet(
                id,
                sound::PLAYERS,
                self.pose.pos,
                1.,
                1.,
                self.random.next_long(),
            ),
        )
    }
}

/// ClientboundAnimatePacket identifies the target but goes to everyone
/// tracking the attacker, including the attacker.
pub(super) fn animate(session: &mut Session<'_>, entity: i32, action: u8) -> io::Result<()> {
    let mut data = Vec::with_capacity(6);
    put_varint(&mut data, entity as usize);
    data.push(action);
    session.entity_event(ANIMATE, &data)
}

pub(super) fn damage_hearts(
    session: &mut Session<'_>,
    center: [f64; 3],
    lost: f32,
) -> io::Result<()> {
    particles(
        session,
        "minecraft:damage_indicator",
        None,
        center,
        [0.1, 0., 0.1, 0.2, 0.2, 0.2],
        (lost * 0.5) as usize,
    )
}

pub(super) fn sweep(
    session: &mut Session<'_>,
    center: [f64; 3],
    [dx, dz]: [f32; 2],
) -> io::Result<()> {
    // A count of zero requests one directional particle.
    particles(
        session,
        "minecraft:sweep_attack",
        None,
        center,
        [dx, 0., dz, 0., 0., 0.],
        0,
    )
}

pub(in crate::play::game) fn particles(
    session: &mut Session<'_>,
    name: &str,
    block: Option<u32>,
    center: [f64; 3],
    motion: [f32; 6],
    count: usize,
) -> io::Result<()> {
    let id = session
        .registry
        .id("minecraft:particle_type", name)
        .ok_or_else(|| invalid("missing attack particle"))?;
    let mut payload = Vec::with_capacity(56);
    put_varint(&mut payload, id as usize);
    if let Some(state) = block {
        put_varint(&mut payload, state as usize); // BlockParticleOption
    }
    payload.extend([0, 0]); // overrideLimiter, alwaysShow
    for coordinate in center {
        payload.extend(coordinate.to_be_bytes());
    }
    // ClientboundLevelParticlesPacket carries a spread and a speed per axis.
    for value in motion {
        payload.extend(value.to_be_bytes());
    }
    put_varint(&mut payload, count);
    payload.push(0); // RandomizationType.DEFAULT
    if let Some(players) = session.world.effects.recipients.get() {
        players.broadcast(
            center,
            32.,
            Packet {
                id: LEVEL_PARTICLES,
                payload,
            },
        );
    }
    session.flush_effects(false)
}
