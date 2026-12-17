use super::blending::{Blender, BlendingChunk, BlendingData, PackedBlendingData};
use super::compiler::CompileError;
use super::flat::FlatLevelGeneratorPresets;
use super::material::{
    MaterialCondition, MaterialEnvironment, MaterialRegistry, MaterialRule, MaterialRuleContext,
};
use super::ops::DensityOp;
use super::presets::{WorldPreset, WorldPresets};
use super::synth::{LegacyFbmInitializer, NoiseParameters, NoiseUtils, SmearedPerlinNoise};
use super::*;
use crate::noise::Noise;
use crate::phys::BlockPos;
use crate::random::LegacyRandomSource;
use crate::worldgen_placement::GenerationHeight;
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

fn decode(value: Value) -> DensityFunction {
    serde_json::from_value(value).unwrap()
}

fn sample(compiler: &mut DensityFunctionCompiler, value: Value, p: BlockPos) -> f32 {
    compiler
        .get_sampler(&decode(value))
        .unwrap()
        .sample_value(&mut SamplerContext::default(), p)
}

fn gradient() -> Value {
    json!({"type":"minecraft:gradient","axis":"y","from_coordinate":-8,"to_coordinate":8,"from_value":-8,"to_value":8})
}

fn noise_parameters() -> Value {
    json!({"base_octave":-3,"octave_count":2})
}

#[test]
fn density_generators_and_codecs() {
    let mut compiler = DensityFunctionCompiler::new(CompileContext {
        seed: 42,
        ..Default::default()
    });
    for (metric, expected) in [
        ("euclidean", 5.),
        ("euclidean_squared", 25.),
        ("manhattan", 7.),
        ("chebyshev", 4.),
    ] {
        assert_eq!(
            sample(
                &mut compiler,
                json!({"type":"distance_to_point","point":[0,0,0],"metric":metric}),
                [3, 0, -4]
            ),
            expected
        );
    }
    assert_eq!(sample(&mut compiler, gradient(), [10, 11, -12]), 8.);
    for (tiling, expected) in [("repeat", 7.), ("mirrored_repeat", 1.)] {
        assert_eq!(
            sample(
                &mut compiler,
                json!({"type":"gradient","axis":"x","tiling":tiling,"from_coordinate":0,"to_coordinate":8,"from_value":0,"to_value":8}),
                [-1, 0, 0]
            ),
            expected
        );
    }
    assert_eq!(
        sample(
            &mut compiler,
            json!({"type":"end_outer_islands"}),
            [0, -100, 0]
        ),
        -0.84375
    );
    for (kind, expected) in [
        ("blend_alpha", 1.),
        ("blend_offset", 0.),
        ("beardifier", 0.),
    ] {
        assert_eq!(
            sample(&mut compiler, json!({"type":kind}), [1, 2, 3]),
            expected
        );
    }
    for kind in ["noise", "shift", "shift_a", "shift_b"] {
        let value = json!({"type":kind,"noise":noise_parameters(),"xz_scale":0.2,"y_scale":0.3});
        let value = sample(&mut compiler, value, [11, 29, -101]);
        assert!(value.is_finite());
        assert_ne!(value, 0.);
    }
    assert_eq!(
        sample(
            &mut compiler,
            json!({"type":"minecraft:add","argument1":1,"argument2":2}),
            [0, 0, 0],
        ),
        3.0
    );
    assert!(
        serde_json::from_value::<DensityFunction>(
            json!({"type":"minecraft:add","argument1":1,"argument3":2})
        )
        .is_err()
    );
    assert!(serde_json::from_value::<DensityFunction>(json!({"type":"custom:gradient"})).is_err());
    assert!(serde_json::from_value::<DensityFunction>(json!(1000001)).is_err());
    assert_eq!(
        serde_json::to_value(decode(json!({"type":"constant","value":0.5}))).unwrap(),
        json!(0.5)
    );
    assert_eq!(
        serde_json::to_value(decode(json!({"type":"abs","input":-0.25}))).unwrap(),
        json!({"type":"minecraft:abs","input":-0.25})
    );
}

