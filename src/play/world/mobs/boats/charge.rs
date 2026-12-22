//! MinecartTNT. An activator starts the fuse during the rail step. The
//! cart's own tick then counts down and explodes on entry with fuse zero.
use super::collisions::clamp_vehicle_motion;
use super::*;
use crate::nbt::{Compound, Tag};
use crate::play::{TntAction, TntSource};
use crate::random::RandomSource;
use farming::blast::{BlastSource, MAX_TNT_POWER};

#[derive(Clone, Debug)]
pub(super) struct Charge {
    fuse: i32,
    power: f32,
    factor: f32,
    owner: Option<[u8; 16]>,
    pub(super) activate: bool,
    collision: bool,
    fall: f64,
    landed: f64,
}

impl Default for Charge {
    fn default() -> Self {
        Self {
            fuse: -1,
            power: 4.,
            factor: 1.,
            owner: None,
            activate: false,
            collision: false,
            fall: 0.,
            landed: 0.,
        }
    }
}

impl Charge {
    fn explosion_power(&self, force: f64, roll: f64) -> f32 {
        let force = crate::drops::motion::finite_or_zero(force).clamp(0., 5.);
        (f64::from(self.power) + f64::from(self.factor) * roll * 1.5 * force) as f32
    }

    pub(super) fn reset_fall(&mut self) {
        self.fall = 0.;
    }

    pub(super) fn moved(
        &mut self,
        requested: [f64; 3],
        actual: [f64; 3],
        rail: bool,
        grounded: bool,
        wet: bool,
    ) {
        self.collision = [0, 2]
            .into_iter()
            .any(|i| (requested[i] - actual[i]).abs() > 1e-5);
        if rail || wet {
            self.fall = 0.;
        }
        if grounded {
            self.landed = std::mem::take(&mut self.fall);
        } else if actual[1].is_finite() && actual[1] < 0. {
            // Fall force is capped at five when the explosion is primed.
            self.fall = (self.fall - actual[1]).min(50.);
        }
    }
}

impl Boat {
    pub(in crate::play) const TNT_CART: &'static str = "minecraft:tnt_minecart";
    pub(in crate::play::world::mobs) fn save_charge(
        &self,
        fields: &mut Compound,
    ) -> io::Result<()> {
        let Some(c) = &self.charge else { return Ok(()) };
        if c.fuse < -1
            || !(0.0..=MAX_TNT_POWER).contains(&c.power)
            || !(0.0..=MAX_TNT_POWER).contains(&c.factor)
        {
            return Err(invalid("invalid TNT minecart"));
        }
        fields.insert("fuse", Tag::Int(c.fuse));
        if c.power != 4. {
            fields.insert("explosion_power", Tag::Float(c.power.to_bits()));
        }
        if c.factor != 1. {
            fields.insert("explosion_speed_factor", Tag::Float(c.factor.to_bits()));
        }
        Ok(())
    }

    pub(in crate::play::world::mobs) fn load_charge(
        &mut self,
        fields: &Compound,
    ) -> io::Result<()> {
        let Some(c) = &mut self.charge else {
            return Ok(());
        };
        let fuse = match fields.get("fuse") {
            None => -1,
            Some(&Tag::Int(fuse)) => fuse,
            _ => return Err(invalid("invalid minecart fuse")),
        };
        let number = |name: &str, default: f32, max: f32| match fields.get(name) {
            None => Ok(default),
            Some(&Tag::Float(bits)) if (0.0..=max).contains(&f32::from_bits(bits)) => {
                Ok(f32::from_bits(bits))
            }
            _ => Err(invalid("invalid TNT minecart power")),
        };
        if fuse < -1 {
            return Err(invalid("invalid minecart fuse"));
        }
        let power = number("explosion_power", 4., MAX_TNT_POWER)?;
        let factor = number("explosion_speed_factor", 1., MAX_TNT_POWER)?;
        c.fuse = fuse;
        c.power = power;
        c.factor = factor;
        Ok(())
    }

