//! SculkSpreader.ChargeCursor shared by world generation and live catalysts.
//! Reads outside the supplied owner window cannot support growth or movement.
mod rules;
use crate::random::RandomSource;
use crate::redstone::offset;
use rules::Cell;
pub(crate) use rules::Rules;
use std::io;

type Pos = [i32; 3];
const SPREAD: &str = "minecraft:block.sculk.spread";

pub(crate) trait Level {
    fn state(&self, pos: Pos) -> Option<u32>;
    /// A source denotes a cancellable BlockSpreadEvent. Re-growing and
    /// discharging an existing cursor use direct writes instead.
    fn set(&mut self, source: Option<Pos>, pos: Pos, id: u32) -> io::Result<bool>;
    fn sound(&mut self, pos: Pos, sound: &'static str);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub pos: Pos,
    pub charge: i32,
    pub update_delay: i32,
    pub decay_delay: i32,
    pub facings: Option<u8>,
}

fn shuffled<T, const N: usize>(mut values: [T; N], rng: &mut impl RandomSource) -> [T; N] {
    for n in (2..=N).rev() {
        values.swap(n - 1, rng.next_bounded(n as i32) as usize);
    }
    values
}

impl Cursor {
    pub(crate) fn new(pos: Pos, charge: i32) -> Self {
        Self {
            pos,
            charge,
            decay_delay: 1,
            update_delay: 0,
            facings: None,
        }
    }

    pub(crate) fn update(
        &mut self,
        rules: &Rules,
        level: &mut impl Level,
        origin: Pos,
        random: &mut impl RandomSource,
        worldgen: bool,
    ) -> io::Result<()> {
        if self.charge <= 0 {
            return Ok(());
        }
        if (0..3).any(|i| self.pos[i].abs_diff(origin[i]) > 1024) {
            self.charge = 0;
            return Ok(());
        }
        if self.update_delay > 0 {
            self.update_delay -= 1;
            return Ok(());
        }
        let Some(mut block) = rules.get(level, self.pos) else {
            return Ok(());
        };
        let spread = if block.sculk || block.vein {
            rules.spread(level, self.pos, block, false)?
        } else {
            match self.facings {
                None => rules.spread(level, self.pos, block, true)?,
                Some(0) => rules.spread(level, self.pos, block, false)?,
                Some(mask) => rules.regrow(level, self.pos, block, mask)?,
            }
        };
        if spread {
            if !block.sculk
                && let Some(next) = rules.get(level, self.pos)
            {
                block = next;
            }
            level.sound(self.pos, SPREAD);
        }
        let rate = if worldgen { 5 } else { 10 };
        if block.vein {
            if rules.deposit(level, origin, self.pos, random, worldgen)? {
                self.charge -= 1;
            } else if random.next_bounded(rate) == 0 {
                self.charge /= 2;
            }
        } else if block.sculk {
            if random.next_bounded(rate) == 0 {
                self.grow(rules, level, origin, random, worldgen)?;
            }
        } else if self.decay_delay == 0 {
            self.charge = 0;
        }
        if self.charge <= 0 {
            return rules.discharge(level, self.pos, block);
        }
        let mut state = block;
        if let Some(next) = rules.movement(level, self.pos, origin, random, worldgen) {
            rules.discharge(level, self.pos, block)?;
            self.pos = next;
            if let Some(new) = rules.get(level, next) {
                state = new;
            }
        } else if worldgen {
            rules.discharge(level, self.pos, block)?;
            self.charge = 0;
            return Ok(());
        }
        if state.sculk || state.vein {
            self.facings = Some(state.faces);
        }
        self.decay_delay = if block.sculk || block.vein { 1 } else { 0 };
        self.update_delay = 1;
        Ok(())
    }