#[test]
fn all_scalar_operations_and_volume_sampling() {
    let mut compiler = DensityFunctionCompiler::new(CompileContext::default());
    let p = [7, -2, 13];
    for (kind, expected) in [
        ("add", 2.),
        ("sub", -6.),
        ("mul", -8.),
        ("div", -0.5),
        ("min", -2.),
        ("max", 4.),
    ] {
        let f = json!({"type":kind,"left":gradient(),"right":4});
        assert_eq!(sample(&mut compiler, f, p), expected, "{kind}");
    }
    for (kind, expected) in [
        ("abs", 2.),
        ("square", 4.),
        ("cube", -8.),
        ("half_negative", -1.),
        ("quarter_negative", -0.5),
        ("reciprocal", -0.5),
        ("negate", 2.),
        ("squeeze", -0.45833334),
        ("sign", -1.),
    ] {
        assert_eq!(
            sample(&mut compiler, json!({"type":kind,"input":gradient()}), p),
            expected,
            "{kind}"
        );
    }
    assert_eq!(
        sample(&mut compiler, json!({"type":"sqrt","input":4}), p),
        2.
    );
    assert_eq!(
        sample(&mut compiler, json!({"type":"log","input":1}), p),
        0.
    );
    for (kind, expected) in [
        ("floor", -4.),
        ("round", -2.),
        ("ceil", -2.),
        ("truncate", -2.),
    ] {
        assert_eq!(
            sample(
                &mut compiler,
                json!({"type":kind,"input":-3,"multiple":2}),
                p
            ),
            expected
        );
    }
    let cases = [
        (json!({"type":"blend_density","input":gradient()}), -2.),
        (json!({"type":"cache","input":gradient()}), -2.),
        (
            json!({"type":"clamp","input":gradient(),"min":-1,"max":1}),
            -1.,
        ),
        (
            json!({"type":"find_top_surface","density":{"type":"negate","input":gradient()},"upper_bound":7,"lower_bound":-8,"cell_height":2}),
            -2.,
        ),
        (
            json!({"type":"interpolated","input":gradient(),"cell_size_xz":4,"cell_size_y":4}),
            -2.,
        ),
        (
            json!({"type":"interval_select","input":gradient(),"thresholds":[-3,-2],"functions":[3,4,5]}),
            5.,
        ),
        (
            json!({"type":"lerp","alpha":0.25,"first":0,"second":gradient()}),
            -0.5,
        ),
        (json!({"type":"pow","base":gradient(),"exponent":-2}), 0.25),
        (
            json!({"type":"range_choice","input":gradient(),"min_inclusive":-2,"max_exclusive":3,"when_in_range":1,"when_out_of_range":0}),
            1.,
        ),
        (
            json!({"type":"slice","input":gradient(),"axis":"y","coordinate":4}),
            4.,
        ),
        (
            json!({"type":"spline","spline":{"coordinate":gradient(),"points":[{"location":-4,"value":0,"derivative":1},{"location":0,"value":8,"derivative":0}]}}),
            4.5,
        ),
    ];
    let volume = DensityVolume::new([3, 4, 2], [5, -4, 13], [2, 2, 3]).unwrap();
    let mut context = SamplerContext::new(Arc::new(DensityBufferPool::new(1)), true);
    let mut output = DensityBuffer::create_unpooled(volume.size());
    for (data, expected) in cases {
        let function = decode(data.clone());
        let sampler = compiler.get_sampler(&function).unwrap();
        assert_eq!(sampler.sample_value(&mut context, p), expected, "{data}");
        sampler.sample_volume(&mut context, &mut output, volume);
        assert_eq!(
            output.get(volume.index_of_block(p).unwrap()),
            expected,
            "{data}"
        );
    }
    let division = decode(json!({"type":"div","left":gradient(),"right":gradient()}));
    let sampler = compiler.get_sampler(&division).unwrap();
    assert_eq!(sampler.sample_value(&mut context, [0, 0, 0]), 0.);
    let zero = DensityVolume::new([1; 3], [0; 3], [1; 3]).unwrap();
    let mut one = DensityBuffer::create_unpooled(1);
    context.clear_caches();
    sampler.sample_volume(&mut context, &mut one, zero);
    assert!(one.get(0).is_nan());
}