    fn tnt_actor(&self, player: i32, fuse: i32, radius: f32) -> TntSource {
        TntSource {
            minecart: true,
            id: self.id,
            uuid: self.uuid,
            pose: self.pose,
            player,
            fuse,
            radius,
        }
    }

    fn ignite(
        &mut self,
        sim: &Simulation,
        data: &Arc<ChunkData>,
        ticks: i32,
        owner: Option<[u8; 16]>,
    ) -> bool {
        let Some(c) = &self.charge else { return false };
        if c.fuse >= 0 || !sim.clock.rules().tnt_explodes {
            return false;
        }
        let pos = self.pose.pos.map(|v| v.floor() as i32);
        let source = self.tnt_actor(-1, ticks, c.power);
        let Some((ticks, _)) = sim
            .tnt_event(data, pos, TntAction::IgniteCart(source))
            .filter(|(n, _)| n.is_finite() && *n >= 0. && n.fract() == 0.)
        else {
            return false;
        };
        let Some(charge) = self.charge.as_mut() else {
            return false;
        };
        charge.fuse = ticks as i32;
        charge.owner = owner;
        self.activations = self.activations.wrapping_add(1);
        true
    }

    pub(super) fn speed_squared(&self) -> f64 {
        let [x, _, z] = self.pose.motion;
        let [x, z] = [x, z].map(clamp_vehicle_motion);
        x * x + z * z
    }

    // A fast cart that would be destroyed instead gets a short fuse.
    // Keep the winning owner receipt responsible for the ignition sound.
    pub(super) fn ignite_on_destroy(
        &mut self,
        sim: &Simulation,
        data: &Arc<ChunkData>,
        owner: Option<[u8; 16]>,
    ) -> io::Result<bool> {
        if self.charge.as_ref().is_none_or(|c| c.fuse >= 0) {
            return Ok(false);
        }
        let mut random = reward_random()?;
        Ok(self.ignite(
            sim,
            data,
            random.next_bounded(20) + random.next_bounded(20),
            owner,
        ))
    }

    pub(super) fn tick_charge(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        pending: &mut Vec<([f64; 3], BlastSource)>,
    ) -> io::Result<bool> {
        let key = self.pose.chunk();
        let Some(loaded) = chunks.get(&key).filter(|l| {
            sim.gameplay_editable(l) && l.writing.strong_count() == 0 && live.owns(key)
        }) else {
            return Ok(true);
        };
        let data = loaded.chunk.read().unwrap().clone();
        let Some(charge) = &mut self.charge else {
            return Ok(true);
        };
        if std::mem::take(&mut charge.activate) && self.ignite(sim, &data, 80, None) {
            sim.play_tnt(chunks, self.pose.pos);
        }
        let speed = self.speed_squared();
        let Some(c) = &mut self.charge else {
            return Ok(true);
        };
        let fall = std::mem::take(&mut c.landed);
        let horizontal = std::mem::take(&mut c.collision);
        let force = if fall >= 3. {
            fall / 10.
        } else {
            let expired = c.fuse == 0;
            if c.fuse > 0 {
                let settings = sim.reload.get(sim.tnt_settings, |s| s.tnt_settings);
                if settings
                    .height_limit
                    .is_some_and(|y| self.pose.pos[1] > f64::from(y))
                {
                    return Ok(false);
                }
                c.fuse -= 1;
            }
            if !expired && !(horizontal && speed >= f64::from(0.01f32)) {
                return Ok(true);
            }
            speed.sqrt()
        };
        self.trigger_charge(sim, &data, live, force, pending)
    }

