//! NetherPortalBlock.updateShape only checks changes in the portal plane.
use super::*;
use crate::portal::{Axis, complete};

pub(super) const ID: &str = "minecraft:nether_portal";

// Keep the two planes distinct when coalescing deferred shape updates.
const X: u8 = 1 << 6;
const Z: u8 = 1 << 7;

pub(super) fn planes(face: usize, neighbor: &BlockState) -> u8 {
    if *neighbor.name() == ID {
        return 0;
    }
    match face {
        0 | 1 => X | Z,
        2 | 3 => Z,
        _ => X,
    }
}

fn axis(state: &BlockState) -> Axis {
    if state.property("axis").is_some_and(|v| *v == "z") {
        Axis::Z
    } else {
        Axis::X
    }
}

pub(super) fn affected(state: &BlockState, planes: u8) -> bool {
    let plane = match axis(state) {
        Axis::X => X,
        Axis::Z => Z,
    };
    planes & plane != 0
}

/// Read each subsequent shape against the staged air cells. This keeps the
/// whole cascade in one owner publication, including across chunk seams.
pub(super) fn collapse(patch: &mut Patch<'_>, start: Pos) -> io::Result<()> {
    let bounds = patch.sim.dimension.build_range();
    let air = BlockState::new("minecraft:air");
    let mut queue = VecDeque::from([start]);
    while let Some(pos) = queue.pop_front() {
        let Some(state) = patch.block(pos).filter(|s| *s.name() == ID) else {
            continue;
        };
        let complete = complete(pos, axis(&state), bounds.clone(), |at| {
            if patch.writing.contains(&cell(at)) {
                return None;
            }
            patch.block(at)
        });
        if complete != Ok(false) || !patch.set(pos, air.clone())? {
            continue;
        }
        for face in [4, 5, 2, 3, 0, 1] {
            let next = offset(pos, face);
            if let Some(other) = patch.block(next)
                && *other.name() == ID
                && affected(&other, planes(face, &air))
            {
                queue.push_back(next);
            }
        }
    }
    Ok(())
}

#[test]
fn portal_plane_ignores_orthogonal_changes_and_portal_neighbors() {
    for (axis, expected) in [("x", [0, 1, 4, 5]), ("z", [0, 1, 2, 3])] {
        let portal = BlockState::new(ID).with_property("axis", axis);
        assert!(!plant::needs_support(&portal));
        assert!(index::eligible(&portal));
        for face in 0..6 {
            assert_eq!(
                affected(&portal, planes(face, &BlockState::new("minecraft:air"))),
                expected.contains(&face)
            );
            assert!(!affected(&portal, planes(face, &portal)));
        }
    }
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn portal_shape_preserves_complete_and_unavailable_frames_without_drops() -> io::Result<()> {
    crops::with_owner(PlaySettings::default(), |patch| {
        let frame = crate::portal::Frame {
            min: [47, 70, 40],
            axis: Axis::X,
            width: 2,
            height: 3,
        };
        for x in 46..=49 {
            for y in 69..=73 {
                let state = if x == 46 || x == 49 || y == 69 || y == 73 {
                    BlockState::new("minecraft:obsidian")
                } else {
                    frame.state()
                };
                patch.set([x, y, 40], state)?;
            }
        }
        patch.check_support(frame.min)?;
        collapse(patch, frame.min)?;
        assert!(
            frame
                .interior()
                .all(|p| patch.block(p) == Some(frame.state()))
        );
        patch.set([49, 71, 40], BlockState::new("minecraft:air"))?;
        let east = cell([48, 70, 40]);
        patch.writing.insert(east);
        collapse(patch, frame.min)?;
        assert!(
            frame
                .interior()
                .all(|p| patch.block(p) == Some(frame.state()))
        );
        patch.writing.remove(&east);
        collapse(patch, frame.min)?;
        assert!(
            frame
                .interior()
                .all(|p| patch.block(p) == Some(BlockState::new("minecraft:air")))
        );
        assert!(patch.drops.is_empty());
        Ok(())
    })
}
