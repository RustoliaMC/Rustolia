//! Shared useOn targeting for FlintAndSteelItem and FireChargeItem.
use super::*;

#[cfg(test)]
fn target(patch: &Patch<'_>, clicked: Pos, face: usize) -> Option<(Pos, BlockState)> {
    candidate(patch, clicked, face).map(|(pos, state, _)| (pos, state))
}

pub(super) fn candidate(
    patch: &Patch<'_>,
    clicked: Pos,
    face: usize,
) -> Option<(Pos, BlockState, Option<crate::portal::Frame>)> {
    if face >= 6 || !writable(patch, clicked, 0) {
        return None;
    }
    // A default palette entry can omit every property. Resolve it before
    // testing LIT and WATERLOGGED, preserving the count of grouped candles.
    let registry = patch.registry;
    let id = registry.block_id(&patch.block(clicked)?)?;
    let state = registry.block_state(id)?;
    if state.pairs().any(|p| p == ("lit", "false")) {
        let name = state.name.strip_prefix("minecraft:")?;
        let dry = state.pairs().any(|p| p == ("waterlogged", "false"));
        if name == "candle_cake"
            || name.ends_with("_candle_cake")
            || (dry
                && (matches!(name, "campfire" | "soul_campfire" | "candle")
                    || name.ends_with("_candle")))
        {
            let lit = state
                .pairs()
                .fold(BlockState::new(state.name.as_str()), |s, (key, value)| {
                    s.with_property(key, if key == "lit" { "true" } else { value })
                });
            registry.block_id(&lit)?;
            return Some((clicked, lit, None));
        }
    }

    // BaseFireBlock.canBePlacedAt requires air even for replaceable plants.
    let pos = offset(clicked, face);
    if !writable(patch, pos, 1) || !registry.is_air(&patch.block(pos)?) {
        return None;
    }
    let fire = placement(patch, pos, 0);
    let supported = *fire.name() == "minecraft:soul_fire" || can_survive(patch, pos);
    // BaseFireBlock.isPortal permits unsupported air only beside obsidian.
    // onPlace still tests for a portal when fire could survive on its own.
    if !supported
        && !(0..6).any(|f| {
            patch
                .block(offset(pos, f))
                .is_some_and(|b| *b.name() == "minecraft:obsidian")
        })
    {
        return None;
    }
    let frame = portal::scan(patch, pos).ok()?;
    if !supported && frame.is_none() {
        return None;
    }
    registry.block_id(&fire)?;
    Some((pos, fire, frame))
}

fn writable(patch: &Patch<'_>, pos @ [x, y, z]: Pos, radius: i32) -> bool {
    patch.sim.dimension.build_range().contains(&y)
        && (-30_000_000..30_000_000).contains(&x)
        && (-30_000_000..30_000_000).contains(&z)
        && available(patch, pos, radius)
}

// A dispenser acts only on the cell in front of it. Never fall through to
// lighting the far side of a waterlogged candle or campfire.
pub(in crate::play::world::farming) struct Light {
    state: BlockState,
    frame: Option<crate::portal::Frame>,
    flame: bool,
}

impl Light {
    pub(in crate::play::world::farming) fn from_dispenser(
        patch: &Patch<'_>,
        source: Pos,
        face: usize,
        live: &TickWorld,
    ) -> Option<Self> {
        let pos = offset(source, face);
        if !writable(patch, pos, 0) || !live.owns(cell(pos)) {
            return None;
        }
        let old = patch.block(pos)?;
        if patch.registry.is_air(&old) {
            let (_, state, frame) = candidate(patch, source, face)?;
            if let Some(frame) = frame
                && !portal::writable(patch, frame, cell(pos), live, |_| true)
            {
                return None;
            }
            return Some(Self {
                state,
                frame,
                flame: true,
            });
        }
        let block = patch.registry.block_state(patch.registry.block_id(&old)?)?;
        let name = block.name.strip_prefix("minecraft:")?;
        let cake = name == "candle_cake" || name.ends_with("_candle_cake");
        let dry = block.pairs().any(|p| p == ("waterlogged", "false"));
        if !block.pairs().any(|p| p == ("lit", "false"))
            || !(cake
                || dry
                    && (matches!(name, "campfire" | "soul_campfire" | "candle")
                        || name.ends_with("_candle")))
        {
            return None;
        }
        let state = block
            .pairs()
            .fold(BlockState::new(block.name.as_str()), |s, (key, value)| {
                s.with_property(key, if key == "lit" { "true" } else { value })
            });
        patch.registry.block_id(&state)?;
        Some(Self {
            state,
            frame: None,
            flame: false,
        })
    }