    fn trigger_charge(
        &mut self,
        sim: &Simulation,
        data: &Arc<ChunkData>,
        live: &TickWorld,
        force: f64,
        pending: &mut Vec<([f64; 3], BlastSource)>,
    ) -> io::Result<bool> {
        let Some(c) = &mut self.charge else {
            return Ok(true);
        };
        if !sim.clock.rules().tnt_explodes {
            return Ok(c.fuse < 0);
        }
        let power = c.explosion_power(force, reward_random()?.next_double());
        let owner = c.owner;
        let fuse = c.fuse;
        let player = owner
            .and_then(|uuid| {
                sim.players
                    .current_id(uuid)
                    .filter(|&id| sim.players.shot_player(id, live) == Some(uuid))
            })
            .unwrap_or(-1);
        let actor = self.tnt_actor(player, fuse, power);
        let pos = self.pose.pos.map(|v| v.floor() as i32);
        let Some((radius, fire)) = sim
            .tnt_event(data, pos, TntAction::Prime(actor))
            .filter(|(r, _)| r.is_finite() && *r >= 0.)
        else {
            if let Some(charge) = &mut self.charge {
                charge.fuse = -1;
            }
            return Ok(true);
        };
        pending.push((
            self.pose.pos,
            BlastSource::Tnt {
                source: actor,
                owner,
                radius,
                fire,
                visual: true,
                used_portal: false,
            },
        ));
        Ok(false)
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn charge_targets(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        center: ChunkPos,
    ) -> Vec<Boat> {
        let groups = self.boats.lock().unwrap();
        if groups.is_empty() {
            return Vec::new();
        }
        grid(center)
            .filter(|key| {
                live.owns(*key)
                    && chunks
                        .get(key)
                        .is_some_and(|l| self.gameplay_editable(l) && l.writing.strong_count() == 0)
            })
            .filter_map(|key| groups.get(&key))
            .flatten()
            .filter(|b| b.charge.is_some())
            .cloned()
            .collect()
    }

    // MinecartTNT.hurtServer explodes immediately on a burning arrow,
    // using the arrow's full delta rather than the cart's ground speed.
    pub(in crate::play::world::mobs) fn shot_cart(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        mut cart: Boat,
        shooter: [u8; 16],
        motion: [f64; 3],
        pending: &mut Vec<([f64; 3], BlastSource)>,
    ) -> io::Result<bool> {
        let key = cart.pose.chunk();
        let Some(cell) = chunks.get(&key).filter(|l| {
            live.owns(key) && self.gameplay_editable(l) && l.writing.strong_count() == 0
        }) else {
            return Ok(false);
        };
        let data = cell.chunk.read().unwrap().clone();
        let Some(charge) = &mut cart.charge else {
            return Ok(false);
        };
        charge.owner = (shooter != [0; 16]).then_some(shooter);
        let [x, y, z] = crate::drops::motion::bounded_motion(motion);
        let speed = x.hypot(y).hypot(z);
        let before = pending.len();
        let keep = cart.trigger_charge(self, &data, live, speed, pending)?;
        let mut groups = self.boats.lock().unwrap();
        let Some((group, index)) = groups.get_mut(&key).and_then(|group| {
            let index = group.iter().position(|c| {
                c.id == cart.id
                    && c.uuid == cart.uuid
                    && c.pose == cart.pose
                    && c.ticks == cart.ticks
                    && c.activations == cart.activations
            })?;
            Some((group, index))
        }) else {
            pending.truncate(before);
            return Ok(false);
        };
        if keep {
            group[index].charge = cart.charge;
        } else {
            group.remove(index);
            if group.is_empty() {
                groups.remove(&key);
            }
        }
        Ok(true)
    }
}

#[test]
fn tnt_cart_round_trips_full_power_and_adds_speed_before_the_prime_event() -> io::Result<()> {
    let mut cart = Boat::new(1, [1; 16], Boat::TNT_CART, Default::default());
    let mut fields = Compound::new();
    fields.insert("fuse", Tag::Int(0));
    fields.insert("explosion_power", Tag::Float(128f32.to_bits()));
    fields.insert("explosion_speed_factor", Tag::Float(128f32.to_bits()));
    cart.load_charge(&fields)?;
    let mut saved = Compound::new();
    cart.save_charge(&mut saved)?;
    assert_eq!(saved, fields);
    let charge = cart.charge.as_ref().unwrap();
    assert_eq!(charge.explosion_power(0., 0.5), 128.);
    assert_eq!(charge.explosion_power(8., 0.5), 608.);
    Ok(())
}
