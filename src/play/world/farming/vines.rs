//! GrowingPlantBlock, GrowingPlantHeadBlock and GrowingPlantBodyBlock.
//! The growing end is the only random-ticking member of a vine column.
use super::*;
use crate::random::RandomSource;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Vine {
    head: &'static str,
    body: &'static str,
    face: usize,
}

const UP: Vine = Vine {
    head: "minecraft:twisting_vines",
    body: "minecraft:twisting_vines_plant",
    face: 1,
};
const DOWN: Vine = Vine {
    head: "minecraft:weeping_vines",
    body: "minecraft:weeping_vines_plant",
    face: 0,
};
const CAVE: Vine = Vine {
    head: "minecraft:cave_vines",
    body: "minecraft:cave_vines_plant",
    face: 0,
};
const KELP: Vine = Vine {
    head: "minecraft:kelp",
    body: "minecraft:kelp_plant",
    face: 1,
};
const TYPES: [Vine; 4] = [UP, DOWN, CAVE, KELP];

pub(super) fn kind(state: &BlockState) -> Option<Vine> {
    TYPES.into_iter().find(|v| v.member(state))
}

pub(super) fn scheduled(id: &str) -> bool {
    TYPES.into_iter().any(|v| id == v.body || id == v.head)
}

pub(super) fn item(id: &str) -> Option<Vine> {
    if id == "minecraft:glow_berries" {
        return Some(CAVE);
    }
    [UP, DOWN, KELP].into_iter().find(|v| v.head == id)
}

pub(super) fn berries(state: &BlockState) -> bool {
    CAVE.member(state) && state.property("berries").is_some_and(|b| *b == "true")
}

fn age(state: &BlockState) -> i32 {
    state
        .property("age")
        .and_then(|v| v.to_string_lossy().parse().ok())
        .unwrap_or(0)
}

pub(super) fn ticks(state: &BlockState) -> bool {
    TYPES.iter().any(|v| *state.name() == v.head) && age(state) < 25
}

pub(super) fn trim(state: &BlockState) -> Option<BlockState> {
    let vine = kind(state)?;
    ticks(state).then(|| vine.with_berries(vine.head(25), berries(state)))
}

fn empty(patch: &Patch<'_>, pos: Pos) -> bool {
    patch.sim.dimension.build_range().contains(&pos[1])
        && patch.block(pos).is_some_and(|s| patch.registry.is_air(&s))
}

impl Vine {
    fn member(self, state: &BlockState) -> bool {
        *state.name() == self.head || *state.name() == self.body
    }
    fn head(self, age: i32) -> BlockState {
        self.with_berries(
            BlockState::new(self.head).with_property("age", age.to_string()),
            false,
        )
    }
    fn with_berries(self, state: BlockState, present: bool) -> BlockState {
        if self == CAVE {
            state.with_property("berries", if present { "true" } else { "false" })
        } else {
            state
        }
    }
    fn grow_into(self, patch: &Patch<'_>, at: Pos) -> bool {
        if self == KELP {
            patch.sim.dimension.build_range().contains(&at[1])
                && patch
                    .block(at)
                    .is_some_and(|s| *s.name() == "minecraft:water")
        } else {
            empty(patch, at)
        }
    }
    fn supported(self, patch: &Patch<'_>, pos: Pos) -> bool {
        let at = offset(pos, self.face ^ 1);
        patch.sim.dimension.build_range().contains(&at[1])
            && patch.block(at).is_some_and(|s| {
                (self != KELP || *s.name() != "minecraft:magma_block")
                    && (self.member(&s)
                        || patch
                            .registry
                            .chunk_metadata(&s)
                            .is_some_and(|m| m.sturdy_faces & (1 << self.face) != 0))
            })
    }
    fn attached(self, patch: &Patch<'_>, pos: Pos) -> bool {
        patch
            .block(offset(pos, self.face))
            .is_some_and(|s| self.member(&s))
    }
    fn random_head(self) -> io::Result<BlockState> {
        precipitation::with_level_random(|r| Ok(self.head(r.next_bounded(25))))
    }
    pub(super) fn placement(self, patch: &Patch<'_>, pos: Pos) -> io::Result<Option<BlockState>> {
        if self == KELP
            && !patch
                .block(pos)
                .is_some_and(|s| aquatic::full_water(patch.registry, &s))
        {
            return Ok(None);
        }
        let state = if self.attached(patch, pos) {
            self.with_berries(BlockState::new(self.body), false)
        } else {
            self.random_head()?
        };
        Ok(self.supported(patch, pos).then_some(state))
    }