#[test]
fn compiler_shares_prepared_caches_and_slices_uniform_axes() {
    let cached = json!({"type":"cache","input":"minecraft:height"});
    let function = decode(json!({"type":"add","left":cached,"right":cached}));
    let mut compiler = DensityFunctionCompiler::new(CompileContext {
        densities: [("minecraft:height".into(), decode(gradient()))]
            .into_iter()
            .collect(),
        ..Default::default()
    });
    let optimized = compiler.optimize(&function).unwrap();
    let DensityFunction::Direct(DensityOp::Slice {
        axis: DensityAxis::Z,
        input,
        ..
    }) = optimized
    else {
        panic!("{optimized:?}")
    };
    let DensityFunction::Direct(DensityOp::Slice {
        axis: DensityAxis::X,
        input,
        ..
    }) = *input
    else {
        panic!()
    };
    let DensityFunction::Direct(DensityOp::Add { left, right }) = *input else {
        panic!()
    };
    let DensityFunction::PreparedCache { index, .. } = *left else {
        panic!()
    };
    assert!(matches!(*right,DensityFunction::PreparedCache {index:i,..} if index==i));
    assert_eq!(
        sample(
            &mut compiler,
            json!({"type":"cache","input":"height"}),
            [99, 6, 3]
        ),
        6.
    );
    let mut cyclic = DensityFunctionCompiler::new(CompileContext {
        densities: [(
            "minecraft:cycle".into(),
            decode(json!({"type":"cache","input":"cycle"})),
        )]
        .into_iter()
        .collect(),
        ..Default::default()
    });
    assert!(matches!(
        cyclic.get_sampler(&decode(json!("cycle"))),
        Err(CompileError::ReferenceCycle(_))
    ));
}

#[test]
fn density_buffers_reuse_and_expire() {
    let arena = DensityBufferPool::new(1);
    {
        let mut large = arena.acquire(31);
        assert_eq!(large.capacity(), 32);
        large.fill(17.);
        assert!(arena.is_empty());
    }
    {
        let small = arena.acquire(5);
        assert_eq!(small.capacity(), 32);
        assert_eq!(small.values(), [17.; 5]);
        assert_eq!(arena.acquire(0).capacity(), 0);
    }
    assert_eq!(arena.len(), 2);
    arena.garbage_collect();
    assert_eq!(arena.len(), 2);
    arena.garbage_collect();
    assert!(arena.is_empty());
    let volume = DensityVolume::new([3, 4, 5], [-1, 3, 7], [2, 3, 4]).unwrap();
    assert_eq!(volume.index_of_block([1, 9, 11]), Some(18));
    assert_eq!(volume.index_of_block([0, 9, 11]), None);
    assert_eq!(volume.max_block(), [4, 14, 26]);
}

#[test]
fn smeared_perlin_and_legacy_fbm() {
    let noise = SmearedPerlinNoise::with_fma(&mut LegacyRandomSource::new(4), 0.25, false);
    let perlin = crate::noise::PerlinNoise::new(&mut LegacyRandomSource::new(4));
    let volume = DensityVolume::new([3, 2, 5], [-5, 0, 1], [2, 1, 4]).unwrap();
    let mut out = DensityBuffer::create_unpooled(volume.size());
    noise.add_to_density_volume(&mut out, volume, 0.125, 0.125, 0.5);
    for (i, [x, y, z]) in volume.blocks().enumerate() {
        let [x, y, z] = [x, y, z].map(|v| f64::from(v) * 0.125);
        assert!((out.get(i) - 0.5 * noise.get(x, y, z)).abs() < 1.0e-7);
        assert_eq!(noise.get(x, y, z), perlin.smeared([x, y, z], 0.25));
    }
    // Float bits from the assembled Java sampler with FMA enabled.
    let expected = [
        0x3d435b26, 0x3d312ab2, 0x3d2b2150, 0xbdca3746, 0xbd56a4ff, 0xbe792ac8, 0x3d8f3597,
        0x3d57061c, 0x3ded9d34, 0x3dea8e2c, 0xbd433af0, 0xbbac9cd0, 0x3f017d2c, 0x3eeaa463,
        0x3ef1ea42, 0x3efd312b, 0x3e8f662d, 0x3ebc4c7c, 0x3eca4248, 0x3ecb82f8, 0x3e4c332c,
        0x3e6d5e58, 0x3caa8880, 0x3d8f7588, 0x3ec2cd29, 0x3eacbddb, 0x3ea2a6a0, 0x3e8f04ac,
        0x3e743aa6, 0x3e486970,
    ];
    let fused = SmearedPerlinNoise::with_fma(&mut LegacyRandomSource::new(4), 0.25, true);
    out.fill(0.);
    fused.add_to_density_volume(&mut out, volume, 0.125, 0.125, 0.5);
    for (i, ([x, y, z], bits)) in volume.blocks().zip(expected).enumerate() {
        let [x, y, z] = [x, y, z].map(|v| f64::from(v) * 0.125);
        assert_eq!(fused.get(x, y, z).to_bits(), bits);
        assert_eq!(out.get(i).to_bits(), (0.5 * f32::from_bits(bits)).to_bits());
    }
    assert_eq!(noise.range(), [-2.25, 2.25]);
    let standalone = LegacyFbmInitializer::create_for_legacy_nether_biome(
        &mut LegacyRandomSource::new(4),
        0,
        &[1.],
    )
    .unwrap();
    assert_eq!(standalone.get(1., 2., 3.), perlin.get(1., 2., 3.));
    assert_eq!(
        NoiseUtils::bias_towards_extreme(0.5, 1.),
        0.5 + 1. / std::f64::consts::PI
    );
}

