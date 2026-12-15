use flate2::Crc;
use rustolia::climate::BiomePreset;
use rustolia::terrain::*;
use serde_json::{Value, json};

fn fixture(expression: Value) -> Vec<u8> {
    let overworld = json!({
        "noise": {"min_y":-64,"height":384},
        "aquifers":{"barrier":0, "fluid_level_floodedness":1, "fluid_level_spread":0,
            "lava":0,"exclusion":0,"surface_level":56},
        "sea_level":63,"legacy_random_source":false,
        "default_block":"minecraft:stone", "default_fluid":"minecraft:water",
        "noise_router":{"chunk_surface_level":5.5,"final_density":"minecraft:sample"}
    });
    let nether = json!({
        "noise": {"min_y":0,"height":128},
        "sea_level":32,"legacy_random_source":true,
        "default_block":"minecraft:netherrack", "default_fluid":"minecraft:lava",
        "noise_router":{"chunk_surface_level":0.,"final_density":"minecraft:sample"}
    });
    let graph = json!({
        "settings":{
            "minecraft:overworld":overworld, "minecraft:nether":nether,
            "minecraft:end":{
                "noise":{"min_y":0,"height":128},
                "sea_level":0,"legacy_random_source":true,
                "default_block":"minecraft:end_stone","default_fluid":"minecraft:air",
                "noise_router":{"chunk_surface_level":0,"final_density":"minecraft:sample"}
            },
            "minecraft:large_biomes":overworld, "minecraft:amplified":overworld
        },
        "functions":{"minecraft:sample":expression}
    });
    let mut out = b"RTRN".to_vec();
    for n in [1i32, 777, rustolia::chunk::DATA_VERSION] {
        out.extend(n.to_be_bytes());
    }
    serde_json::to_writer(&mut out, &graph).unwrap();
    let mut crc = Crc::new();
    crc.update(&out);
    out.extend(crc.sum().to_be_bytes());
    out
}

fn gradient() -> Value {
    json!({"type":"minecraft:gradient","axis":"y","from_coordinate":-16,
        "to_coordinate":16,"from_value":-1.0,"to_value":1.0})
}

#[test]
fn interpolation_across_negative_cells_and_extreme_columns() {
    let graph = json!({"type":"minecraft:interpolated","cell_size_xz":4,"cell_size_y":8,
        "input":{"type":"minecraft:square","input":gradient()}});
    let terrain = Terrain::from_bytes(&fixture(graph)).unwrap();
    let sampler = terrain.sampler(BiomePreset::Overworld, 0);
    assert_eq!(sampler.density([-1, -16, -1]), 1.);
    assert_eq!(sampler.density([-1, -12, -1]), 0.625);
    assert_eq!(sampler.density([-1, -8, -1]), 0.25);
    assert_eq!(sampler.chunk_surface_level(-1, -1), 5.5);
    let chunk = sampler.density_chunk(-1, -1);
    let first = &chunk[..384];
    assert_eq!(first[64 - 12], 0.625);
    assert_eq!(first, sampler.density_column(-16, -16));
    assert_eq!(first, sampler.density_column(i32::MAX, i32::MIN));
    let nether = terrain.sampler(BiomePreset::Nether, 0);
    assert_eq!(nether.density_column(0, 0).len(), 128);
}

#[test]
fn ranges_choose_half_open_intervals_and_references_must_be_acyclic() {
    let graph = json!({"type":"minecraft:interval_select","input":gradient(),
        "thresholds":[-0.5,0.5],"functions":[9,4,2]});
    let terrain = Terrain::from_bytes(&fixture(graph)).unwrap();
    let sampler = terrain.sampler(BiomePreset::Amplified, -9);
    for (y, value) in [(-9, 9.), (-8, 4.), (7, 4.), (8, 2.)] {
        assert_eq!(sampler.density([0, y, 0]), value);
    }
    for bad in [
        json!("minecraft:sample"),
        json!("minecraft:missing"),
        json!({"type":"minecraft:clamp","input":1,"min":2,"max":1}),
        json!({"type":"minecraft:interval_select","input":0,"thresholds":[0],"functions":[1]}),
        json!({"type":"minecraft:unsupported"}),
    ] {
        assert!(Terrain::from_bytes(&fixture(bad)).is_err());
    }
}

