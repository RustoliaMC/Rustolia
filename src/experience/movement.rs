use super::{Collector, Orb, OrbSettings, OrbTick};
use crate::drops::motion::{Blocks, Lids, bounded_motion};
use crate::fluids::{FluidKind, Fluids};
use crate::physics::{EPSILON, collide};
use crate::random::{LegacyRandomSource, RandomSource};
use crate::registry::RegistrySnapshot;
use std::io;

fn cell(pos: [f64; 3]) -> [i32; 3] {
    pos.map(|v| v.floor() as i32)
}
fn length_sqr(v: [f64; 3]) -> f64 {
    v.into_iter().map(|n| n * n).sum()
}

impl Orb {
    fn target<'a>(&self, players: &'a [Collector]) -> Option<&'a Collector> {
        let mut nearest = None;
        let mut best = 64.;
        for player in players {
            if !(0.0..=4.0).contains(&player.eye_height) {
                continue;
            }
            let distance = length_sqr(std::array::from_fn(|i| player.pos[i] - self.pose.pos[i]));
            if Some(player.id) == self.following && distance <= 64. {
                return Some(player);
            }
            if distance < best {
                best = distance;
                nearest = Some(player);
            }
        }
        nearest
    }

    /// The caller passes living, non-spectator players. A target stays
    /// attached until it disappears or moves outside the eight-block radius.
    pub fn tick(
        &mut self,
        settings: &OrbSettings,
        registry: &RegistrySnapshot,
        players: &[Collector],
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
    ) -> io::Result<OrbTick> {
        self.tick_with_fluids(settings, registry, players, None, block)
    }

    pub fn tick_with_fluids(
        &mut self,
        settings: &OrbSettings,
        registry: &RegistrySnapshot,
        players: &[Collector],
        fluids: Option<&Fluids>,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
    ) -> io::Result<OrbTick> {
        self.tick_with_lids(
            settings,
            registry,
            players,
            fluids,
            block,
            &Lids::default(),
            |_, _| Ok(true),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tick_with_lids(
        &mut self,
        settings: &OrbSettings,
        registry: &RegistrySnapshot,
        players: &[Collector],
        fluids: Option<&Fluids>,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
        lids: &Lids,
        inside: impl FnMut(&Orb, crate::drops::contact::Column) -> io::Result<bool>,
    ) -> io::Result<OrbTick> {
        if self.is_removed() || self.pose.pos[1] < f64::from(settings.min_y) - 64. {
            self.count = 0;
            return Ok(OrbTick {
                removed: true,
                ..Default::default()
            });
        }
        self.pose.motion = bounded_motion(self.pose.motion);
        self.pose.validate()?;
        let mut blocks = Blocks { registry, block };
        if !lids.pushes.is_empty() {
            let body = self.bounds();
            blocks.push_lids(&mut self.pose, body, lids)?;
        }
        let old = self.pose;
        let [x, y, z] = old.pos;
        let mut delta = old.motion;
        let tick = self.ticks.wrapping_add(1);
        let seed = i64::from_be_bytes(self.uuid()[..8].try_into().unwrap()) ^ i64::from(tick);
        let body = self.bounds();
        let embedded = !blocks.lid_obstacles(body, lids)?.is_empty();
        let eye = y + f64::from(0.5f32 * 0.85);
        let eye_cell = cell([x, eye, z]);
        let mut immersed = None;
        let in_water = if let Some(table) = fluids {
            let contact = blocks.contact(table, body, eye)?;
            immersed = Some(contact.depth(FluidKind::Lava) > 0.);
            delta = contact.push(delta, false, table.fast_lava());
            contact.eyes_inside(FluidKind::Water)
        } else if let Some(("water", height)) = blocks.fluid(eye_cell)? {
            eye <= f64::from(eye_cell[1]) + f64::from(height)
                || matches!(
                    blocks.fluid([eye_cell[0], eye_cell[1] + 1, eye_cell[2]])?,
                    Some(("water", _))
                )
        } else {
            false
        };
        let gravity = if self.no_gravity { 0. } else { 0.03 };
        if in_water {
            delta[0] *= f64::from(0.99f32);
            delta[2] *= f64::from(0.99f32);
            delta[1] = (delta[1] + f64::from(0.0005f32)).min(f64::from(0.06f32));
        } else if !embedded {
            delta[1] -= gravity;
        }
        if blocks
            .fluid(cell(old.pos))?
            .is_some_and(|(name, _)| name == "lava")
        {
            let mut random = LegacyRandomSource::new(seed);
            let mut wobble = || f64::from((random.next_float() - random.next_float()) * 0.2);
            delta = [wobble(), f64::from(0.2f32), wobble()];
        }
        let target = self.target(players);
        let mut sync = false;
        if let Some(player) = target {
            let mut toward = std::array::from_fn(|i| player.pos[i] - old.pos[i]);
            toward[1] = player.pos[1] + player.eye_height / 2. - y;
            let dist = length_sqr(toward).sqrt();
            if dist >= f64::from(1.0e-5f32) {
                let power = 1. - dist / 8.;
                for i in 0..3 {
                    delta[i] += toward[i] / dist * (power * power * 0.1);
                }
            }
        } else if embedded
            && !blocks
                .lid_obstacles(body.translated(delta), lids)?
                .is_empty()
        {
            blocks.eject([x, y + 0.25, z], &mut delta, seed)?;
            sync = true;
        }
        delta = bounded_motion(delta);
        let obstacles = blocks.lid_obstacles(body.swept(delta), lids)?;
        let movement = collide(body, delta, &obstacles);
        let z_first = delta[0].abs() < delta[2].abs();
        let mut next = old;
        if length_sqr(movement) > EPSILON || length_sqr(delta) - length_sqr(movement) < EPSILON {
            next.pos = std::array::from_fn(|i| old.pos[i] + movement[i]);
        }
        let [x, y, z] = next.pos;
        let below = blocks.at(cell([x, y - f64::from(0.999999f32), z]))?;
        let here = blocks.at(cell(next.pos))?;
        let mut speed = here.map_or(1., |(_, meta)| meta.speed_factor);
        if speed == 1.
            && !here.is_some_and(|(state, _)| {
                matches!(
                    state.name.as_str(),
                    "minecraft:water" | "minecraft:bubble_column"
                )
            })
        {
            speed = below.map_or(1., |(_, meta)| meta.speed_factor);
        }
        let vertical = delta[1] != movement[1];
        next.grounded = vertical && delta[1] < 0.;
        let friction = if next.grounded {
            0.98f32 * below.map_or(0.6, |(_, meta)| meta.friction)
        } else {
            0.98
        };
        for i in [0, 2] {
            if (delta[i] - movement[i]).abs() >= f64::from(1.0e-5f32) {
                delta[i] = -delta[i] * 0.;
            }
            delta[i] *= f64::from(speed);
        }
        next.motion = delta.map(|n| n * f64::from(friction));
        if vertical {
            next.motion[1] = if next.grounded && delta[1] < -gravity {
                -delta[1] * 0.4
            } else {
                0.
            };
        }
        next.motion = bounded_motion(next.motion);
        next.validate()?;
        self.fire_contact(settings, &mut blocks, &mut next, z_first, immersed, inside)?;
        self.pose = next;
        sync |= blocks.slide_on_honey(self.bounds(), &mut self.pose)?;
        if sync {
            self.hints.syncs = self.hints.syncs.wrapping_add(1);
        }
        self.following = target.map(|p| p.id);
        self.ticks = tick;
        self.ticks_lived = self.ticks_lived.wrapping_add(1);
        self.age += 1;
        if self.age >= 6000 {
            self.count = 0;
        }
        // Canvas invokes scanForMerges only at 20n+1. Its fastOrbs
        // branch additionally requires an even tick, leaving spawn merges.
        Ok(OrbTick {
            moved: next.pos != old.pos,
            needs_sync: sync,
            removed: self.is_removed(),
            merge_due: tick % 20 == 1 && !settings.fast_orbs && !self.is_removed(),
        })
    }
}
