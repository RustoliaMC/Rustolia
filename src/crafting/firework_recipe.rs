//! Special firework recipes count occupied slots. Repeated colors and
//! explosions retain their order, including in a cropped crafting grid.
use super::fireworks::{EXPLOSION, Explosion, Fireworks, dye_color};
use super::{Ingredient, Input, Item};

#[derive(Clone, Debug)]
pub(super) struct Star {
    pub shapes: Vec<(u8, Ingredient)>,
    pub trail: Ingredient,
    pub twinkle: Ingredient,
    pub fuel: Ingredient,
    pub dye: Ingredient,
    pub result: Item,
}

impl Star {
    pub(super) fn assemble(&self, grid: &Input<'_>) -> Option<Item> {
        let mut explosion = Explosion::default();
        let mut has_fuel = false;
        let mut shape = None;
        for (id, stack) in grid.occupied() {
            let flag = if self.twinkle.test(id) {
                &mut explosion.has_twinkle
            } else if self.trail.test(id) {
                &mut explosion.has_trail
            } else if self.fuel.test(id) {
                &mut has_fuel
            } else if self.dye.test(id) {
                explosion.colors.push(dye_color(&stack.id)?);
                continue;
            } else {
                let &(value, _) = self.shapes.iter().find(|(_, item)| item.test(id))?;
                if shape.replace(value).is_some() {
                    return None;
                }
                continue;
            };
            if std::mem::replace(flag, true) {
                return None;
            }
        }
        if !has_fuel || explosion.colors.is_empty() {
            return None;
        }
        if let Some(shape) = shape {
            explosion.shape = shape;
        }
        let mut output = self.result.clone();
        output.set_explosion(&explosion).ok()?;
        Some(output)
    }
}

pub(super) fn fade(
    grid: &Input<'_>,
    target: &Ingredient,
    dye: &Ingredient,
    result: &Item,
) -> Option<Item> {
    let mut source = None;
    let mut colors = Vec::new();
    for (id, stack) in grid.occupied() {
        if dye.test(id) {
            colors.push(dye_color(&stack.id)?);
        } else if !target.test(id) || source.replace(stack).is_some() {
            return None;
        }
    }
    // Exactly one target and at least two occupied slots imply a dye.
    // TransmuteRecipe keeps the source patch. withFadeColors replaces
    // any previous fade colors, even for a star with no base colors.
    let mut output = source?.clone();
    output.id.clone_from(&result.id);
    output.count = result.count;
    let mut explosion = match output.components().get(EXPLOSION) {
        Some(tag) => Explosion::parse(tag)?,
        None => Explosion::default(),
    };
    explosion.fade_colors = colors;
    output.set_explosion(&explosion).ok()?;
    Some(output)
}

pub(super) fn rocket(
    grid: &Input<'_>,
    shell: &Ingredient,
    fuel: &Ingredient,
    star: &Ingredient,
    result: &Item,
) -> Option<Item> {
    let mut shells = 0;
    let mut flight_duration = 0;
    let mut explosions = Vec::new();
    for (id, stack) in grid.occupied() {
        if shell.test(id) {
            shells += 1;
        } else if fuel.test(id) {
            flight_duration += 1;
        } else if !star.test(id) {
            return None;
        } else if let Some(tag) = stack.components().get(EXPLOSION) {
            // A plain star is consumed but contributes no explosion.
            explosions.push(Explosion::parse(tag)?);
        }
    }
    if shells != 1 || !(1..=3).contains(&flight_duration) {
        return None;
    }
    let mut output = result.clone();
    output
        .set_fireworks(&Fireworks {
            flight_duration,
            explosions,
        })
        .ok()?;
    Some(output)
}
