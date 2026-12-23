//! FireworkExplosion.STREAM_CODEC and Fireworks.STREAM_CODEC. Color values
//! use fixed-width signed integers even though list sizes use VarInts.
use super::super::take;
use crate::crafting::fireworks::{
    EXPLOSION, Explosion, FIREWORKS, Fireworks, MAX_EXPLOSIONS, ROCKET, SHAPES, STAR, color_budget,
};
use crate::nbt::Tag;
use crate::player_data::Item;
use crate::protocol::{invalid, put_varint, varint};
use std::io;

fn read_colors(data: &mut &[u8], budget: &mut usize) -> io::Result<Option<Vec<i32>>> {
    let count = varint(data, 5)? as usize;
    if count > data.len() / 4 {
        return Err(invalid("truncated firework colors"));
    }
    // All color and fade lists in one component share the NBT budget.
    if count > *budget {
        return Ok(None);
    }
    *budget -= count;
    let mut result = Vec::with_capacity(count);
    for _ in 0..count {
        result.push(i32::from_be_bytes(take(data)?));
    }
    Ok(Some(result))
}

fn read_explosion(data: &mut &[u8], budget: &mut usize) -> io::Result<Option<Explosion>> {
    // Shape.BY_ID uses ByIdMap.OutOfBoundsStrategy.ZERO.
    let shape = varint(data, 5)? as usize;
    let Some(colors) = read_colors(data, budget)? else {
        return Ok(None);
    };
    let Some(fade_colors) = read_colors(data, budget)? else {
        return Ok(None);
    };
    let [trail, twinkle] = take(data)?;
    Ok(Some(Explosion {
        shape: if shape < SHAPES.len() { shape as u8 } else { 0 },
        colors,
        fade_colors,
        has_trail: trail != 0,
        has_twinkle: twinkle != 0,
    }))
}

pub(super) fn read(
    data: &mut &[u8],
    component: &str,
    item: &mut Item,
    creative: bool,
) -> io::Result<bool> {
    let mut budget = color_budget();
    match component {
        EXPLOSION if creative || item.id == STAR => {
            let Some(explosion) = read_explosion(data, &mut budget)? else {
                return Ok(false);
            };
            if item.id == STAR {
                item.set_explosion(&explosion)?;
            } else {
                let Some(value) = explosion.to_nbt() else {
                    return Ok(false);
                };
                item.insert_patch_component(component, value);
            }
        }
        FIREWORKS if creative || item.id == ROCKET => {
            // The network carries a VarInt but persistent flight duration
            // must be representable by the unsigned byte codec.
            let Ok(flight_duration) = u8::try_from(varint(data, 5)?) else {
                return Ok(false);
            };
            let count = varint(data, 5)? as usize;
            if count > MAX_EXPLOSIONS {
                return Ok(false);
            }
            let mut explosions = Vec::with_capacity(count);
            for _ in 0..count {
                let Some(explosion) = read_explosion(data, &mut budget)? else {
                    return Ok(false);
                };
                explosions.push(explosion);
            }
            let fireworks = Fireworks {
                flight_duration,
                explosions,
            };
            if item.id == ROCKET {
                item.set_fireworks(&fireworks)?;
            } else {
                let value = fireworks
                    .to_nbt()
                    .unwrap_or_else(|| Tag::Compound(Default::default()));
                item.insert_patch_component(component, value);
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn write_explosion(bytes: &mut Vec<u8>, value: &Explosion) {
    put_varint(bytes, value.shape.into());
    for colors in [&value.colors, &value.fade_colors] {
        put_varint(bytes, colors.len());
        for color in colors {
            bytes.extend(color.to_be_bytes());
        }
    }
    bytes.extend([value.has_trail as u8, value.has_twinkle as u8]);
}

pub(super) fn write(bytes: &mut Vec<u8>, component: &str, tag: &Tag) -> io::Result<()> {
    if component == EXPLOSION {
        let value = Explosion::parse(tag).ok_or_else(|| invalid("invalid firework explosion"))?;
        write_explosion(bytes, &value);
    } else {
        let value = Fireworks::parse(tag).ok_or_else(|| invalid("invalid fireworks"))?;
        put_varint(bytes, value.flight_duration.into());
        put_varint(bytes, value.explosions.len());
        for explosion in &value.explosions {
            write_explosion(bytes, explosion);
        }
    }
    Ok(())
}

#[test]
fn firework_lists_share_the_budget_and_require_complete_colors() -> io::Result<()> {
    let bytes = [4, 1, 0, 1, 2, 3, 1, 0, 4, 5, 6, 0, 0];
    let mut remaining = 3;
    assert!(read_explosion(&mut bytes.as_slice(), &mut remaining)?.is_some());
    assert_eq!(remaining, 1);
    assert!(read_explosion(&mut bytes.as_slice(), &mut remaining)?.is_none());
    assert!(read_explosion(&mut &bytes[..10], &mut color_budget()).is_err());
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn firework_creative_patches_handle_defaults_shape_fallback_and_limits() -> io::Result<()> {
    use super::{read_patch, write_patch};
    let registry = crate::registry::RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut star = Item::new(STAR, 1)?;
    // Invalid shape becomes small_ball. Netty accepts any nonzero
    // boolean and emits one. Preserve the signed color's exact bits.
    let creative = [1, 0, 70, 9, 5, 1, 255, 254, 253, 252, 0, 2, 0];
    assert!(read_patch(&creative, &registry, &mut star)?);
    let mut wire = Vec::new();
    write_patch(&mut wire, &registry, &star)?;
    assert_eq!(wire, [1, 0, 70, 0, 1, 255, 254, 253, 252, 0, 1, 0]);

    let mut rocket = Item::new(ROCKET, 1)?;
    assert!(!read_patch(&creative, &registry, &mut rocket)?);
    assert!(read_patch(&[1, 0, 71, 2, 1, 0], &registry, &mut rocket)?);
    for invalid in [[1, 0, 71, 3, 128, 2, 0], [1, 0, 71, 3, 1, 129, 2]] {
        assert!(!read_patch(&invalid, &registry, &mut rocket)?);
    }
    let duplicate = [2, 0, 71, 2, 1, 0, 71, 2, 2, 0];
    assert!(read_patch(&duplicate, &registry, &mut rocket).is_err());
    assert!(!rocket.has_components());

    // Flight 255 and 256 explicit explosions are both representable.
    let mut body = vec![255, 1, 128, 2];
    body.resize(body.len() + 256 * 5, 0);
    let mut creative = vec![1, 0, 71];
    put_varint(&mut creative, body.len());
    creative.extend(&body);
    assert!(read_patch(&creative, &registry, &mut rocket)?);
    assert!(super::supported_with_registry(&rocket, &registry));
    wire.clear();
    write_patch(&mut wire, &registry, &rocket)?;
    assert_eq!(&wire[..3], &[1, 0, 71]);
    assert_eq!(&wire[3..], body);
    Ok(())
}