    pub(in crate::play::world::farming) fn apply(
        self,
        patch: &mut Patch<'_>,
        chunks: &Chunks,
        source: Pos,
        pos: Pos,
        live: &Arc<TickWorld>,
    ) -> io::Result<Option<&'static str>> {
        if self.flame {
            // A veto suppresses the placement. FlintAndSteelDispenseItemBehavior
            // still applies tool wear after a cancelled BlockIgniteEvent.
            if !matches!(
                events::dispatch(patch, source, pos, FireAction::Dispenser),
                FireReply::Allow
            ) {
                return Ok(None);
            }
            if !patch.set(pos, self.state)? {
                return Err(invalid("unavailable dispenser fire cell"));
            }
            if let Some(frame) = self.frame {
                let handler = patch.sim.dispenser_portal_handler();
                portal::create(patch, chunks, frame, pos, None, live.clone(), handler)?;
            }
            if patch.batch.portal_ignition.is_none() {
                patch.batch.notify_neighbors.push(0);
            }
            return Ok(Some("minecraft:block_place"));
        }
        // Only LIT changes. Preserve all campfire block entity data.
        let [x, y, z] = pos;
        let data = Arc::make_mut(patch.terrain.get_mut(&cell(pos)).unwrap());
        let old = data
            .set_block(x, y, z, self.state.clone())
            .map_err(io::Error::other)?;
        patch.batch.edits.push(Edit {
            pos,
            old,
            new: self.state,
            revision: data.block_revision(),
            fire_delay: None,
            thawed: false,
        });
        patch.batch.notify_neighbors.push(0);
        Ok(Some("minecraft:block_change"))
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn fire_item_targets_candles_before_adjacent_air() -> io::Result<()> {
    crops::with_owner(Default::default(), |patch| {
        let registry = patch.registry;
        let pos = [47, 64, 40];
        let east = offset(pos, 5);
        for tag in ["minecraft:candles", "minecraft:candle_cakes"] {
            let members = registry.tag_ids("minecraft:block", tag)?.unwrap();
            assert_eq!(members.len(), 17);
            for id in members {
                let name = registry.name("minecraft:block", id).unwrap();
                patch.set(pos, BlockState::new(name))?;
                let (at, lit) = target(patch, pos, 5).unwrap();
                assert_eq!(at, pos);
                assert!(*lit.name() == name && *lit.property("lit").unwrap() == "true");
                patch.set(pos, lit)?;
                assert_eq!(target(patch, pos, 5).unwrap().0, east);
            }
        }
        let group = BlockState::new("minecraft:red_candle")
            .with_property("lit", "false")
            .with_property("candles", "4")
            .with_property("waterlogged", "false");
        patch.set(pos, group.clone())?;
        assert_eq!(
            target(patch, pos, 5),
            Some((pos, group.clone().with_property("lit", "true")))
        );
        patch.set(pos, group.with_property("waterlogged", "true"))?;
        assert_eq!(target(patch, pos, 5).unwrap().0, east);
        patch.set(east, BlockState::new("minecraft:short_grass"))?;
        assert!(target(patch, pos, 5).is_none());

        let high = [47, 70, 40];
        patch.set(high, BlockState::new("minecraft:stone"))?;
        assert!(target(patch, high, 5).is_none());
        patch.set(high, BlockState::new("minecraft:oak_planks"))?;
        let (at, attached) = target(patch, high, 5).unwrap();
        assert!(*attached.property("west").unwrap() == "true");
        patch.writing.insert(cell(at));
        assert!(target(patch, high, 5).is_none());
        patch.writing.remove(&cell(at));
        patch.set(high, BlockState::new("minecraft:soul_sand"))?;
        assert_eq!(
            target(patch, high, 1),
            Some((offset(high, 1), BlockState::new("minecraft:soul_fire")))
        );
        assert!(target(patch, high, 6).is_none());
        let top = [47, 319, 40];
        patch.set(top, BlockState::new("minecraft:stone"))?;
        assert!(target(patch, top, 1).is_none());
        Ok(())
    })
}
