//! BannerPatternLayers and the DyeColor codec shared with shield base colors.
use crate::player_data::{BannerLayer, DYE_COLORS, Item, is_banner};
use crate::protocol::{invalid, put_varint, varint};
use crate::registry::RegistrySnapshot;
use std::io;

const REGISTRY: &str = "minecraft:banner_pattern";

pub(super) fn read_color(data: &mut &[u8]) -> io::Result<&'static str> {
    // DyeColor.STREAM_CODEC uses ByIdMap.OutOfBoundsStrategy.ZERO.
    let id = varint(data, 5)? as usize;
    Ok(DYE_COLORS.get(id).copied().unwrap_or(DYE_COLORS[0]))
}

pub(super) fn write_color(bytes: &mut Vec<u8>, color: &str) -> io::Result<()> {
    let id = DYE_COLORS
        .iter()
        .position(|&name| name == color)
        .ok_or_else(|| invalid("unknown dye color"))?;
    put_varint(bytes, id);
    Ok(())
}

pub(super) fn valid(item: &Item, registry: Option<&RegistrySnapshot>) -> bool {
    item.banner_patterns().is_ok_and(|layers| {
        registry.is_none_or(|r| {
            layers
                .iter()
                .all(|layer| r.id(REGISTRY, &layer.pattern).is_some())
        })
    })
}

pub(super) fn read(
    data: &mut &[u8],
    registry: &RegistrySnapshot,
    item: &mut Item,
) -> io::Result<bool> {
    if !is_banner(&item.id) && item.id != "minecraft:shield" {
        return Ok(false);
    }
    let count = varint(data, 5)? as usize;
    // Each two-byte layer can expand into two owned strings and an NBT
    // compound. Bound creative allocations separately from the frame size.
    if count > 4096 {
        return Ok(false);
    }
    if count > data.len() / 2 {
        return Err(invalid("truncated banner layers"));
    }
    let mut layers = Vec::with_capacity(count);
    for _ in 0..count {
        // ByteBufCodecs.holder reserves zero for inline definitions.
        let Some(pattern) = varint(data, 5)?
            .checked_sub(1)
            .and_then(|id| registry.name(REGISTRY, id))
        else {
            return Ok(false);
        };
        layers.push(BannerLayer {
            pattern: pattern.to_owned(),
            color: read_color(data)?.to_owned(),
        });
    }
    // Banners and shields both have an empty list in their item prototype.
    item.set_banner_patterns(&layers)?;
    Ok(true)
}

pub(super) fn write(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    item: &Item,
) -> io::Result<()> {
    let layers = item.banner_patterns()?;
    put_varint(bytes, layers.len());
    for layer in layers {
        let id = registry
            .id(REGISTRY, &layer.pattern)
            .ok_or_else(|| invalid("unknown banner pattern"))?;
        put_varint(bytes, id as usize + 1);
        write_color(bytes, &layer.color)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn banner_layers_use_registry_holders_and_normalize_defaults() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut banner = Item::new("blue_banner", 1)?;
    // Protocol 777. Base, creeper and triangles_top are holders 0, 4 and 42.
    // A creative dye ID of 128 falls back to white, then re-encodes as zero.
    let creative = [1, 0, 74, 8, 3, 1, 128, 1, 5, 14, 43, 15];
    assert!(super::read_patch(&creative, &registry, &mut banner)?);
    assert!(super::supported_with_registry(&banner, &registry));
    let layers = banner.banner_patterns()?;
    assert_eq!(layers[0].color, "white");
    assert_eq!(layers[1].pattern, "minecraft:creeper");
    assert_eq!(layers[1].color, "red");
    assert_eq!(layers[2].pattern, "minecraft:triangles_top");
    let mut wire = Vec::new();
    crate::menu::write_stack(&mut wire, &registry, Some(&banner))?;
    assert_eq!(wire, [1, 148, 11, 1, 0, 74, 3, 1, 0, 5, 14, 43, 15]);

    for id in ["blue_banner", "shield"] {
        let mut plain = Item::new(id, 1)?;
        assert!(super::read_patch(&[1, 0, 74, 1, 0], &registry, &mut plain)?);
        assert!(!plain.has_components());
        for holder in [0, 44] {
            let bad = [1, 0, 74, 5, 2, 1, 12, holder, 4];
            assert!(!super::read_patch(&bad, &registry, &mut plain)?);
            assert!(!plain.has_components());
        }
    }
    let mut missing = layers;
    missing[0].pattern = "minecraft:unknown".into();
    banner.set_banner_patterns(&missing)?;
    assert!(super::supported(&banner));
    assert!(!super::supported_with_registry(&banner, &registry));
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn shield_base_color_preserves_explicit_white() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut shield = Item::new("shield", 1)?;
    // The signed VarInt -1 decodes to white. White is distinct from a bare shield.
    let patch = [1, 0, 75, 5, 255, 255, 255, 255, 15];
    assert!(super::read_patch(&patch, &registry, &mut shield)?);
    assert_eq!(shield.base_color()?.as_deref(), Some("white"));
    let mut bytes = Vec::new();
    crate::menu::write_stack(&mut bytes, &registry, Some(&shield))?;
    assert_eq!(bytes, [1, 166, 11, 1, 0, 75, 0]);

    let mut banner = Item::new("white_banner", 1)?;
    assert!(!super::read_patch(&patch, &registry, &mut banner)?);
    assert!(!banner.has_components());
    Ok(())
}