struct MaterialFixture;
impl MaterialEnvironment for MaterialFixture {
    fn surface_depth(&self, _: i32, _: i32) -> i32 {
        2
    }
    fn surface_secondary(&self, _: i32, _: i32) -> f64 {
        0.5
    }
    fn biome(&self, _: BlockPos) -> String {
        "minecraft:snowy_plains".into()
    }
    fn cold_enough_to_snow(&self, biome: &str, pos: BlockPos, _: i32) -> bool {
        biome == "minecraft:snowy_plains" && pos[1] > 0
    }
    fn noise(&self, _: &str, _: BlockPos) -> f64 {
        0.5
    }
    fn positional_random(&self, _: &str, _: BlockPos, _: usize) -> f32 {
        0.25
    }
    fn band(&self, _: BlockPos) -> Value {
        json!({"Name":"minecraft:terracotta"})
    }
}

#[test]
fn material_condition_and_material_rule() {
    let mut compiler = DensityFunctionCompiler::new(CompileContext::default());
    let preliminary = compiler
        .get_sampler(&DensityFunction::constant(5.))
        .unwrap();
    let volume = DensityVolume::new([2; 3], [0, 5, 0], [1; 3]).unwrap();
    let mut context = MaterialRuleContext::new(
        GenerationHeight {
            min_y: -64,
            height: 384,
            sea_level: 63,
        },
        volume,
        SamplerContext::default(),
        &MaterialFixture,
        preliminary,
    );
    context.update_xz(0, 0, 0, 0);
    context.update_y(1, 0, i32::MIN, 5);
    assert_eq!(context.min_surface_level(), -1);
    let mut registry = MaterialRegistry::default();
    registry.conditions.insert("minecraft:elevation".into(),serde_json::from_value::<MaterialCondition>(json!({"type":"minecraft:y_above","anchor":{"absolute":5},"surface_depth_multiplier":1,"add_stone_depth":true})).unwrap());
    let rule:MaterialRule=serde_json::from_value(json!({"type":"minecraft:sequence","sequence":[
        {"type":"minecraft:condition","if_true":"minecraft:elevation","then_run":{"type":"minecraft:block","result_state":{"Name":"minecraft:stone"}}},
        {"type":"minecraft:condition","if_true":{"type":"minecraft:temperature"},"then_run":{"type":"minecraft:block","result_state":{"Name":"minecraft:snow_block"}}}
    ]})).unwrap();
    let mut rule = rule
        .compile(&registry, &mut compiler, &mut context)
        .unwrap();
    assert_eq!(
        rule.try_apply(&mut context, [0, 5, 0]),
        Some(json!({"Name":"minecraft:snow_block"}))
    );
    context.update_y(1, 0, i32::MIN, 6);
    assert_eq!(
        rule.try_apply(&mut context, [0, 6, 0]),
        Some(json!({"Name":"minecraft:stone"}))
    );
    context.update_y(0, 0, i32::MIN, 0);
    assert_eq!(rule.try_apply(&mut context, [0, 0, 0]), None);
}

