//! Audio follows accepted entity movement. Sculk and plugin vibration
//! listeners are resolved separately from owner snapshots.
use super::*;
use crate::protocol::sound::PLAYERS;
use crate::random::RandomSource;
use crate::registry::BlockSounds;

const CLIMBABLE: u8 = 1;
const INSIDE: u8 = 2;
const COMBINATION: u8 = 4;
const CRYSTAL: u8 = 8;
const TALL: u8 = 16;

pub(super) struct Steps {
    moved: f32,
    next: f32,
    chime_tick: i64,
    intensity: f32,
}

impl Default for Steps {
    fn default() -> Self {
        Self {
            moved: 0.,
            next: 1.,
            chime_tick: 0,
            intensity: 0.,
        }
    }
}

impl Player {
    fn peer_sound(&self, session: &Session<'_>, id: u32, volume: f32, pitch: f32) {
        session.world.effects.sound_at(
            self.pose.pos,
            id,
            PLAYERS,
            volume,
            pitch,
            Some(session.slot.id),
        );
    }

    fn step_sound(&self, session: &Session<'_>, profile: BlockSounds, muffled: bool) {
        let (volume, pitch) = if muffled { (0.05, 0.8) } else { (0.15, 1.) };
        self.peer_sound(
            session,
            profile.step,
            profile.volume * volume,
            profile.pitch * pitch,
        );
    }

    fn swimming_sound(&mut self, session: &Session<'_>, [dx, dy, dz]: [f64; 3]) {
        if let Some(id) = session
            .registry
            .id("minecraft:sound_event", "minecraft:entity.player.swim")
        {
            let speed = ((dx * dx + dz * dz) * f64::from(0.2f32) + dy * dy).sqrt() as f32;
            let pitch = 1. + (self.random.next_float() - self.random.next_float()) * 0.4;
            self.peer_sound(session, id, (speed * 0.35).min(1.), pitch);
        }
    }

    fn chime(&mut self, session: &Session<'_>) {
        let tick = session.slot.tick();
        let steps = &mut self.motion.steps;
        let elapsed = tick.saturating_sub(steps.chime_tick);
        if elapsed < 20 {
            return;
        }
        steps.intensity = (steps.intensity * 0.997f64.powf(elapsed as f64) as f32 + 0.07).min(1.);
        steps.chime_tick = tick;
        let pitch = 0.5 + steps.intensity * self.random.next_float() * 1.2;
        let volume = 0.1 + steps.intensity * 1.2;
        if let Some(id) = session.registry.id(
            "minecraft:sound_event",
            "minecraft:block.amethyst_block.chime",
        ) {
            self.peer_sound(session, id, volume, pitch);
        }
    }

    pub(super) fn step_sounds(&mut self, session: &Session<'_>, delta: [f64; 3], water: bool) {
        if self.pose.grounded && self.motion.shift {
            return;
        }
        let [x, y, z] = self.pose.pos;
        let at = |below: f32| {
            [
                x.floor() as i32,
                (y - f64::from(below)).floor() as i32,
                z.floor() as i32,
            ]
        };
        let read = |pos| {
            let state = session.view.block(pos)?;
            let meta = session.registry.chunk_metadata(&state)?;
            if meta.is_air {
                return None;
            }
            Some((
                session.world.block_sounds(session.registry, &state)?,
                meta.step_flags,
            ))
        };
        let mut support = at(1.0e-5);
        let mut under = read(support);
        if self.pose.grounded && under.is_none() {
            let lower = [support[0], support[1] - 1, support[2]];
            if let Some(tall) = read(lower).filter(|(_, flags)| *flags & TALL != 0) {
                support = lower;
                under = Some(tall);
            }
        }
        let [dx, dy, dz] = delta;
        let climb = under.is_some_and(|(_, flags)| flags & CLIMBABLE != 0);
        let distance = (dx * dx + dz * dz + if climb { dy * dy } else { 0. }).sqrt();
        let steps = &mut self.motion.steps;
        steps.moved += (distance * f64::from(0.6f32)) as f32;
        if steps.moved <= steps.next {
            return;
        }
        let Some((_, flags)) = under else { return };
        let effect = if flags & TALL != 0 { support } else { at(0.2) };
        let surface = if effect == support {
            under
        } else {
            read(effect)
        };
        let walking = self.pose.grounded || (self.motion.stance == Stance::Crouching && dy == 0.);
        let audible = surface
            .filter(|(_, flags)| !self.motion.swimming && (walking || flags & CLIMBABLE != 0));
        let stepped = audible.is_some() || (!self.motion.swimming && (walking || climb));
        if !stepped && !water {
            return;
        }
        steps.next = steps.moved.floor() + 1.;
        if water && (!stepped || audible.is_some()) {
            self.swimming_sound(session, delta);
        }
        let Some((profile, flags)) = audible else {
            return;
        };
        if water {
            self.step_sound(session, profile, true);
        } else if let Some((above, layer)) = read([effect[0], effect[1] + 1, effect[2]])
            .filter(|(_, flags)| flags & (INSIDE | COMBINATION) != 0)
        {
            self.step_sound(session, above, false);
            if layer & COMBINATION != 0 {
                self.step_sound(session, profile, true);
            }
        } else {
            self.step_sound(session, profile, false);
        }
        if flags & CRYSTAL != 0 {
            self.chime(session);
        }
    }

    pub(in crate::play::game) fn landing_sounds(&self, session: &Session<'_>, big: bool) {
        let key = if big {
            "minecraft:entity.player.big_fall"
        } else {
            "minecraft:entity.player.small_fall"
        };
        if let Some(id) = session.registry.id("minecraft:sound_event", key) {
            self.peer_sound(session, id, 1., 1.);
        }
        let [x, y, z] = self.pose.pos;
        let pos = [
            x.floor() as i32,
            (y - f64::from(0.2f32)).floor() as i32,
            z.floor() as i32,
        ];
        if let Some(state) = session.view.block(pos)
            && !session.registry.is_air(&state)
            && let Some(profile) = session.world.block_sounds(session.registry, &state)
        {
            self.peer_sound(
                session,
                profile.fall,
                profile.volume * 0.5,
                profile.pitch * 0.75,
            );
        }
    }
}
