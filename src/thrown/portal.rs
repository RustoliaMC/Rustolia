//! Sweep the physical projectile body to the actual hit location. Collect
//! contacts only. The owning world resolves them after a successful step.
use super::*;

#[derive(Default)]
pub(crate) struct PortalTouches {
    pub portals: Vec<Pos>,
    pub arrow_motion: Option<Point>,
}

pub(super) fn crossed(
    registry: &RegistrySnapshot,
    mut from: Point,
    mut to: Point,
    read: &mut impl FnMut(Pos) -> Option<u32>,
    kind: Kind,
    requested: Point,
    mut contacts: Option<&mut PortalTouches>,
) -> Option<bool> {
    if kind.wind() {
        from[1] -= f64::from(0.15f32);
        to[1] -= f64::from(0.15f32);
    }
    let mut result = Some(false);
    let visit = |cell, end| {
        if result != Some(false) {
            return;
        }
        let Some(state) = read(cell).and_then(|id| registry.block_state(id)) else {
            result = None;
            return;
        };
        if matches!(
            state.name.as_str(),
            "minecraft:nether_portal" | "minecraft:end_gateway"
        ) || end && state.name == "minecraft:end_portal"
        {
            if let Some(found) = contacts.as_deref_mut() {
                if !found.portals.contains(&cell) {
                    found.portals.push(cell);
                }
            } else {
                result = Some(true);
            }
        }
    };
    let body = bounds(to, kind.size());
    if matches!(kind, Kind::Firework { .. }) {
        crate::portal::visit_resolved(from, to, body, requested, visit);
    } else {
        crate::portal::visit_segment(from, to, body, visit);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::Tag;
    use crate::random::LegacyRandomSource;

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn pearls_restore_builtin_dimensions_and_stop_at_portals() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let shooter = EntityPose {
            pos: [0.5, 64., 0.5],
            grounded: true,
            ..Default::default()
        };
        let shot = Thrown::launch(
            1,
            2,
            Item::new("ender_pearl", 16)?,
            shooter,
            1.62,
            &mut LegacyRandomSource::new(11),
        )?;
        let mut data = shot.save([3; 16])?;
        let (mut restored, owner) = Thrown::load(4, &data)?;
        assert_eq!((restored.owner, owner), (0, [3; 16]));
        assert_eq!(restored.pose, shot.pose);
        data.insert("level", Tag::String("minecraft:the_end".into()));
        assert_eq!(
            Thrown::load(4, &data)?.0.dimension,
            crate::level::BuiltinDimension::End
        );
        let air = registry.default_block_state("minecraft:air").unwrap();
        restored.pose.motion = [0., 0.03, 3.];
        assert!(!restored.step(&registry, None, |p| (p[2] != 1).then_some(air), []));
        assert!(!restored.unsupported_portal());
        for name in [
            "minecraft:end_portal",
            "minecraft:end_gateway",
            "minecraft:nether_portal",
        ] {
            let portal = registry.default_block_state(name).unwrap();
            let mut pearl = restored.clone();
            let cell = |p: Pos| Some(if p == [0, 65, 1] { portal } else { air });
            assert!(!pearl.step(&registry, None, cell, []));
            assert!(pearl.unsupported_portal());
            assert!(pearl.save(owner).is_err());
            // A nearer stone wall ends this step before the portal.
            let stone = registry.default_block_state("minecraft:stone").unwrap();
            let mut blocked = restored.clone();
            assert!(blocked.step(
                &registry,
                None,
                |p| Some(match p[2] {
                    1 => stone,
                    2 => portal,
                    _ => air,
                }),
                []
            ));
            assert!(!blocked.unsupported_portal());
            assert_eq!(blocked.hit, Some(Hit::Block([0, 65, 1], 2)));
        }
        Ok(())
    }
}