    pub(super) fn update(
        self,
        patch: &mut Patch<'_>,
        pos: Pos,
        state: &BlockState,
    ) -> io::Result<Option<&'static str>> {
        let attached = self.attached(patch, pos);
        let head = *state.name() == self.head;
        if attached && head {
            patch.set(
                pos,
                self.with_berries(BlockState::new(self.body), berries(state)),
            )?;
        } else if !attached && !head {
            patch.set(pos, self.with_berries(self.random_head()?, berries(state)))?;
        }
        Ok((!self.supported(patch, pos)).then_some(if attached { self.body } else { self.head }))
    }

    pub(super) fn tick(
        self,
        patch: &mut Patch<'_>,
        pos: Pos,
        state: &BlockState,
    ) -> io::Result<()> {
        let replacement = if self == KELP {
            BlockState::new("minecraft:water").with_property("level", "0")
        } else {
            BlockState::new("minecraft:air")
        };
        if !self.supported(patch, pos) && patch.set(pos, replacement)? {
            if let Some(id) = patch.registry.block_id(state) {
                patch.batch.events.push((pos, 2001, id));
            }
            // VanillaBlockLoot.addNetherVinesDropTable, empty tool and
            // Fortune level zero on a broken support.
            let drop = if self == KELP {
                Some(KELP.head)
            } else if self == CAVE {
                berries(state).then_some("minecraft:glow_berries")
            } else {
                precipitation::with_level_random(|r| Ok(r.next_float() < 0.33))?
                    .then_some(self.head)
            };
            if let Some(drop) = drop {
                patch
                    .drops
                    .push((ground::Source::Block(pos), Item::new(drop, 1)?));
            }
        }
        Ok(())
    }

    pub(super) fn random_tick(
        self,
        patch: &mut Patch<'_>,
        pos: Pos,
        state: &BlockState,
        random: &mut impl RandomSource,
    ) -> io::Result<()> {
        let at = offset(pos, self.face);
        let chance = if self == KELP { 0.14 } else { 0.1 };
        if ticks(state) && random.next_double() < chance && self.grow_into(patch, at) {
            let fruit =
                self == CAVE && precipitation::with_level_random(|r| Ok(r.next_float() < 0.11))?;
            let grown = self.with_berries(self.head(age(state) + 1), fruit);
            if let Some(next) = fire::spread_proposal(patch, pos, at, grown) {
                patch.set(at, next)?;
            }
        }
        Ok(())
    }

    pub(super) fn bonemeal(
        self,
        patch: &mut Patch<'_>,
        mut pos: Pos,
        random: &mut impl RandomSource,
    ) -> io::Result<bool> {
        if self == CAVE {
            let Some(current) = patch.block(pos).filter(|s| !berries(s)) else {
                return Ok(false);
            };
            let next = if *current.name() == self.head {
                self.head(age(&current))
            } else {
                current
            };
            return patch.set(pos, self.with_berries(next, true));
        }
        let mut age = loop {
            let Some(current) = patch.block(pos) else {
                return Ok(false);
            };
            if *current.name() == self.head {
                break age(&current);
            }
            if *current.name() != self.body {
                return Ok(false);
            }
            pos = offset(pos, self.face);
        };
        pos = offset(pos, self.face);
        if !self.grow_into(patch, pos) {
            return Ok(false);
        }
        if self == KELP {
            return patch.set(pos, self.head((age + 1).min(25)));
        }
        // Draw the complete run before checking subsequent obstructions.
        let mut probability = 1.;
        let mut length = 0;
        while random.next_double() < probability {
            probability *= 0.826;
            length += 1;
        }
        for _ in 0..length {
            age = (age + 1).min(25);
            if !self.grow_into(patch, pos) || !patch.set(pos, self.head(age))? {
                break;
            }
            pos = offset(pos, self.face);
        }
        Ok(true)
    }
}

fn twisting_floor(patch: &Patch<'_>, pos: Pos) -> bool {
    empty(patch, pos)
        && patch.block(offset(pos, 0)).is_some_and(|s| {
            matches!(
                s.name().to_string_lossy().as_str(),
                "minecraft:netherrack" | "minecraft:warped_nylium" | "minecraft:warped_wart_block"
            )
        })
}

// NetherPlacements.spreadTwistingVines(3, 1), createVines(1, 2).
pub(super) fn twisting_patch(
    patch: &mut Patch<'_>,
    origin: Pos,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    if !twisting_floor(patch, origin) {
        return Ok(());
    }
    for _ in 0..9 {
        let [x, y, z] = origin;
        let mut at = [
            x + random.next_bounded(7) - 3,
            y + random.next_bounded(3) - 2,
            z + random.next_bounded(7) - 3,
        ];
        for _ in 0..32 {
            if !empty(patch, at) {
                break;
            }
            at[1] -= 1;
        }
        if empty(patch, at) {
            continue;
        }
        at[1] += 1;
        if !twisting_floor(patch, at) {
            continue;
        }
        let total = 1 + match random.next_bounded(15) {
            0..=9 => random.next_bounded(2),
            10..=11 => 1 + random.next_bounded(3),
            _ => 0,
        };
        // BlockColumnFeature tests one block ahead, trimming the base
        // first so the randomized tip survives any truncation.
        let available = (0..total)
            .find(|i| !empty(patch, [at[0], at[1] + i + 1, at[2]]))
            .unwrap_or(total);
        for i in 0..available {
            let state = if i + 1 == available {
                UP.head(17 + random.next_bounded(9))
            } else {
                BlockState::new(UP.body)
            };
            patch.set(at, state)?;
            at[1] += 1;
        }
    }
    Ok(())
}
