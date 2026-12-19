//! MinecartFurnace. The fuel item sets the horizontal push to the full
//! player-to-cart offset. Even a fueled furnace can be stationary.
use super::*;
use crate::nbt::{Compound, Tag};

const FUEL: i16 = 3600;
const MAX: i16 = 32_000;

#[derive(Clone, Debug, Default)]
pub(super) struct Engine {
    fuel: i16,
    push: [f64; 3],
    lit: bool,
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Engine {
    pub(super) fn propel(&mut self, motion: &mut [f64; 3], wet: bool) {
        let len = dot(self.push, self.push);
        if len > 1e-7 {
            let flat = |[x, _, z]: [f64; 3]| x * x + z * z;
            if flat(self.push) > 1e-4 && flat(*motion) > 0.001 {
                // Vec3.projectedOn uses the whole movement, including its
                // gravity component. Normalizing retains the old magnitude.
                let product = dot(self.push, *motion);
                let scale = 1. / dot(*motion, *motion);
                let projection = motion.map(|v| v * product * scale);
                let size = dot(projection, projection).sqrt();
                self.push = if size < f64::from(1e-5f32) {
                    [0.; 3]
                } else {
                    projection.map(|v| v / size * len.sqrt())
                };
            }
            for i in [0, 2] {
                motion[i] = motion[i] * 0.8 + self.push[i];
                if wet {
                    motion[i] *= 0.1;
                }
            }
        } else {
            motion[0] *= 0.98;
            motion[2] *= 0.98;
        }
    }

    pub(super) fn tick(&mut self) {
        if self.fuel > 0 {
            self.fuel -= 1;
        }
        self.lit = self.fuel > 0;
        if !self.lit {
            self.push = [0.; 3];
        }
    }
}

impl Boat {
    pub(in crate::play) const FURNACE_CART: &'static str = "minecraft:furnace_minecart";

    pub(in crate::play) fn fueled(&self) -> bool {
        self.engine.as_ref().is_some_and(|engine| engine.lit)
    }

    pub(in crate::play::world::mobs) fn save_engine(
        &self,
        fields: &mut Compound,
    ) -> io::Result<()> {
        if let Some(engine) = &self.engine {
            // The largest accepted player interaction range is eight blocks,
            // plus the cart's half diagonal.
            if !(0..=MAX).contains(&engine.fuel)
                || !(0.0..=81. + 1e-12).contains(&dot(engine.push, engine.push))
            {
                return Err(invalid("invalid furnace minecart engine"));
            }
            fields.insert("Fuel", Tag::Short(engine.fuel));
            fields.insert("PushX", Tag::Double(engine.push[0].to_bits()));
            fields.insert("PushZ", Tag::Double(engine.push[2].to_bits()));
        }
        Ok(())
    }

    pub(in crate::play::world::mobs) fn load_engine(
        &mut self,
        fields: &Compound,
    ) -> io::Result<()> {
        if let Some(engine) = &mut self.engine {
            let (Some(&Tag::Short(fuel)), Some(&Tag::Double(x)), Some(&Tag::Double(z))) =
                (fields.get("Fuel"), fields.get("PushX"), fields.get("PushZ"))
            else {
                return Err(invalid("incomplete furnace minecart engine"));
            };
            engine.fuel = fuel.clamp(0, MAX);
            let [x, z] = [x, z].map(f64::from_bits);
            let length = x.hypot(z);
            engine.push = if !length.is_finite() {
                [0.; 3]
            } else if length > 9. {
                [x / length * 9., 0., z / length * 9.]
            } else {
                [x, 0., z]
            };
        }
        Ok(())
    }
}

impl World {
    pub(in crate::play) fn fuel_cart(
        &self,
        view: &View,
        actor: &roster::Slot,
        id: i32,
        fuel: bool,
    ) -> io::Result<Option<bool>> {
        if (self.copied() && !self.in_place_java()) || self.ground.get().is_none() {
            return Ok(None);
        }
        let owner = self.live.clone();
        let simulation = self.mobs.clone();
        let Some(sim) = simulation.get() else {
            return Ok(None);
        };
        let border = self.border_at(sim.clock.game_time());
        let center = view.center;
        let player = actor.id;
        let profile = actor.profile_id;
        self.ground_call(view, Some(actor), move |_, chunks, claim| {
            let sim = simulation.get().unwrap();
            let Some((eye, creative)) = sim.players.chest_viewer(player, profile) else {
                return claim.respond(None);
            };
            let Some(cart) = sim.find_boat(center, id).filter(|c| c.engine.is_some()) else {
                return claim.respond(None);
            };
            let key = cart.pose.chunk();
            let [x, _, z] = cart.pose.pos;
            let half = border.size * 0.5;
            if !owner.owns(key)
                || !chunks.get(&key).is_some_and(|c| sim.gameplay_editable(c))
                || !(border.center_x - half..border.center_x + half).contains(&x.floor())
                || !(border.center_z - half..border.center_z + half).contains(&z.floor())
                || !roster::combat::reachable(eye, &cart.body(), if creative { 8. } else { 6. })
            {
                return claim.respond(None);
            }
            if !fuel {
                return claim.respond(Some(false));
            }
            let _checkpoint = sim.rewards.read().unwrap();
            claim.commit(|| {
                let mut groups = sim.boats.lock().unwrap();
                let Some(engine) = groups
                    .get_mut(&key)
                    .and_then(|g| {
                        g.iter_mut()
                            .find(|c| c.id == id && c.uuid == cart.uuid && c.pose == cart.pose)
                    })
                    .and_then(|c| c.engine.as_mut())
                else {
                    return Ok(None);
                };
                if engine.fuel > MAX - FUEL {
                    return Ok(Some(false));
                }
                engine.fuel += FUEL;
                engine.push = [x - eye[0], 0., z - eye[2]];
                Ok(Some(true))
            })
        })
    }
}
