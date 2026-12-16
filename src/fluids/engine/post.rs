//! Canvas FlowableFluidUtils.needsPostProcessing. This prefilter is
//! intentionally less restrictive than actually trying to spread the fluid.
use super::*;

#[derive(Debug, PartialEq, Eq)]
enum UpdatedState {
    Unfiltered,
    Empty,
    Flowing(FluidState),
}

impl UpdatedState {
    fn flowing(kind: FluidKind, amount: u8, falling: bool) -> Self {
        Self::Flowing(FluidState {
            kind: kind.flowing(),
            amount,
            falling,
        })
    }

    fn predict(
        kind: FluidKind,
        drop_off: u8,
        sources: u8,
        greatest_amount: u8,
        matching_fluid_above: impl FnOnce() -> bool,
    ) -> Self {
        if sources >= 2 {
            return Self::Unfiltered;
        }
        if matching_fluid_above() {
            return Self::flowing(kind, 8, true);
        }
        let amount = greatest_amount.saturating_sub(drop_off);
        if amount == 0 {
            Self::Empty
        } else {
            Self::flowing(kind, amount, false)
        }
    }

    fn held_by(&self, state: State) -> bool {
        match self {
            Self::Unfiltered => true,
            Self::Empty => !state.container(),
            Self::Flowing(fluid) => state.holds(fluid.kind),
        }
    }
}

impl Fluids {
    pub(crate) fn block_tags(&self, id: u32) -> Option<u8> {
        self.block_tags.get(id)
    }

    pub(crate) fn liquid_block(&self, id: u32) -> bool {
        self.states.get(id as usize).is_some_and(|s| s.liquid)
    }

    pub(crate) fn can_hold_any_fluid(&self, id: u32) -> Option<bool> {
        self.states.get(id as usize).map(|s| s.flags & 1 != 0)
    }

    pub(crate) fn needs_post_processing(
        &self,
        registry: &RegistrySnapshot,
        settings: &FluidSettings,
        pos: Pos,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
    ) -> io::Result<bool> {
        let mut view = self.context(registry, settings, pos, block)?;
        let keep = view.get(pos).is_some_and(|cell| match cell.state.fluid {
            Some(fluid) if fluid.kind.source() => view.can_flow_normally(cell, fluid),
            _ => true,
        });
        view.finish()?;
        Ok(keep)
    }
}

