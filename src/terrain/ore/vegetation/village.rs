//! FeaturePoolElement.place calls a PlacedFeature at the selected jigsaw
//! position with the structure's stream. Features can cross the clipping
//! chunk while ordinary village templates cannot.
use super::*;
use crate::registry::RegistrySnapshot;
type Pos = [i32; 3];

impl Grid<'_, '_> {
    pub(in crate::terrain) fn village_block(&mut self, pos: Pos, id: u32) -> u32 {
        self.village_block_with_data(pos, id, &mut None)
    }

    pub(in crate::terrain) fn village_block_with_data(
        &mut self, pos: Pos, id: u32, data: &mut Option<crate::nbt::Compound>,
    ) -> u32 {
        let state = self.write_structure_block(pos, id, data);
        if let Some((i, j)) = self.index(pos) {
            self.chunks[i].clear_update(j);
        }
        state
    }

    pub(in crate::terrain) fn village_spawn(&mut self, entity: &mut crate::nbt::Compound) -> bool {
        let Some(mut scope) = self.structure_placement.take() else {
            return true;
        };
        let allowed = scope.entity(|pos| self.state_id(pos), entity);
        self.apply_structure_edits(scope.take_block_edits());
        self.structure_placement = Some(scope);
        allowed
    }

    pub(in crate::terrain) fn village_feature(
        &mut self,
        registry: &RegistrySnapshot,
        name: &str,
        random: &mut Random,
        origin: Pos,
    ) -> io::Result<Vec<(Pos, u32)>> {
        self.village_writes = Some(Vec::new());
        let placement = self.place_village_feature(registry, name, random, origin);
        let writes = self.village_writes.take().unwrap();
        placement?;
        Ok(writes)
    }

    fn place_village_feature(
        &mut self,
        registry: &RegistrySnapshot,
        name: &str,
        random: &mut Random,
        origin: Pos,
    ) -> io::Result<()> {
        let decorator = self.decorator;
        match name {
            "minecraft:oak" | "minecraft:acacia" | "minecraft:spruce" | "minecraft:pine" => {
                let tree = decorator
                    .features
                    .iter()
                    .find_map(|placed| match &placed.kind {
                        Feature::Tree(tree) => Some(tree),
                        _ => None,
                    })
                    .ok_or_else(|| invalid("missing village tree state table"))?;
                tree.village_tree(self, registry, random, name, origin)?;
            }
            "minecraft:flower_plain"
            | "minecraft:patch_taiga_grass"
            | "minecraft:patch_berry_bush" => {
                let patch = decorator
                    .features
                    .iter()
                    .find_map(|placed| match &placed.kind {
                        Feature::Patch(patch) if patch.village == Some(name) => Some(patch),
                        _ => None,
                    })
                    .ok_or_else(|| invalid(format!("missing village provider for {name}")))?;
                patch.place(self, random, origin);
            }
            "minecraft:patch_cactus" => {
                let cactus = decorator
                    .features
                    .iter()
                    .find_map(|placed| match &placed.kind {
                        Feature::Stalk(stalk) if stalk.is_cactus_patch() => Some(stalk),
                        _ => None,
                    })
                    .ok_or_else(|| invalid("missing village cactus column"))?;
                cactus.place(self, random, origin);
            }
            _ => self.village_pile(registry, name, random, origin)?,
        }
        Ok(())
    }

    fn village_pile(
        &mut self,
        registry: &RegistrySnapshot,
        name: &str,
        random: &mut Random,
        [x, y, z]: Pos,
    ) -> io::Result<()> {
        // BlockPileFeature uses betweenClosed (X first, then Y, then Z).
        // Only a missed radius test draws the sparse outer chance.
        if y < self.decorator.min_y + 5 {
            return Ok(());
        }
        let pile = Pile::read(registry, name)?;
        let path = registry
            .id("minecraft:block", "minecraft:dirt_path")
            .ok_or_else(|| invalid("missing dirt path"))?;
        let xr = 2 + random.next_bounded(2);
        let zr = 2 + random.next_bounded(2);
        for dz in -zr..=zr {
            for h in y..=y + 1 {
                for dx in -xr..=xr {
                    let radius = random.next_float() * 10. - random.next_float() * 6.;
                    if (dx * dx + dz * dz) as f32 > radius
                        && f64::from(random.next_float()) >= 0.031
                    {
                        continue;
                    }
                    let pos = [x + dx, h, z + dz];
                    if !self.air(pos) {
                        continue;
                    }
                    let below = self.state([x + dx, h - 1, z + dz]);
                    let supports = if below.block == path {
                        random.next_boolean()
                    } else {
                        below.plant.sturdy
                    };
                    if supports {
                        self.set(pos, pile.sample(random));
                    }
                }
            }
        }
        Ok(())
    }
}

enum Pile {
    Fixed(u32),
    Hay([u32; 3]),
    Weighted {
        first: u32,
        second: u32,
        weight: i32,
        total: i32,
    },
}
impl Pile {
    fn read(registry: &RegistrySnapshot, name: &str) -> io::Result<Self> {
        let state = |name| {
            registry
                .default_block_state(name)
                .ok_or_else(|| invalid("missing village pile state"))
        };
        Ok(match name {
            "minecraft:pile_melon" => Self::Fixed(state("minecraft:melon")?),
            "minecraft:pile_snow" => Self::Fixed(state("minecraft:snow")?),
            "minecraft:pile_hay" => {
                let axis = |axis| {
                    registry
                        .block_state_id("minecraft:hay_block", &[("axis", axis)])
                        .ok_or_else(|| invalid("missing rotated hay"))
                };
                Self::Hay([axis("y")?, axis("z")?, axis("x")?])
            }
            "minecraft:pile_ice" => Self::Weighted {
                first: state("minecraft:blue_ice")?,
                second: state("minecraft:packed_ice")?,
                weight: 1,
                total: 6,
            },
            "minecraft:pile_pumpkin" => Self::Weighted {
                first: state("minecraft:pumpkin")?,
                second: state("minecraft:jack_o_lantern")?,
                weight: 19,
                total: 20,
            },
            _ => return Err(invalid(format!("unsupported village feature {name}"))),
        })
    }

    fn sample(&self, random: &mut Random) -> u32 {
        match *self {
            Self::Fixed(id) => id,
            // RotatedBlockProvider samples one of six directions.
            Self::Hay(axes) => axes[random.next_bounded(6) as usize / 2],
            Self::Weighted {
                first,
                second,
                weight,
                total,
            } => {
                if random.next_bounded(total) < weight {
                    first
                } else {
                    second
                }
            }
        }
    }
}
