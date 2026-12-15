//! Ordinary and deep dungeons share MonsterRoomFeature. The two registered
//! placements have independent feature seeds, counts and height intervals.
use super::*;
use crate::terrain::structure::{GeneratedChest, spawner_nbt, treasure};

pub(in crate::terrain::ore) struct MonsterRoom {
    protected: Vec<u32>,
    cave_air: u32,
    cobble: u32,
    mossy: u32,
    spawner: u32,
    chest_block: u32,
    chests: [u32; 4],
}

impl MonsterRoom {
    /// Pin both counts, vertical bands and seed indices to CavePlacements.
    pub(in crate::terrain::ore) fn validate(rows: &[Value], features: &[Placed]) -> io::Result<()> {
        let mut rooms = rows
            .iter()
            .zip(features)
            .filter(|(_, f)| matches!(f.kind, Feature::MonsterRoom(_)));
        for (name, index, count, low, high) in [
            ("minecraft:monster_room", 2, 10, 0, 319),
            ("minecraft:monster_room_deep", 3, 4, -58, -1),
        ] {
            let Some((row, feature)) = rooms.next() else {
                return Err(invalid("missing monster room placement"));
            };
            if row["name"] != name
                || feature.step != 3
                || feature.index != index
                || !matches!(feature.count, Count::Fixed(n) if n == count)
                || !matches!(&feature.placement, Placement::Range(h)
                    if h.low == low && h.high == high && h.plateau.is_none())
            {
                return Err(invalid("unexpected monster room placement"));
            }
        }
        if rooms.next().is_some() {
            return Err(invalid("extra monster room placement"));
        }
        Ok(())
    }

    pub(in crate::terrain::ore) fn read(
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let protected = tag(root, registry, "minecraft:features_cannot_replace")?;
        for name in ["minecraft:chest", "minecraft:spawner", "minecraft:bedrock"] {
            if !protected.contains(&block_id(registry, name)?) {
                return Err(invalid("missing protected dungeon block"));
            }
        }
        Ok(Self {
            protected,
            cave_air: state(registry, "minecraft:cave_air")?,
            cobble: state(registry, "minecraft:cobblestone")?,
            mossy: state(registry, "minecraft:mossy_cobblestone")?,
            spawner: state(registry, "minecraft:spawner")?,
            chest_block: block_id(registry, "minecraft:chest")?,
            chests: treasure::chest_states(registry)?,
        })
    }

