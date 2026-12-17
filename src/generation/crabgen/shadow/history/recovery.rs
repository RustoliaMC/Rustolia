//! Seed-zero private forest columns. Replaying an observed order checks
//! recovery against serial placement, independently of stock save parity.

use super::*;

#[test]
#[ignore = "requires Java 26.3 registry, data and terrain tables"]
fn feature_recovery_across_eastward_eviction() -> io::Result<()> {
    let center = ChunkPos::new(3, -12);
    let sources = (-15..=-9)
        .flat_map(|z| (0..=6).map(move |x| ChunkPos::new(x, z)))
        .collect::<Vec<_>>();
    // Includes the new easternmost pristine strip. Neither the optional
    // Java order files nor this test supply any decorated states.
    let trial = Trial::with_inputs(ChunkPos::new(-1, -16), [10, 9])?;
    let Decoration::Features(features) = &trial.host.decoration else {
        return Err(invalid("missing structure-free decoration"));
    };
    let check = |name: &str, order: &[ChunkPos]| {
        eprintln!("Seed 0, {name}: 49 cold visits then seven fresh sources");
        features.check_feature_recovery(
            center,
            order,
            |pos| {
                let input = &trial.inputs[&pos];
                (
                    Arc::clone(&input.volume),
                    Arc::clone(&input.floor),
                    Arc::clone(&input.marks),
                )
            },
            (&trial.host.registry, trial.host.sampler.inner()),
        )
    };
    check("x-fast", &sources)?;
    if let Some(root) = env::var_os("CRABGEN_ORDER_263").map(PathBuf::from) {
        for name in ["01-frozen", "02-frozen"] {
            let order = read_order(&root.join(name).join("order.txt"), &sources)?;
            check(name, &order)?;
        }
    }
    Ok(())
}
