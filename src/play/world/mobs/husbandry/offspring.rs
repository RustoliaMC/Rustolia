//! AbstractHorse.createOffspringAttribute uses the mean of three draws.
//! Reflect results across a bound instead of clipping them to an endpoint.
use super::*;

fn inherit(a: f64, b: f64, min: f32, max: f32, rng: &mut impl RandomSource) -> f64 {
    let (min, max) = (f64::from(min), f64::from(max));
    let (a, b) = (a.clamp(min, max), b.clamp(min, max));
    let margin = 0.15 * (max - min);
    let range = (a - b).abs() + margin * 2.;
    let quality = (rng.next_double() + rng.next_double() + rng.next_double()) / 3. - 0.5;
    let value = (a + b) / 2. + range * quality;
    if value > max {
        max - (value - max)
    } else if value < min {
        min + (min - value)
    } else {
        value
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn offspring(
        &self,
        parent: &Mob,
        partner: &Mob,
        chunk: &crate::chunk::ChunkData,
        rng: &mut impl RandomSource,
    ) -> io::Result<Mob> {
        let kind = match (parent.kind, partner.kind) {
            (Kind::Horse, Kind::Donkey) | (Kind::Donkey, Kind::Horse) => Kind::Mule,
            _ => parent.kind,
        };
        let mut child = self.spawn(kind, parent.pose.pos, false)?;
        child.age = child.kind.baby_start_age();
        if kind == Kind::Nautilus && parent.horse.tamed {
            child.horse.tamed = true;
            child.horse.owner = parent.horse.owner;
        }
        if let Some(goat) = &mut child.goat {
            goat.initialize(rng);
            let donor = if rng.next_boolean() { parent } else { partner };
            goat.screaming =
                donor.goat.as_ref().is_some_and(|g| g.screaming) || rng.next_double() < 0.02;
        }
        if kind == Kind::Axolotl {
            child.fish.axolotl = if rng.next_bounded(1200) == 0 {
                // The rare pool has one member but random selection still draws.
                rng.next_bounded(1);
                4
            } else if rng.next_boolean() {
                parent.fish.axolotl
            } else {
                partner.fish.axolotl
            };
            child.persistent = true;
        }
        if matches!(kind, Kind::Wolf | Kind::Cat) {
            let inherited = if rng.next_boolean() { parent } else { partner };
            if kind == Kind::Wolf {
                child.wolf.variant = inherited.wolf.variant;
            } else {
                // Cat.getBreedOffspring retains the default sound set, and
                // only a successful tame orders an adult or kitten to sit.
                child.cat.variant = inherited.cat.variant;
            }
            if let Some(owner) = parent.wolf.owner {
                child.wolf.owner = Some(owner);
                child.health = child.max_health();
                child.wolf.collar = crate::mobs::offspring::offspring_color(
                    parent.wolf.collar,
                    partner.wolf.collar,
                    &mut reward_random()?,
                );
            }
            if kind == Kind::Wolf {
                child.wolf.sound = crate::mobs::Wolf::random_sound(rng);
            }
        } else if let Some(fox) = &mut child.fox {
            let donor = if rng.next_boolean() { parent } else { partner };
            fox.snow = donor.fox.as_ref().is_some_and(|p| p.snow);
            if parent.id != partner.id {
                let mut breeders = [parent.love_cause, partner.love_cause]
                    .into_iter()
                    .flatten();
                fox.trusted[0] = breeders.next();
                fox.trusted[1] = breeders.next().filter(|id| Some(*id) != fox.trusted[0]);
            }
        } else if let (Some(child_genes), Some(a), Some(b)) =
            (&mut child.panda, &parent.panda, &partner.panda)
        {
            child_genes.inherit(a, b, rng);
            child.health = child.max_health();
        } else if kind == Kind::Rabbit {
            let point = parent.pose.pos.map(|x| x.floor() as i32);
            let [x, y, z] = self.biomes.zoomed_cell(point);
            let [a, b, c] = point;
            let name = chunk
                .biome(x, y, z)
                .or_else(|| chunk.biome(a, b, c))
                .ok_or_else(|| invalid("missing rabbit breeding biome"))?;
            let random = crate::play::world::farming::precipitation::with_level_random(|level| {
                Ok(Mob::rabbit_variant(&name.to_string_lossy(), level))
            })?;
            child.rabbit.variant = if rng.next_bounded(20) == 0 {
                random
            } else if rng.next_boolean() {
                partner.rabbit.variant
            } else {
                parent.rabbit.variant
            };
        } else if kind == Kind::Sheep {
            child.wool_color = crate::mobs::offspring::offspring_color(
                parent.wool_color,
                partner.wool_color,
                &mut reward_random()?,
            );
        } else if matches!(kind, Kind::Cow | Kind::Pig) {
            // Variant donors are still selected when the only available
            // phenotype is temperate, including spawn egg offspring.
            rng.next_boolean();
        } else if kind == Kind::Chicken {
            child.chicken_variant =
                if rng.next_boolean() { parent } else { partner }.chicken_variant;
        } else if kind.horse_family()
            && !kind.undead_horse()
            && !matches!(parent.kind, Kind::Mule | Kind::Camel)
        {
            let (a, b, baby) = (&parent.horse, &partner.horse, &mut child.horse);
            if kind == Kind::Horse {
                let coat = match rng.next_bounded(9) {
                    0..=3 => a.variant & 255,
                    4..=7 => b.variant & 255,
                    _ => rng.next_bounded(7),
                };
                let marks = match rng.next_bounded(5) {
                    0..=1 => (a.variant >> 8) & 255,
                    2..=3 => (b.variant >> 8) & 255,
                    _ => rng.next_bounded(5),
                };
                baby.variant = coat | (marks << 8);
            }
            baby.max_health = inherit(
                f64::from(a.max_health),
                f64::from(b.max_health),
                15.,
                30.,
                rng,
            ) as f32;
            baby.jump = inherit(a.jump, b.jump, 0.4, 1., rng);
            baby.speed = inherit(a.speed, b.speed, 0.1125, 0.3375, rng);
            child.health = baby.max_health;
            if kind.llama() {
                let limit = i32::from(a.strength.max(b.strength));
                let strength = 1 + rng.next_bounded(limit) as u8;
                baby.strength = (strength + u8::from(rng.next_float() < 0.03)).min(5);
                baby.variant = if rng.next_boolean() {
                    a.variant
                } else {
                    b.variant
                };
                child.persistent = kind == Kind::TraderLlama;
            }
        }
        Ok(child)
    }
}