    pub(in crate::terrain::ore) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        origin: Pos,
    ) -> bool {
        let [x, y, z] = origin;
        let rx = 3 + random.next_bounded(2);
        let rz = 3 + random.next_bounded(2);
        let edge = |dx: i32, dz: i32| dx.abs() == rx || dz.abs() == rz;
        let mut openings = 0;
        for dx in -rx..=rx {
            for dz in -rz..=rz {
                let at = |dy| [x + dx, y + dy, z + dz];
                if !grid.state(at(-1)).legacy_solid || !grid.state(at(4)).legacy_solid {
                    return false;
                }
                if edge(dx, dz) && grid.air(at(0)) && grid.air(at(1)) {
                    openings += 1;
                }
            }
        }
        if !(1..=5).contains(&openings) {
            return false;
        }
        // Work downwards. Unsupported walls become cave air even if the
        // original block was protected. Supported floor cells draw for moss
        // before the safeSetBlock replacement test.
        for dx in -rx..=rx {
            for dy in (-1..=3).rev() {
                for dz in -rz..=rz {
                    let pos = [x + dx, y + dy, z + dz];
                    let old = grid.state(pos);
                    if dy == -1 || edge(dx, dz) {
                        if !grid.state([x + dx, y + dy - 1, z + dz]).legacy_solid {
                            grid.set(pos, self.cave_air);
                        } else if old.legacy_solid && old.block != self.chest_block {
                            let mossy = dy == -1 && random.next_bounded(4) != 0;
                            if !self.protected.contains(&old.block) {
                                grid.set(pos, if mossy { self.mossy } else { self.cobble });
                            }
                        }
                    } else if !self.protected.contains(&old.block) {
                        grid.set(pos, self.cave_air);
                    }
                }
            }
        }

        for _ in 0..2 {
            for _ in 0..3 {
                let cx = x + random.next_bounded(rx * 2 - 1) - (rx - 1);
                let cz = z + random.next_bounded(rz * 2 - 1) - (rz - 1);
                let pos = [cx, y, cz];
                if !grid.air(pos) {
                    continue;
                }
                let around =
                    treasure::HORIZONTAL.map(|[dx, _, dz]| grid.state([cx + dx, y, cz + dz]));
                if around.iter().filter(|state| state.legacy_solid).count() != 1 {
                    continue;
                }
                let facing = treasure::reorient_chest(
                    around.map(|s| (s.block == self.chest_block, s.solid_render)),
                );
                grid.set(pos, self.chests[facing]);
                let chest = GeneratedChest {
                    pos,
                    loot_table: "minecraft:chests/simple_dungeon",
                    loot_seed: random.next_long(),
                };
                grid.room_entities.push(TemplateBlockEntity {
                    pos,
                    block: "minecraft:chest".into(),
                    data: chest.to_nbt(),
                });
                break;
            }
        }

        if !self.protected.contains(&grid.state(origin).block) {
            grid.set(origin, self.spawner);
        }
        // Only a real spawner at the origin consumes the mob selection draw.
        if grid.state_id(origin) == self.spawner {
            let mob = [
                "minecraft:skeleton",
                "minecraft:zombie",
                "minecraft:zombie",
                "minecraft:spider",
            ][random.next_bounded(4) as usize];
            grid.room_entities.retain(|entry| entry.pos != origin);
            grid.room_entities.push(TemplateBlockEntity {
                pos: origin,
                block: "minecraft:spawner".into(),
                data: spawner_nbt(origin, mob),
            });
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::ore::tests::{decorator, volume};

    // A room centered at the northwest corner of the source touches four
    // chunks. Make openings at both possible east wall distances so the
    // checks don't depend on which size the feature draws.
    fn place(openings: usize, gap: Option<usize>) -> (DecorationReport, Vec<CarvedVolume>) {
        let mut sample = decorator();
        for block in 3..=6 {
            sample.states.push(State {
                block,
                motion: true,
                air: false,
                water: false,
                plant: Default::default(),
                legacy_solid: true,
                solid_render: block != 5,
                motion_blocking: true,
            });
        }
        let feature = &mut sample.features[0];
        feature.placement = Placement::Fixed([0, 7, 0]);
        feature.count = Count::Fixed(1);
        feature.kind = Feature::MonsterRoom(MonsterRoom {
            protected: vec![2, 5, 6],
            cave_air: 0,
            cobble: 3,
            mossy: 4,
            chest_block: 5,
            chests: [5; 4],
            spawner: 6,
        });
        let mut volumes = vec![volume(); 9];
        for z in 0..openings {
            for x in [3, 4] {
                let (chunk, row) = if z < 3 { (4, z) } else { (1, 18 - z) };
                let floor = 16 * (16 * row + x) + 7;
                volumes[chunk].cells.states[floor..floor + 2].fill(0);
            }
        }
        let center = &mut volumes[4].cells.states;
        if let Some(y) = gap {
            center[y] = 0;
        }
        // A protected block remains in the chamber. A protected floor
        // block over a hole still follows the unconditional air branch.
        center[16 + 8] = 2;
        center[2 * 16 + 6] = 2;
        center[2 * 16 + 5] = 0;
        let mut chunks = volumes
            .iter_mut()
            .map(CarvedVolume::as_decoration_chunk)
            .collect::<Vec<_>>();
        let result = sample.run_grid(-1, -1, 3, &mut chunks, None).unwrap();
        (result, volumes)
    }

    #[test]
    fn reject_missing_floor_roof_or_wrong_opening_count_before_writes() {
        for (openings, gap) in [(0, None), (6, None), (1, Some(6)), (1, Some(11))] {
            let (report, _) = place(openings, gap);
            assert_eq!(report.stats.successful, 0);
            assert_eq!(report.stats.blocks, 0);
            assert_eq!(report.stats.random_draws, 6);
            assert!(report.room_entities.is_empty());
        }
    }

    #[test]
    fn accepted_rooms_cross_borders_and_preserve_supported_protected_blocks() {
        for openings in [1, 5] {
            let (report, volumes) = place(openings, None);
            assert_eq!(report.stats.successful, 1);
            assert!(report.stats.neighbor_blocks > 0);
            let center = &volumes[4].cells.states;
            assert_eq!(center[7], 6);
            assert_eq!(center[16 + 8], 2);
            assert_eq!(center[2 * 16 + 6], 0);
            let spawner = report.room_entities.last().unwrap();
            assert_eq!(spawner.block, "minecraft:spawner");
            assert_eq!(spawner.pos, [0, 7, 0]);
            for i in [0, 1, 3, 4] {
                assert!(volumes[i].cells.states.iter().any(|s| matches!(s, 3 | 4)));
            }
        }
    }
}