struct OldChunk;
impl BlendingChunk for OldChunk {
    fn world_surface(&self, _: i32, _: i32) -> Option<i32> {
        Some(14)
    }
    fn block_id(&self, [_, y, _]: BlockPos) -> &str {
        if y <= 14 {
            "minecraft:stone"
        } else {
            "minecraft:air"
        }
    }
    fn is_ground(&self, [_, y, _]: BlockPos) -> bool {
        y <= 14
    }
    fn noise_biome(&self, _: BlockPos) -> String {
        "minecraft:plains".into()
    }
}

#[test]
fn blending_data_and_blender() {
    let packed: PackedBlendingData =
        serde_json::from_value(json!({"min_section":0,"max_section":2})).unwrap();
    assert!(
        serde_json::from_value::<PackedBlendingData>(
            json!({"min_section":0,"max_section":1,"heights":[3]})
        )
        .is_err()
    );
    let mut data = BlendingData::unpack(packed);
    data.calculate_data(&OldChunk, &[[0, -1], [1, 0], [1, -1]]);
    assert_eq!(data.height(0, 0), Some(14.));
    assert_eq!(data.height(4, 0), Some(14.));
    assert_eq!(data.height(1, 1), None);
    assert_eq!(data.density([0, 0, 0]), Some(0.1));
    assert!(data.pack().heights.is_some());
    let data = Arc::new(data);
    let blender = Arc::new(Blender::around([0, 0], |p| {
        (p == [0, 0]).then(|| data.clone())
    }));
    assert_eq!(blender.blend_offset_and_factor(16, 0).alpha, 0.);
    assert_eq!(blender.blend_density([0, 0, 0], -1.), 0.1);
    assert_eq!(blender.blend_biome([0, 0, 0]), Some("minecraft:plains"));
    assert!(blender.blocks_carving([7, 15, 7]));
    assert!(blender.blend_offset_and_factor(0, 8).alpha > 0.);
    let volume = DensityVolume::new([2, 3, 4], [0, -1, 0], [1; 3]).unwrap();
    let buffer = blender.output_buffer(volume);
    assert_eq!(buffer.get(0, 0), blender.blend_offset_and_factor(0, 0));
    assert_eq!(buffer.get(80, 80), blender.blend_offset_and_factor(80, 80));
    let mut ctx = SamplerContext::default();
    ctx.set_blender(blender);
    ctx.set_field(Blender::ALPHA_KEY, Arc::new(buffer).create_alpha_sampler());
    let mut compiler = DensityFunctionCompiler::new(CompileContext::default());
    let sampler = compiler
        .get_sampler(&decode(json!({"type":"minecraft:blend_alpha"})))
        .unwrap();
    assert_eq!(sampler.sample_value(&mut ctx, [0, 100, 0]), 0.);
}

#[test]
fn world_and_flat_presets() {
    let normal = WorldPresets::create_normal_world_dimensions();
    let keys = normal
        .create_world_dimensions()
        .into_iter()
        .map(|(id, _)| id)
        .collect::<Vec<_>>();
    assert_eq!(
        keys,
        [
            "minecraft:overworld",
            "minecraft:the_nether",
            "minecraft:the_end"
        ]
    );
    assert_eq!(
        WorldPresets::from_settings(&normal),
        Some(WorldPresets::NORMAL)
    );
    assert_eq!(
        WorldPresets::from_settings(&WorldPresets::create_test_world_dimensions()),
        Some(WorldPresets::FLAT)
    );
    assert!(serde_json::from_value::<WorldPreset>(json!({"dimensions":{}})).is_err());
    assert_eq!(WorldPresets::bootstrap().len(), 7);
    let flats = FlatLevelGeneratorPresets::bootstrap();
    assert_eq!(flats.len(), 9);
    let classic = &flats[FlatLevelGeneratorPresets::CLASSIC_FLAT];
    assert_eq!(classic.settings.layers[0].block, "minecraft:bedrock");
    assert_eq!(classic.settings.layers[2].block, "minecraft:grass_block");
    let water = &flats[FlatLevelGeneratorPresets::WATER_WORLD];
    assert_eq!(
        water
            .settings
            .layers
            .iter()
            .map(|layer| layer.height)
            .sum::<u32>(),
        170
    );
    assert_eq!(super::carver::WorldCarverTypes::bootstrap().len(), 2);
    assert!(super::carver::WorldCarverTypes::lookup("nether_cave").is_none());
}

