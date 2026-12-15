//! Entity.findOrCreatePortalAsync loads the End spawn within 16 blocks
//! and calls EndPlatformFeature at END_SPAWN_POINT.below(). Folia disables
//! the END_PLATFORM PortalCreateEvent in that feature.
use super::*;
use crate::level::BuiltinDimension;
use crate::portal::Edit;
use crate::ticket::FULL_CHUNK_LEVEL;

const END_SPAWN_POINT: [i32; 3] = [100, 50, 0];

impl World {
    /// An END transition redirected by EntityPortalAsyncEvent can target
    /// a non-End level. It uses the compass column and the no-leaves
    /// heightmap. This is separate from leaving the End via alive respawn.
    pub(in crate::play) fn redirected_end_spawn(
        &self,
    ) -> io::Result<Option<(PortalSnapshot, [f64; 3])>> {
        let [x, _, z] = self.sync_spawn(&mut 0).pos.map(|v| v.floor() as i32);
        let center = ChunkPos::new(x >> 4, z >> 4);
        let snapshot = self.portal_columns(center, vec![(center, FULL_CHUNK_LEVEL)])?;
        let (Some(chunk), Some(registry)) = (snapshot.chunk(center), self.registry.as_ref()) else {
            return Ok(None);
        };
        let bounds = self.dimension().build_range();
        let mut top = bounds.start;
        for y in bounds.rev() {
            let Some(meta) = chunk
                .block(x, y, z)
                .and_then(|b| registry.chunk_metadata(b))
            else {
                return Ok(None);
            };
            if meta.motion_blocking_no_leaves {
                top = y + 1;
                break;
            }
        }
        Ok(Some((
            snapshot,
            [f64::from(x) + 0.5, f64::from(top), f64::from(z) + 0.5],
        )))
    }

    /// Keep the destination window active through the player's handoff.
    pub(in crate::play) fn prepare_end_spawn(&self) -> io::Result<Option<PortalSnapshot>> {
        if self.dimension() != BuiltinDimension::End {
            return Ok(None);
        }
        let [x, _, z] = END_SPAWN_POINT;
        let center = ChunkPos::new(x >> 4, z >> 4);
        let mut columns = Vec::with_capacity(9);
        for cz in ((z - 16) >> 4)..=((z + 16) >> 4) {
            for cx in ((x - 16) >> 4)..=((x + 16) >> 4) {
                columns.push((ChunkPos::new(cx, cz), FULL_CHUNK_LEVEL));
            }
        }
        let ready = self.portal_columns(center, columns)?;
        if !self.publish_destination(&ready, END_SPAWN_POINT, &platform())? {
            return Ok(None);
        }
        Ok(Some(ready))
    }
}

// The owner rechecks all 100 cells against the snapshot before it commits
// changes. Unchanged cells do not receive drops, particles or block writes.
fn platform() -> Vec<Edit> {
    let [x, y, z] = END_SPAWN_POINT;
    let mut edits = Vec::with_capacity(100);
    for dz in -2..=2 {
        for dx in -2..=2 {
            for dy in -1..=2 {
                edits.push(Edit {
                    pos: [x + dx, y - 1 + dy, z + dz],
                    state: BlockState::new(if dy == -1 {
                        "minecraft:obsidian"
                    } else {
                        "minecraft:air"
                    }),
                    flags: 3,
                });
            }
        }
    }
    edits
}

#[test]
#[ignore = "requires the Canvas registry, terrain and block loot snapshots"]
fn end_platform_repairs_both_chunks_and_drops_only_changed_cells() -> io::Result<()> {
    use crate::climate::BiomePreset;
    use crate::generation::{Generator, MARKER};
    use crate::loot::{LootTables, VANILLA_LOOT};
    use crate::registry::VANILLA_SNAPSHOT;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let overworld = Generator::load(registry.clone(), BiomePreset::Overworld, 0)?;
    std::fs::write(root.join("rustolia.terrain"), MARKER)?;
    std::fs::write(root.join("terrain.seed"), overworld.preview_metadata())?;
    let settings = PlaySettings {
        loot: Some(Arc::new(LootTables::load(VANILLA_LOOT)?)),
        ..Default::default()
    };
    let generator = Generator::load(registry.clone(), BiomePreset::End, 0)?;
    let (mut world, executor) = World::open_dimension(root, &settings, generator, false)?;
    let path = crate::level::dimension_path(root, BuiltinDimension::End.id())?;
    world.registry = Some(registry.clone());
    world.loot = settings.loot.clone();
    world.install_ground(
        &path,
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root, &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(
        &path,
        registry,
        roster.entities_for(BuiltinDimension::End),
        &settings,
        true,
    )?;
    world.portal_create_events = Some(Arc::new(|_| false));
    let center = ChunkPos::new(6, 0);
    let first = world.prepare_end_spawn()?.expect("End platform");
    let (view, _) = world.watch(center)?;
    drop(first);

    let stone = BlockState::new("minecraft:stone");
    let obsidian = BlockState::new("minecraft:obsidian");
    for (pos, state) in [
        ([98, 48, -2], stone.clone()),
        ([102, 51, 2], obsidian.clone()),
        ([100, 49, 0], BlockState::new("minecraft:diamond_ore")),
        ([100, 52, 0], stone.clone()),
        ([97, 49, -2], stone.clone()),
    ] {
        assert!(world.set_block(&view, pos, state)?);
    }
    assert!(world.drops(center, 0).items.is_empty());
    let check = || -> io::Result<_> {
        let ready = world.prepare_end_spawn()?.expect("End platform reentry");
        for z in -2..=2 {
            for x in 98..=102 {
                assert_eq!(view.block([x, 48, z]), Some(obsidian.clone()));
                for y in 49..=51 {
                    assert_eq!(
                        view.block([x, y, z]),
                        Some(BlockState::new("minecraft:air"))
                    );
                }
            }
        }
        assert_eq!(view.block([100, 52, 0]), Some(stone.clone()));
        assert_eq!(view.block([97, 49, -2]), Some(stone.clone()));
        let drops = world.drops(center, 0);
        let mut items: Vec<_> = drops
            .items
            .values()
            .map(|drop| {
                let stack = drop.item().unwrap();
                assert_eq!(stack.count, 1);
                stack.id.as_str()
            })
            .collect();
        items.sort_unstable();
        assert_eq!(
            items,
            [
                "minecraft:cobblestone",
                "minecraft:diamond",
                "minecraft:obsidian"
            ]
        );
        let points: i32 = drops
            .orbs
            .values()
            .map(|orb| orb.value() * orb.count())
            .sum();
        assert!((3..=7).contains(&points));
        drop(ready);
        Ok(points)
    };
    assert_eq!(check()?, check()?);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
