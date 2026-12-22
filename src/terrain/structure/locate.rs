//! Read-only lookup of starts the mounted generator actually supports.
//! No placement, chunk tickets or references are created by /locate.
use super::{Placement, StructurePlan, StructureSet, TempleKind};
use crate::region::ChunkPos;
use crate::terrain::TerrainSampler;
use std::io;

impl StructurePlan<'_> {
    pub(crate) fn locate_spread(
        &self,
        terrain: &TerrainSampler,
        targets: &[&'static str],
        origin: [i32; 3],
        huts: bool,
        rings: std::ops::RangeInclusive<i32>,
        mut saved: impl FnMut(ChunkPos, &[&'static str]) -> io::Result<Option<Option<&'static str>>>,
        mut predicted: impl FnMut(&'static str, ChunkPos) -> bool,
        mut include: impl FnMut(&'static str, ChunkPos, i32) -> bool,
    ) -> io::Result<Option<(&'static str, [i32; 3])>> {
        let mut scans: Vec<(&StructureSet, i32, Option<&'static str>)> = Vec::new();
        for &id in targets {
            let supported = match id {
                "minecraft:buried_treasure" => true,
                "minecraft:swamp_hut" => huts,
                "minecraft:desert_pyramid" | "minecraft:jungle_pyramid" => self.temples.is_some(),
                name if name.starts_with("minecraft:ruined_portal") => self.templates.is_some(),
                "minecraft:igloo" | "minecraft:shipwreck" | "minecraft:shipwreck_beached" => {
                    self.templates.is_some()
                }
                "minecraft:ocean_ruin_warm" | "minecraft:ocean_ruin_cold" => self.ruins.is_some(),
                "minecraft:monument" => self.monument_biomes.is_some(),
                "minecraft:mansion" => self.mansions.is_some(),
                "minecraft:mineshaft" | "minecraft:mineshaft_mesa" => self.mineshafts.is_some(),
                "minecraft:nether_fossil" => self.fossils.is_some(),
                "minecraft:end_city" => self.cities.is_some(),
                "minecraft:fortress" => self.fortresses.is_some(),
                "minecraft:trial_chambers" => self.trial_chambers.is_some(),
                "minecraft:ancient_city" => self.ancient_cities.is_some(),
                "minecraft:trail_ruins" => self.trail_ruins.is_some(),
                "minecraft:pillager_outpost" => self.outposts.is_some(),
                id if id.starts_with("minecraft:village_") => self.villages.is_some(),
                id if id.starts_with("minecraft:abandoned_camp_") => self.camps.is_some(),
                "minecraft:bastion_remnant" => self.bastions.is_some(),
                _ => false,
            };
            let Some(set) = self
                .sets()
                .iter()
                .find(|set| set.entries.iter().any(|entry| entry.name == id))
            else {
                continue;
            };
            let Placement::Spread(spread) = &set.placement else {
                continue;
            };
            // Both shipwreck variants and both ocean ruin variants share
            // their respective set. Their start check chooses the variant.
            if let Some((_, _, prediction)) = scans
                .iter_mut()
                .find(|(other, _, _)| other.name == set.name)
            {
                if supported && prediction.is_none() {
                    *prediction = Some(id);
                }
            } else {
                scans.push((set, spread.spacing, supported.then_some(id)));
            }
        }

        // Canvas's optional shortcut starts at the *outer* ring. Paper walks
        // the perimeter in x-major order, stopping after one hit per set.
        for radius in rings {
            let mut nearest = None;
            let mut best = f64::INFINITY;
            for &(set, spacing, id) in &scans {
                let names: Vec<_> = targets
                    .iter()
                    .copied()
                    .filter(|id| set.entries.iter().any(|entry| entry.name == *id))
                    .collect();
                'scan: for dx in -radius..=radius {
                    let step = if dx.abs() == radius {
                        1
                    } else {
                        (radius * 2) as usize
                    };
                    for dz in (-radius..=radius).step_by(step) {
                        let source = ChunkPos::new(
                            (origin[0] >> 4) + spacing * dx,
                            (origin[2] >> 4) + spacing * dz,
                        );
                        let Some(chunk) = self.potential_chunk(&set.name, source) else {
                            continue;
                        };
                        if chunk.x.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
                            || chunk.z.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
                        {
                            continue;
                        }
                        let actual = match saved(chunk, &names)? {
                            Some(start) => start,
                            None => match id {
                                Some(id) => self
                                    .located_start(terrain, id, chunk)?
                                    .filter(|name| predicted(name, chunk)),
                                None => None,
                            },
                        };
                        let Some(actual) = actual else {
                            continue;
                        };
                        if !targets.contains(&actual) || !include(actual, chunk, radius) {
                            continue;
                        }
                        let pos = set.locate_pos(chunk);
                        let distance: f64 = pos
                            .iter()
                            .zip(origin)
                            .map(|(&p, o)| (f64::from(p) - f64::from(o)).powi(2))
                            .sum();
                        if distance < best {
                            best = distance;
                            nearest = Some((actual, pos));
                        }
                        break 'scan;
                    }
                }
            }
            if nearest.is_some() {
                return Ok(nearest);
            }
        }
        Ok(None)
    }

    fn located_start(
        &self,
        terrain: &TerrainSampler,
        id: &'static str,
        chunk: ChunkPos,
    ) -> io::Result<Option<&'static str>> {
        Ok(match id {
            "minecraft:buried_treasure" => self.buried_treasure_start(terrain, chunk)?.map(|_| id),
            "minecraft:swamp_hut" => self.swamp_hut_start(terrain, chunk)?.map(|_| id),
            "minecraft:jungle_pyramid" => self
                .temple_start(terrain, chunk, TempleKind::Jungle)?
                .map(|_| id),
            "minecraft:desert_pyramid" => self
                .temple_start(terrain, chunk, TempleKind::Desert)?
                .map(|_| id),
            "minecraft:igloo" => self.igloo_start(terrain, chunk)?.map(|_| id),
            name if name.starts_with("minecraft:ruined_portal") => self
                .ruined_portal_start(terrain, chunk)?
                .map(|start| start.kind.name()),
            "minecraft:shipwreck" | "minecraft:shipwreck_beached" => self
                .shipwreck_start(terrain, chunk)?
                .map(|start| start.kind().name()),
            "minecraft:monument" => self.monument_site(terrain, chunk)?.map(|_| id),
            "minecraft:mansion" => self.mansion_site(terrain, chunk)?.map(|_| id),
            "minecraft:mineshaft" | "minecraft:mineshaft_mesa" => {
                self.mineshaft(terrain, chunk)?.map(|start| start.name())
            }
            "minecraft:ocean_ruin_cold" | "minecraft:ocean_ruin_warm" => self
                .ocean_ruin_start(terrain, chunk)?
                .map(|start| start.kind().name()),
            "minecraft:nether_fossil" => self.nether_fossil_start(terrain, chunk)?.map(|_| id),
            "minecraft:end_city" => self.end_city_start(terrain, chunk)?.map(|_| id),
            "minecraft:fortress" => self.fortress_start(terrain, chunk)?.map(|_| id),
            "minecraft:trial_chambers" => self.trial_chamber_start(terrain, chunk)?.map(|_| id),
            "minecraft:ancient_city" => self.ancient_city_start(terrain, chunk)?.map(|_| id),
            "minecraft:trail_ruins" => self.trail_ruins_start(terrain, chunk)?.map(|_| id),
            "minecraft:pillager_outpost" => self.outpost_start(terrain, chunk)?.map(|_| id),
            name if name.starts_with("minecraft:village_") => {
                self.village_start(terrain, chunk)?.map(|s| s.kind.name())
            }
            name if name.starts_with("minecraft:abandoned_camp_") => {
                self.camp_start(terrain, chunk)?.map(|s| s.kind.name())
            }
            "minecraft:bastion_remnant" => self.bastion_start(terrain, chunk)?.map(|_| id),
            _ => None,
        })
    }
}