    fn grow(
        &mut self,
        rules: &Rules,
        level: &mut impl Level,
        origin: Pos,
        random: &mut impl RandomSource,
        worldgen: bool,
    ) -> io::Result<()> {
        let (cost, radius, rate) = if worldgen { (50, 1, 10) } else { (10, 4, 5) };
        let d2 = (0..3)
            .map(|i| (origin[i] - self.pos[i]).pow(2))
            .sum::<i32>();
        let close = d2 < radius * radius;
        let above = offset(self.pos, 1);
        if !close
            && rules.get(level, above).is_some_and(|s| s.empty)
            && rules.can_grow(level, self.pos)
        {
            if random.next_bounded(cost) < self.charge {
                let wet = usize::from(rules.get(level, above).is_some_and(|s| s.source_water));
                let (id, sound) = if random.next_bounded(11) == 0 {
                    (
                        rules.shrieker[usize::from(worldgen)][wet],
                        "minecraft:block.sculk_shrieker.place",
                    )
                } else {
                    (rules.sensor[wet], "minecraft:block.sculk_sensor.place")
                };
                if level.set(Some(origin), above, id)? {
                    level.sound(self.pos, sound);
                }
            }
            self.charge = (self.charge - cost).max(0);
        } else if random.next_bounded(rate) == 0 {
            let distance = f64::from(d2).sqrt() as f32 - radius as f32;
            let factor = (distance * distance / (24 - radius).pow(2) as f32).min(1.);
            self.charge -= if close {
                1
            } else {
                ((self.charge as f32 * factor * 0.5) as i32).max(1)
            };
        }
        Ok(())
    }
}

impl Rules {
    fn can_grow(&self, level: &impl Level, [x, y, z]: Pos) -> bool {
        let mut nearby = 0;
        for c in z - 4..=z + 4 {
            for b in y..=y + 2 {
                for a in x - 4..=x + 4 {
                    let Some(block) = self.get(level, [a, b, c]) else {
                        return false;
                    };
                    if block.inhibitor {
                        nearby += 1;
                        if nearby > 2 {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    fn vein_id(&self, faces: u8, wet: bool) -> u32 {
        self.vein[usize::from(faces) + (usize::from(wet) << 6)]
    }

    fn regrow(&self, level: &mut impl Level, pos: Pos, old: Cell, mask: u8) -> io::Result<bool> {
        if !old.empty && !old.source_water {
            return Ok(false);
        }
        let mut faces = 0u8;
        for dir in 0..6 {
            if mask & (1 << dir) != 0
                && self
                    .get(level, offset(pos, dir))
                    .is_some_and(|s| s.attach & (1 << (dir ^ 1)) != 0)
            {
                faces |= 1 << dir;
            }
        }
        if faces == 0 {
            return Ok(false);
        }
        level.set(None, pos, self.vein_id(faces, old.source_water))
    }

    // MultifaceSpreader tries the source space, the same plane, then the
    // far side of a corner. The source mask stays fixed throughout the loop.
    fn spread(
        &self,
        level: &mut impl Level,
        source: Pos,
        block: Cell,
        same_space: bool,
    ) -> io::Result<bool> {
        let mut changed = false;
        for from in 0..6 {
            if block.vein && block.faces & (1 << from) == 0 {
                continue;
            }
            for dir in 0..6 {
                changed |= self.spread_one(level, source, block, from, dir, same_space)?;
            }
        }
        Ok(changed)
    }

    fn spread_one(
        &self,
        level: &mut impl Level,
        source: Pos,
        block: Cell,
        from: usize,
        dir: usize,
        same_space: bool,
    ) -> io::Result<bool> {
        if from / 2 == dir / 2 || block.faces & (1 << dir) != 0 {
            return Ok(false);
        }
        let next = offset(source, dir);
        let candidates = [(source, dir), (next, from), (offset(next, from), dir ^ 1)];
        for &(pos, face) in &candidates[..if same_space { 1 } else { 3 }] {
            let Some(old) = self.get(level, pos) else {
                continue;
            };
            if !old.replace || old.faces & (1 << face) != 0 {
                continue;
            }
            let Some(support) = self.get(level, offset(pos, face)) else {
                continue;
            };
            if support.excluded || support.attach & (1 << (face ^ 1)) == 0 {
                continue;
            }
            if pos != source
                && pos != next
                && self
                    .get(level, offset(source, face ^ 1))
                    .is_none_or(|s| s.sturdy & (1 << face) != 0)
            {
                continue;
            }
            let id = self.vein_id(old.faces | (1 << face), old.source_water);
            return level.set(Some(source), pos, id);
        }
        Ok(false)
    }

    pub(crate) fn sturdy_top(&self, id: u32) -> bool {
        self.states
            .get(id as usize)
            .is_some_and(|cell| cell.sturdy & 2 != 0)
    }

    pub(crate) fn is_vein(&self, id: u32) -> bool {
        self.states.get(id as usize).is_some_and(|cell| cell.vein)
    }

    // MultifaceGrowthFeature has a different initial direction order to
    // Direction.allShuffled, which is used only for the subsequent spread.
    pub(crate) fn place_vein(
        &self,
        level: &mut impl Level,
        origin: Pos,
        random: &mut impl RandomSource,
    ) -> io::Result<bool> {
        const FACES: [usize; 6] = [1, 0, 2, 5, 3, 4];
        let Some(old) = self.get(level, origin).filter(|old| old.air_or_water) else {
            return Ok(false);
        };
        let directions = shuffled(FACES, random);
        if self.grow(level, origin, old, &directions, random)? {
            return Ok(true);
        }
        for dir in directions {
            let mut allowed = FACES.into_iter().filter(|&d| d != dir ^ 1);
            let faces: [usize; 5] =
                shuffled(std::array::from_fn(|_| allowed.next().unwrap()), random);
            // The pin resets the mutable position relative to the original
            // block on every search-range iteration. A failed probe neither
            // consumes randomness nor mutates the level.
            let next = offset(origin, dir);
            if let Some(cell) = self.get(level, next).filter(|c| c.air_or_water || c.vein)
                && self.grow(level, next, cell, &faces, random)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn grow(
        &self,
        level: &mut impl Level,
        pos: Pos,
        old: Cell,
        faces: &[usize],
        random: &mut impl RandomSource,
    ) -> io::Result<bool> {
        for &face in faces {
            let Some(support) = self
                .get(level, offset(pos, face))
                .filter(|c| c.growth_surface)
            else {
                continue;
            };
            if old.faces & (1 << face) != 0 || support.attach & (1 << (face ^ 1)) == 0 {
                return Ok(false);
            }
            let id = self.vein_id(old.faces | (1 << face), old.source_water);
            level.set(Some(pos), pos, id)?;
            if random.next_float() < 1.0 {
                for dir in shuffled([0, 1, 2, 3, 4, 5], random) {
                    if self.spread_one(level, pos, self.states[id as usize], face, dir, false)? {
                        break;
                    }
                }
            }
            return Ok(true);
        }
        Ok(false)
    }

    fn discharge(&self, level: &mut impl Level, pos: Pos, old: Cell) -> io::Result<()> {
        if !old.vein {
            return Ok(());
        }
        let mut faces = old.faces;
        for dir in 0..6 {
            if faces & (1 << dir) != 0 && self.get(level, offset(pos, dir)).is_some_and(|s| s.sculk)
            {
                faces &= !(1 << dir);
            }
        }
        let id = if faces != 0 {
            self.vein_id(faces, old.source_water)
        } else if self.get(level, pos).is_some_and(|s| s.source_water) {
            self.water
        } else {
            self.air
        };
        if level.state(pos) != Some(id) {
            level.set(None, pos, id)?;
        }
        Ok(())
    }

    fn deposit(
        &self,
        level: &mut impl Level,
        origin: Pos,
        pos: Pos,
        random: &mut impl RandomSource,
        worldgen: bool,
    ) -> io::Result<bool> {
        let Some(state) = self.get(level, pos) else {
            return Ok(false);
        };
        for face in shuffled([0, 1, 2, 3, 4, 5], random) {
            if state.faces & (1 << face) == 0 {
                continue;
            }
            let support = offset(pos, face);
            let Some(old) = self.get(level, support) else {
                continue;
            };
            if !(if worldgen {
                old.worldgen_substrate
            } else {
                old.substrate
            }) {
                continue;
            }
            if !level.set(Some(origin), support, self.sculk)? {
                return Ok(false);
            }
            level.sound(support, SPREAD);
            self.spread(level, support, self.states[self.sculk as usize], false)?;
            for dir in 0..6 {
                if dir == face ^ 1 {
                    continue;
                }
                let next = offset(support, dir);
                if let Some(block) = self.get(level, next) {
                    self.discharge(level, next, block)?;
                }
            }
            return Ok(true);
        }
        Ok(false)
    }

    fn movement(
        &self,
        level: &impl Level,
        pos: Pos,
        origin: Pos,
        random: &mut impl RandomSource,
        worldgen: bool,
    ) -> Option<Pos> {
        // BlockPos.betweenClosed, with X fastest. Both the corners and
        // the current cursor are removed before the Fisher-Yates shuffle.
        const MOVES: [Pos; 18] = [
            [0, -1, -1],
            [-1, 0, -1],
            [0, 0, -1],
            [1, 0, -1],
            [0, 1, -1],
            [-1, -1, 0],
            [0, -1, 0],
            [1, -1, 0],
            [-1, 0, 0],
            [1, 0, 0],
            [-1, 1, 0],
            [0, 1, 0],
            [1, 1, 0],
            [0, -1, 1],
            [-1, 0, 1],
            [0, 0, 1],
            [1, 0, 1],
            [0, 1, 1],
        ];
        let mut found = None;
        for delta in shuffled(MOVES, random) {
            let to = std::array::from_fn(|i| pos[i] + delta[i]);
            if worldgen && (origin[0] - to[0]).pow(2) + (origin[2] - to[2]).pow(2) > 144 {
                continue;
            }
            let Some(next) = self.get(level, to) else {
                continue;
            };
            if !next.sculk && !next.vein {
                continue;
            }
            let open = (0..3).filter(|&a| delta[a] != 0).any(|a| {
                let dir = [4, 0, 2][a] + usize::from(delta[a] > 0);
                self.get(level, offset(pos, dir))
                    .is_some_and(|cell| cell.sturdy & (1 << (dir ^ 1)) == 0)
            });
            if !open && delta.iter().filter(|&&d| d != 0).count() > 1 {
                continue;
            }
            found = Some(to);
            // The routing test always uses SCULK_REPLACEABLE, even when
            // the deposit itself has the wider world generation tag.
            if next.vein
                && (0..6).any(|d| {
                    next.faces & (1 << d) != 0
                        && self.get(level, offset(to, d)).is_some_and(|s| s.substrate)
                })
            {
                break;
            }
        }
        found
    }
}