impl<F: FnMut(i32, i32, i32) -> Option<u32>> Context<'_, F> {
    fn can_flow_normally(&mut self, source: Cell, fluid: FluidState) -> bool {
        let kind = fluid.kind;
        if let Some(below) = self.adjacent(source, DOWN)
            && self.maybe(source, below, DOWN, kind)
        {
            let next = self.updated_post_state(below, kind);
            let replaceable = match next {
                UpdatedState::Unfiltered => return true,
                UpdatedState::Empty => below.state.fluid.is_none_or(|f| f.kind.water()),
                UpdatedState::Flowing(f) => self.replaceable(below, f.kind, DOWN),
            };
            if replaceable && next.held_by(below.state) {
                return true;
            }
        }
        (kind.source() || !self.hole(source, kind))
            && self.can_spread_to_sides_normally(source, fluid)
    }

    fn can_spread_to_sides_normally(&mut self, source: Cell, fluid: FluidState) -> bool {
        if !fluid.falling && fluid.amount <= fluid.kind.drop_off(self.settings) {
            return false;
        }
        HORIZONTAL.into_iter().any(|face| {
            self.adjacent(source, face).is_some_and(|target| {
                self.maybe(source, target, face, fluid.kind)
                    && self
                        .updated_post_state(target, fluid.kind)
                        .held_by(target.state)
            })
        })
    }

    fn updated_post_state(&mut self, target: Cell, kind: FluidKind) -> UpdatedState {
        let mut max = 0;
        let mut sources = 0;
        for side in HORIZONTAL {
            if let Some(peer) = self.adjacent(target, side)
                && let Some(fluid) = peer.state.fluid
                && fluid.kind.water() == kind.water()
                && self.pass(target, peer, side)
            {
                max = max.max(fluid.amount);
                sources += u8::from(fluid.kind.source());
            }
        }
        UpdatedState::predict(kind, kind.drop_off(self.settings), sources, max, || {
            self.adjacent(target, UP)
                .is_some_and(|above| above.state.same(kind) && self.pass(target, above, UP))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_state_holding_distinguishes_empty_flowing_and_unfiltered() {
        let still_only = State {
            fluid: None,
            flags: 1 | 16 | 32,
            wet: None,
            faces: [0; 6],
            liquid: false,
        };
        let air = State {
            flags: 1 | 0x1e0,
            ..still_only
        };
        assert!(UpdatedState::Empty.held_by(air));
        assert!(!UpdatedState::Empty.held_by(still_only));
        let water = UpdatedState::flowing(FluidKind::Water, 7, false);
        assert_eq!(
            water,
            UpdatedState::Flowing(FluidState {
                kind: FluidKind::FlowingWater,
                amount: 7,
                falling: false,
            })
        );
        assert!(water.held_by(air));
        assert!(!water.held_by(still_only));
        assert!(UpdatedState::Unfiltered.held_by(still_only));
    }

    #[test]
    fn post_prediction_prioritizes_multiple_sources_then_falling_then_decay() {
        use FluidKind::{FlowingLava, Lava, Water};
        for (kind, drop_off, amount) in [(Water, 1, 7), (Lava, 2, 6), (Lava, 1, 7)] {
            assert_eq!(
                UpdatedState::predict(kind, drop_off, 2, 8, || panic!("source shortcut")),
                UpdatedState::Unfiltered,
            );
            assert_eq!(
                UpdatedState::predict(kind, drop_off, 1, 8, || true),
                UpdatedState::flowing(kind, 8, true),
            );
            assert_eq!(
                UpdatedState::predict(kind, drop_off, 1, 8, || false),
                UpdatedState::flowing(kind, amount, false),
            );
            for amount in 0..=drop_off {
                assert_eq!(
                    UpdatedState::predict(kind, drop_off, 0, amount, || false),
                    UpdatedState::Empty,
                );
            }
        }
        assert_eq!(
            UpdatedState::predict(Lava, 2, 0, 1, || true),
            UpdatedState::Flowing(FluidState {
                kind: FlowingLava,
                amount: 8,
                falling: true
            }),
        );
    }

    #[test]
    #[ignore = "requires the pinned vanilla registry and fluids snapshots"]
    fn post_filter_distinguishes_passage_replacement_and_source_shortcuts() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let mut table = Fluids::load(VANILLA_FLUIDS, &registry)?;
        let id = |name, props: &[(&str, &str)]| registry.block_state_id(name, props).unwrap();
        let water = table.source_block(FluidKind::Water);
        let lava = table.source_block(FluidKind::Lava);
        let stone = id("minecraft:stone", &[]);
        let air = table.air;
        let slab = id(
            "minecraft:oak_slab",
            &[("type", "bottom"), ("waterlogged", "false")],
        );
        let flowing = id("minecraft:water", &[("level", "1")]);
        let pos = [0, 64, 0];
        let settings = FluidSettings {
            water_source_conversion: false,
            ..Default::default()
        };
        let check = |table: &Fluids, overrides: &[(Pos, u32)]| {
            table.needs_post_processing(&registry, &settings, pos, |x, y, z| {
                Some(
                    overrides
                        .iter()
                        .find(|(p, _)| *p == [x, y, z])
                        .map_or(stone, |(_, v)| *v),
                )
            })
        };
        assert!(check(&table, &[(pos, air)])?);
        assert!(check(&table, &[(pos, flowing)])?);
        assert!(!check(&table, &[(pos, water)])?);
        assert!(check(&table, &[(pos, water), ([0, 63, 0], air)])?);
        assert!(!check(&table, &[(pos, water), ([0, 63, 0], flowing)])?);
        assert!(check(&table, &[(pos, lava), ([0, 63, 0], flowing)])?);
        assert!(check(&table, &[(pos, water), ([1, 64, 0], lava)])?);
        assert!(!check(&table, &[(pos, water), ([1, 64, 0], slab)])?);
        assert!(check(
            &table,
            &[(pos, water), ([1, 64, 0], slab), ([2, 64, 0], water)]
        )?);
        assert!(
            table
                .needs_post_processing(&registry, &settings, pos, |_, _, _| Some(u32::MAX))
                .is_err()
        );
        assert!(!table.needs_post_processing(&registry, &settings, pos, |_, _, _| None)?);
        use crate::canvas_runtime::world::block::{BlockTagCache, BlockTagOverrides};
        table.block_tags =
            BlockTagCache::with_overrides(&registry, &table, |state| BlockTagOverrides {
                can_hold_any_fluid: (state == air).then_some(false),
                ..Default::default()
            })
            .into();
        assert!(!check(&table, &[(pos, water), ([0, 63, 0], air)])?);
        Ok(())
    }
}
