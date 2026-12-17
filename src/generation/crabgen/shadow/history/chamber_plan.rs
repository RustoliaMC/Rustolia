//! Structured 26.3 experiment. Keep separate from the structure-free FeaturePlan checks.
use super::*;

#[test]
#[ignore = "requires both 26.3 chamber JFR source files plus the local trial snapshots"]
fn observed_chamber_feature_orders() -> io::Result<()> {
    let env_path = |key: &str| {
        env::var_os(key)
            .map(PathBuf::from)
            .ok_or_else(|| invalid(format!("missing {key}")))
    };
    let root = env_path("CRABGEN_CHAMBER_ORDER_263")?;
    let expected = (1026..=1032)
        .flat_map(|z| (1019..=1025).map(move |x| ChunkPos::new(x, z)))
        .collect::<Vec<_>>();
    let cases = [
        (
            "01-frozen",
            read_order(&root.join("01-frozen/order.txt"), &expected)?,
        ),
        (
            "02-frozen",
            read_order(&root.join("02-frozen/order.txt"), &expected)?,
        ),
    ];
    let output = order_destination(&env_path("CRABGEN_CHAMBER_CAPTURE_263")?)?;
    let controls = Controls::load();
    let registry = Arc::new(controls.registry);
    assert_eq!(registry.data_version(), DATA_VERSION as u32);
    write_biome_table(&output, &registry)?;
    let host = Generator::load(Arc::clone(&registry), BiomePreset::Overworld, 12345)?
        .fresh_preview(true)?;
    let Decoration::Structures(features, _) = &host.decoration else {
        return Err(invalid("expected structured decoration"));
    };
    let plan = host
        .decoration_plan()
        .ok_or_else(|| invalid("missing host structure plan"))?;
    let provider = Provider::open(&controls.data, &registry, 12345, 1, true)?;
    let mut worker = provider.worker();
    let mut inputs = HashMap::new();
    for z in 1025..=1033 {
        for x in 1018..=1026 {
            let at = ChunkPos::new(x, z);
            inputs.insert(at, worker.carve(at)?);
        }
    }
    for (name, order) in cases {
        let ordered = features.replay_chamber_order(
            &order,
            |at| {
                let input = &inputs[&at];
                Ok((Arc::clone(&input.volume), Arc::clone(&input.floor)))
            },
            &plan,
            host.sampler.inner(),
            &registry,
        )?;
        assert_eq!(ordered.len(), 25);
        let dir = output.join(name);
        let (columns, extras): (Vec<_>, Vec<_>) = ordered
            .into_iter()
            .map(|(at, (volume, nests, data))| ((at, volume), (nests, data)))
            .unzip();
        write_order_capture(&dir, 12345, &order, &columns)?;
        let window = dir.join("window");
        fs::create_dir(&window)?;
        for (i, ((at, mut column), (nests, structures))) in
            columns.into_iter().zip(extras).enumerate()
        {
            assert_eq!(
                at,
                ChunkPos::new(1020 + (i % 5) as i32, 1027 + (i / 5) as i32)
            );
            let input = &inputs[&at];
            assert_eq!(column.volume.biomes, input.volume.biomes);
            column.prepend_terrain_updates(at, host.sampler.settings().min_y >> 4, &input.marks)?;
            let mut chunk = host.finish_decoration(at, column, nests, Some(&structures))?;
            chunk
                .prepare_preview(host.stage())
                .map_err(io::Error::other)?;
            chunk.mark_generated_block_entities_live(&registry);
            if at == ChunkPos::new(1022, 1029) {
                let vault = chunk.block(16361, -23, 16475).expect("missing vault block");
                assert_eq!(*vault.name(), "minecraft:vault");
            }
            let bytes = crate::nbt::write_file(&chunk.preview_nbt()).map_err(io::Error::other)?;
            fs::File::create_new(window.join(format!("{}.{}.nbt", at.x, at.z)))?
                .write_all(&bytes)?;
        }
        eprintln!("seed 12345 trial chamber {name}: 49 ordered invocations, 25 columns");
    }
    Ok(())
}