fn fixture_registry<T: serde::de::DeserializeOwned>(
    dir: &Path,
) -> std::collections::HashMap<String, T> {
    fn load<T: serde::de::DeserializeOwned>(
        base: &Path,
        dir: &Path,
        result: &mut std::collections::HashMap<String, T>,
    ) {
        for item in std::fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                load(base, &path, result);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "json")
            {
                let name = path.strip_prefix(base).unwrap().with_extension("");
                let value = serde_json::from_slice(&std::fs::read(&path).unwrap())
                    .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                result.insert(format!("minecraft:{}", name.display()), value);
            }
        }
    }
    let mut result = std::collections::HashMap::new();
    load(dir, dir, &mut result);
    result
}

/// Set CANVAS_WORLDGEN_FIXTURES to the assembled worldgen resource directory.
#[test]
fn vanilla_canvas_worldgen_fixtures() {
    let Ok(root) = std::env::var("CANVAS_WORLDGEN_FIXTURES") else {
        return;
    };
    let root = Path::new(&root);
    let densities = fixture_registry::<DensityFunction>(&root.join("density_function"));
    assert!(!densities.is_empty());
    let density_count = densities.len();
    let mut compiler = DensityFunctionCompiler::new(CompileContext {
        seed: 2077,
        densities: densities.clone(),
        noises: fixture_registry::<NoiseParameters>(&root.join("noise")),
        ..Default::default()
    });
    let mut context = SamplerContext::new(Arc::new(DensityBufferPool::new(1)), true);
    let volume = DensityVolume::new([2; 3], [-17, 66, 9], [1; 3]).unwrap();
    let mut buffer = DensityBuffer::create_unpooled(volume.size());
    for (id, density) in densities {
        let encoded = serde_json::to_value(&density).unwrap();
        assert_eq!(density, decode(encoded), "{id}");
        let sampler = compiler
            .get_sampler(&DensityFunction::Reference(id.clone()))
            .unwrap_or_else(|error| panic!("{id}: {error}"));
        assert!(
            sampler.sample_value(&mut context, [-17, 66, 9]).is_finite(),
            "{id}"
        );
        sampler.sample_volume(&mut context, &mut buffer, volume);
        assert!(buffer.values().iter().all(|n| n.is_finite()), "{id}");
    }
    let worlds = fixture_registry::<WorldPreset>(&root.join("world_preset"));
    for (id, value) in WorldPresets::bootstrap() {
        assert_eq!(worlds[id], value, "{id}");
    }
    let flats = fixture_registry::<flat::FlatLevelGeneratorPreset>(
        &root.join("flat_level_generator_preset"),
    );
    for (id, mut expected) in FlatLevelGeneratorPresets::bootstrap() {
        let mut actual = flats[id].clone();
        for preset in [&mut expected, &mut actual] {
            if let Some(Value::Array(structures)) = &mut preset.settings.structure_overrides {
                structures.sort_by_key(Value::to_string);
            }
        }
        assert_eq!(actual, expected, "{id}");
    }
    let carvers = fixture_registry::<Value>(&root.join("carver"));
    for (id, json) in &carvers {
        let decoded = super::carver::WorldCarverTypes::decode(json)
            .unwrap_or_else(|error| panic!("{id}: {error}"));
        assert_eq!(
            super::carver::WorldCarverTypes::decode(&decoded.to_json()).unwrap(),
            decoded,
            "{id}"
        );
    }
    let material_rules = fixture_registry::<MaterialRule>(&root.join("material_rule"));
    let material_conditions =
        fixture_registry::<MaterialCondition>(&root.join("material_condition"));
    assert!(!material_rules.is_empty() && !material_conditions.is_empty());
    for rule in material_rules.values() {
        let encoded = serde_json::to_value(rule).unwrap();
        assert_eq!(*rule, serde_json::from_value(encoded).unwrap());
    }
    for condition in material_conditions.values() {
        let encoded = serde_json::to_value(condition).unwrap();
        assert_eq!(*condition, serde_json::from_value(encoded).unwrap());
    }
    eprintln!(
        "verified {} carvers, {} material rules and {} material conditions",
        carvers.len(),
        material_rules.len(),
        material_conditions.len()
    );
    eprintln!(
        "verified {} density definitions, {} world presets and {} flat presets",
        density_count,
        worlds.len(),
        flats.len()
    );
}