#[test]
fn checksum_version_and_input_size_are_checked() {
    let mut data = fixture(gradient());
    for len in [0, 4, 15, 20, data.len() - 1] {
        assert!(Terrain::from_bytes(&data[..len]).is_err());
    }
    for offset in [0, 7, 11, 15, 20, data.len() - 1] {
        data[offset] ^= 1;
        assert!(Terrain::from_bytes(&data).is_err());
        data[offset] ^= 1;
    }
    data.resize(1024 * 1024 + 1, 0);
    assert!(Terrain::from_bytes(&data).is_err());
}

#[test]
fn base_fill_distinguishes_positive_density_and_both_lava_limits() {
    let terrain = Terrain::from_bytes(&fixture(json!(0))).unwrap();
    let nether = terrain.sampler(BiomePreset::Nether, -42);
    let nether_column = nether.base_column(-13, 2);
    assert!(
        nether_column[..32]
            .iter()
            .all(|cell| cell.block == BaseBlock::Lava)
    );
    assert!(
        nether_column[32..]
            .iter()
            .all(|cell| cell.block == BaseBlock::Air)
    );
    assert!(!nether_column.iter().any(|cell| cell.schedule_fluid_update));
    let overworld = terrain.sampler(BiomePreset::Overworld, -42);
    let column = overworld.base_column(-13, 2);
    assert!(
        column[..10]
            .iter()
            .all(|cell| cell.block == BaseBlock::Lava)
    );
    assert!(
        column[127..]
            .iter()
            .all(|cell| cell.block == BaseBlock::Air)
    );
    assert!(
        column[64..120]
            .iter()
            .all(|cell| cell.block == BaseBlock::Water)
    );
    assert!(
        column
            .iter()
            .filter(|c| c.schedule_fluid_update)
            .all(|c| matches!(c.block, BaseBlock::Water | BaseBlock::Lava))
    );
    let solid = Terrain::from_bytes(&fixture(json!(0.001))).unwrap();
    for (preset, block) in [
        (BiomePreset::Overworld, BaseBlock::Stone),
        (BiomePreset::Nether, BaseBlock::Netherrack),
    ] {
        let col = solid.sampler(preset, 1).base_column(-5, -5);
        assert!(
            col.iter()
                .all(|c| c.block == block && !c.schedule_fluid_update)
        );
        assert!(block.name().starts_with("minecraft:"));
    }
}

#[test]
fn end_uses_legacy_seed_and_wider_cells_without_liquids() {
    let graph = json!({"type":"minecraft:interpolated","cell_size_xz":8,"cell_size_y":4,
        "input":{"type":"minecraft:square","input":gradient()}});
    let terrain = Terrain::from_bytes(&fixture(graph)).unwrap();
    let end = terrain.sampler(BiomePreset::End, 123);
    assert_eq!(
        end.settings(),
        TerrainSettings {
            min_y: 0,
            height: 128,
            sea_level: 0
        }
    );
    let column = end.base_column(-7, -1);
    assert_eq!(column[0].block, BaseBlock::Air);
    assert!(
        column[1..]
            .iter()
            .all(|cell| cell.block == BaseBlock::EndStone)
    );
    let chunk = end.density_chunk(-1, -1);
    assert_eq!(chunk[2], 0.03125);
    assert_eq!(&chunk[249 * 128..250 * 128], end.density_column(-7, -1));
    let islands = rustolia::noise::EndIslands::new(-82);
    assert_eq!(islands.erosion(0, 0), 0.5625);
    assert_eq!(islands.erosion(512, 0), -0.84375);
    for x in [-29999999, -1027, -15, 15, 1027, 29999999] {
        let v = islands.outer(x, 1237);
        assert!((-0.84375..=0.5625).contains(&v));
        assert_eq!(v, islands.outer(x / 8 * 8, 1232));
    }
}
