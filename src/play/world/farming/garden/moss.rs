//! VegetationPatchFeature with the CaveFeatures and VegetationFeatures
//! bonemeal settings. Randomize the surface first, then its vegetation.
use super::*;

const DIRECTIONS: [usize; 4] = [2, 5, 3, 4];

pub(super) fn base(s: &BlockState) -> bool {
    *s.name() == CARPET && s.property("base").is_none_or(|p| *p == "true")
}
fn side(s: &BlockState, face: usize) -> bool {
    *s.name() == CARPET && s.property(FACES[face]).is_some_and(|v| *v != "none")
}

// MossyCarpetBlock.getUpdatedState and createTopperWithSideChance.
fn build(
    patch: &Patch<'_>,
    pos: Pos,
    current: Option<&BlockState>,
    bottom: bool,
    mut retain: impl FnMut() -> bool,
) -> Option<BlockState> {
    let above = patch.block(offset(pos, 1));
    let below = patch.block(offset(pos, 0))?;
    if bottom && patch.registry.is_air(&below) || !bottom && !base(&below) {
        return None;
    }
    let mut next =
        BlockState::new(CARPET).with_property("base", if bottom { "true" } else { "false" });
    let mut has_side = false;
    for face in DIRECTIONS {
        let supported = patch
            .block(offset(pos, face))
            .and_then(|s| patch.registry.chunk_metadata(&s))
            .map(|m| m.sturdy_faces & (1 << (face ^ 1)) != 0 || m.full_collision_face(face ^ 1))
            .unwrap_or_else(|| current.is_some_and(|s| side(s, face)));
        let value = if supported
            && (bottom || side(&below, face) && current.is_none_or(|s| side(s, face)))
            && retain()
        {
            has_side = true;
            if above.as_ref().is_some_and(|s| !base(s) && side(s, face)) {
                "tall"
            } else {
                "low"
            }
        } else {
            "none"
        };
        next = next.with_property(FACES[face], value);
    }
    (bottom || has_side).then_some(next)
}

pub(in crate::play::world::farming) fn reshape(
    patch: &mut Patch<'_>,
    pos: Pos,
    old: &BlockState,
) -> io::Result<()> {
    if let Some(next) = build(patch, pos, Some(old), base(old), || true) {
        patch.set(pos, next)?;
    } else if !base(old) {
        patch.set(pos, BlockState::new("minecraft:air"))?;
    }
    Ok(())
}

pub(super) fn top(
    patch: &mut Patch<'_>,
    pos: Pos,
    current: &BlockState,
    retain: impl FnMut() -> bool,
) -> io::Result<bool> {
    let above = offset(pos, 1);
    if !base(current) || !patch.sim.dimension.build_range().contains(&above[1]) {
        return Ok(false);
    }
    let Some(old) = patch.block(above) else {
        return Ok(false);
    };
    if base(&old) || (*old.name() != CARPET && !plant::replaceable(patch.registry, &old)) {
        return Ok(false);
    }
    let Some(next) = build(patch, above, None, false, retain) else {
        return Ok(false);
    };
    if !patch.set(above, next)? {
        return Ok(false);
    }
    reshape(patch, pos, current)?;
    Ok(true)
}

pub(super) fn carpet(
    patch: &mut Patch<'_>,
    pos: Pos,
    r: &mut impl RandomSource,
) -> io::Result<bool> {
    let Some(next) = build(patch, pos, None, true, || true) else {
        return Ok(false);
    };
    if !patch.set(pos, next.clone())? {
        return Ok(false);
    }
    top(patch, pos, &next, || r.next_boolean())?;
    Ok(true)
}

pub(super) fn spread(
    patch: &mut Patch<'_>,
    pos: Pos,
    name: &str,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    let [x, y, z] = offset(pos, 1);
    if !air(patch, [x, y, z]) {
        return Ok(false);
    }
    let rx = 2 + random.next_bounded(2);
    let rz = 2 + random.next_bounded(2);
    let mut surface = Vec::new();
    for dx in -rx..=rx {
        for dz in -rz..=rz {
            let edges = usize::from(dx.abs() == rx) + usize::from(dz.abs() == rz);
            if edges == 2 || edges == 1 && random.next_float() > 0.75 {
                continue;
            }
            let mut at = [x + dx, y, z + dz];
            if patch.writing.contains(&cell(at)) {
                continue;
            }
            for _ in 0..5 {
                if !air(patch, at) {
                    break;
                }
                at[1] -= 1;
            }
            for _ in 0..5 {
                if air(patch, at) {
                    break;
                }
                at[1] += 1;
            }
            if !air(patch, at) {
                continue;
            }
            let beneath = offset(at, 0);
            let Some(below) = patch.block(beneath) else {
                continue;
            };
            if patch
                .registry
                .chunk_metadata(&below)
                .is_none_or(|m| m.sturdy_faces & 2 == 0)
            {
                continue;
            }
            if *below.name() == name
                || patch
                    .sim
                    .garden
                    .moss
                    .contains(&below.name().to_string_lossy())
                    && patch.set(beneath, BlockState::new(name))?
            {
                surface.push(beneath);
            }
        }
    }
    let capacity = (surface.len() * 4).div_ceil(3).next_power_of_two().max(16);
    surface.sort_by_key(|&p| crate::terrain::trees::bucket(p, capacity));
    for p in surface {
        if random.next_float() >= 0.6 {
            continue;
        }
        let at = offset(p, 1);
        let plant = if name == PALE {
            match random.next_bounded(60) {
                0..=24 => CARPET,
                25..=49 => GRASS,
                _ => TALL,
            }
        } else {
            match random.next_bounded(96) {
                0..=3 => "minecraft:flowering_azalea",
                4..=10 => "minecraft:azalea",
                11..=35 => "minecraft:moss_carpet",
                36..=85 => GRASS,
                _ => TALL,
            }
        };
        match plant {
            TALL => pair(patch, at, TALL, false)?,
            CARPET => carpet(patch, at, random)?,
            _ => patch.set(at, BlockState::new(plant))?,
        };
    }
    Ok(true)
}
