// SPDX-License-Identifier: GPL-3.0-only
// Hanging moss adapted from Pumpkin contributors, 8fd9194, pale_moss.rs.
//! Chunk-local Pale Oak adapter for datapack configured features.
#![forbid(unsafe_code)]
use super::*;
use crate::terrain::trees::{self, TreeWorld, dark_oak};

pub(super) struct Oak {
    log: u32,
    leaves: [u32; 7],
    moss: Vec<Moss>,
}

struct Moss {
    ground: f32,
    trunk: f32,
    leaves: f32,
    floor: u32,
    carpet: u32,
    hanging: [u32; 2],
}

fn probability(d: &Value, key: &str) -> io::Result<f32> {
    d[key]
        .as_f64()
        .filter(|v| (0.0..=1.).contains(v))
        .map(|v| v as f32)
        .ok_or_else(|| invalid(format!("invalid pale moss {key}")))
}

impl Oak {
    pub(super) fn read(c: &Value, reg: &RegistrySnapshot) -> io::Result<Self> {
        let provider = |key: &str| {
            let v = &c[key];
            let v = if v["type"] == "minecraft:simple_state_provider" {
                &v["state"]
            } else {
                v
            };
            decode::<Block>(v).map(|b| b.0)
        };
        let trunk = provider("trunk_provider")?;
        let foliage = provider("foliage_provider")?;
        let t = &c["trunk_placer"];
        if trunk.name != "minecraft:pale_oak_log"
            || foliage.name != "minecraft:pale_oak_leaves"
            || t["type"] != "minecraft:dark_oak_trunk_placer"
            || t["base_height"] != 6
            || t["height_rand_a"] != 2
            || t["height_rand_b"] != 1
            || c["foliage_placer"]["type"] != "minecraft:dark_oak_foliage_placer"
        {
            return Err(invalid("unsupported tree geometry or material"));
        }
        let mut leaves = [0; 7];
        for (i, id) in leaves.iter_mut().enumerate() {
            *id = reg
                .block_state_id(
                    &foliage.name,
                    &[
                        ("distance", &(i + 1).to_string()),
                        ("persistent", "false"),
                        ("waterlogged", "false"),
                    ],
                )
                .ok_or_else(|| invalid("missing pale oak leaves"))?;
        }
        let mut moss = Vec::new();
        for d in c["decorators"]
            .as_array()
            .ok_or_else(|| invalid("missing tree decorators"))?
        {
            if d["type"] != "minecraft:pale_moss" {
                return Err(invalid("unsupported pale oak decorator"));
            }
            let tip = |v| {
                reg.block_state_id("minecraft:pale_hanging_moss", &[("tip", v)])
                    .ok_or_else(|| invalid("missing pale hanging moss"))
            };
            moss.push(Moss {
                ground: probability(d, "ground_probability")?,
                trunk: probability(d, "trunk_probability")?,
                leaves: probability(d, "leaves_probability")?,
                floor: block(reg, "minecraft:pale_moss_block")?,
                carpet: block(reg, "minecraft:pale_moss_carpet")?,
                hanging: [tip("false")?, tip("true")?],
            });
        }
        Ok(Self {
            log: state(reg, &trunk)?,
            leaves,
            moss,
        })
    }

    pub(super) fn place(
        &self,
        volume: &mut Volume<'_, '_>,
        random: &mut Random,
        p: BlockPos,
    ) -> bool {
        let mut tree = Tree { volume, oak: self };
        let [x, y, z] = p;
        if !tree.ground([x, y - 1, z]) {
            return false;
        }
        let Some((mut logs, mut leaves)) = dark_oak::grow(&mut tree, random, p) else {
            return false;
        };
        logs.sort_by_key(|p| p[1]);
        leaves.sort_by_key(|p| p[1]);
        for moss in &self.moss {
            moss.place(&mut tree, random, &logs, &leaves);
        }
        trees::distances(&mut tree, &logs, &leaves, Default::default());
        true
    }
}

struct Tree<'a, 'b, 'g> {
    volume: &'a mut Volume<'b, 'g>,
    oak: &'a Oak,
}

trait Surface {
    fn air(&self, p: BlockPos) -> bool;
    fn ground(&self, p: BlockPos) -> bool;
    fn set(&mut self, p: BlockPos, id: u32);
}

impl Surface for Tree<'_, '_, '_> {
    fn air(&self, p: BlockPos) -> bool {
        self.volume.index(p).is_some() && self.volume.block_at(p).air
    }
    fn ground(&self, p: BlockPos) -> bool {
        let name = self.volume.block_at(p).block;
        self.volume
            .in_tag("minecraft:block", "minecraft:moss_replaceable", name)
            || matches!(
                name,
                "minecraft:dirt" | "minecraft:grass_block" | "minecraft:pale_moss_block"
            )
    }
    fn set(&mut self, p: BlockPos, id: u32) {
        if let Some(i) = self.volume.index(p) {
            self.volume.states[i] = id;
        }
    }
}
impl TreeWorld for Tree<'_, '_, '_> {
    fn min_y(&self) -> i32 {
        self.volume.bounds().min_y
    }
    fn max_y(&self) -> i32 {
        self.min_y() + self.volume.bounds().height
    }
    fn clear(&self, p: BlockPos) -> bool {
        self.replaceable(p) || self.volume.block_at(p).block.ends_with("_log")
    }
    fn replaceable(&self, p: BlockPos) -> bool {
        let b = self.volume.block_at(p);
        self.volume.index(p).is_some() && (b.air || b.replaceable || b.block.ends_with("_leaves"))
    }
    fn soil(&mut self, _: BlockPos) -> bool {
        false
    }
    fn log(&mut self, p: BlockPos, _: usize) {
        self.set(p, self.oak.log);
    }
    fn leaf(&mut self, p: BlockPos) -> bool {
        if !self.replaceable(p) || self.volume.block_state(p) == self.oak.leaves[6] {
            return false;
        }
        self.set(p, self.oak.leaves[6]);
        true
    }
}
impl dark_oak::World for Tree<'_, '_, '_> {
    fn air_or_leaves(&self, p: BlockPos) -> bool {
        self.air(p) || self.volume.block_at(p).block.ends_with("_leaves")
    }
}
impl trees::LeafWorld for Tree<'_, '_, '_> {
    fn distance(&self, p: BlockPos) -> Option<u8> {
        let n = self.volume.block_state(p);
        if n == self.oak.log {
            Some(0)
        } else {
            self.oak
                .leaves
                .iter()
                .position(|id| *id == n)
                .map(|i| i as u8 + 1)
        }
    }
    fn set_distance(&mut self, p: BlockPos, value: u8) {
        self.set(p, self.oak.leaves[usize::from(value - 1)]);
    }
}

impl Moss {
    fn place(
        &self,
        w: &mut impl Surface,
        r: &mut impl RandomSource,
        logs: &[BlockPos],
        leaves: &[BlockPos],
    ) {
        let mut shuffled = logs.to_vec();
        for i in (1..shuffled.len()).rev() {
            shuffled.swap(i, r.next_bounded(i as i32 + 1) as usize);
        }
        let Some(&[x, y, z]) = shuffled.iter().min_by_key(|p| p[1]) else {
            return;
        };
        if r.next_float() < self.ground {
            let rx = 3 + r.next_bounded(3);
            let rz = 3 + r.next_bounded(3);
            let mut surface = Vec::new();
            for dx in -rx..=rx {
                for dz in -rz..=rz {
                    let edges = i32::from(dx.abs() == rx) + i32::from(dz.abs() == rz);
                    if edges == 2 || (edges == 1 && r.next_float() > 0.75) {
                        continue;
                    }
                    let mut p = [x + dx, y + 1, z + dz];
                    for _ in 0..5 {
                        if !w.air(p) {
                            break;
                        }
                        p[1] -= 1;
                    }
                    for _ in 0..5 {
                        if w.air(p) {
                            break;
                        }
                        p[1] += 1;
                    }
                    let floor = [p[0], p[1] - 1, p[2]];
                    if w.air(p) && w.ground(floor) {
                        w.set(floor, self.floor);
                        surface.push(p);
                    }
                }
            }
            for p in surface {
                if r.next_float() < 0.3 && r.next_bounded(60) < 25 {
                    w.set(p, self.carpet);
                }
            }
        }
        for (points, chance) in [(logs, self.trunk), (leaves, self.leaves)] {
            for &[x, y, z] in points {
                let mut p = [x, y - 1, z];
                if r.next_float() >= chance || !w.air(p) {
                    continue;
                }
                while w.air([x, p[1] - 1, z]) && r.next_float() >= 0.5 {
                    w.set(p, self.hanging[0]);
                    p[1] -= 1;
                }
                w.set(p, self.hanging[1]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default, Debug, PartialEq)]
    struct Plot(BTreeMap<BlockPos, u32>);
    impl Surface for Plot {
        fn air(&self, p: BlockPos) -> bool {
            p[1] > 0 && !self.0.contains_key(&p)
        }
        fn ground(&self, p: BlockPos) -> bool {
            p[1] == 0
        }
        fn set(&mut self, p: BlockPos, id: u32) {
            assert!(p[1] >= 0);
            self.0.insert(p, id);
        }
    }
    fn decorate(seed: i64, ground: f32, trunk: f32, leaves: f32) -> Plot {
        let mut plot = Plot::default();
        let mut rng = Random::new(XoroshiroRandomSource::new(seed));
        Moss {
            ground,
            trunk,
            leaves,
            floor: 1,
            carpet: 2,
            hanging: [3, 4],
        }
        .place(&mut plot, &mut rng, &[[0, 1, 0], [1, 9, 0]], &[[2, 9, 0]]);
        plot
    }
    #[test]
    fn seeded_floor_patch_and_carpet() {
        let a = decorate(5023, 1., 0., 0.);
        assert_eq!(a, decorate(5023, 1., 0., 0.));
        assert_ne!(a, decorate(5024, 1., 0., 0.));
        assert!(a.0.values().filter(|&&n| n == 1).count() >= 25);
        assert!(a.0.values().any(|&n| n == 2));
        for (&[x, y, z], &n) in &a.0 {
            if n == 2 {
                assert_eq!(y, 1);
                assert_eq!(a.0[&[x, 0, z]], 1);
            }
        }
        assert_eq!(decorate(1, 0., 0., 0.), Plot::default());
    }
    #[test]
    fn independent_hangers_end_in_one_tip() {
        for x in [1, 2] {
            let mut long = false;
            for seed in 0..32 {
                let a = decorate(
                    seed,
                    0.,
                    if x == 1 { 1. } else { 0. },
                    if x == 2 { 1. } else { 0. },
                );
                let len = a.0.len() as i32;
                assert!((1..=8).contains(&len));
                long |= len > 1;
                for i in 1..=len {
                    assert_eq!(a.0[&[x, 9 - i, 0]], if i == len { 4 } else { 3 });
                }
            }
            assert!(long);
        }
    }
    #[test]
    #[ignore = "requires the Vanilla registry snapshot"]
    fn catalog_and_nested_datapack_config_resolve_tip_states() -> io::Result<()> {
        let reg = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let config = BASE
            .get(&R::Feature.key("minecraft:pale_oak").map_err(invalid)?)
            .unwrap();
        for value in [
            config.clone(),
            json!({"type":"minecraft:tree","config":config}),
        ] {
            let holder = FeatureHolder::from_json_with(&value, &crate::components::NbtValues)?;
            let Action::PaleOak(oak) = action(&holder, &reg)? else {
                panic!("missing pale oak")
            };
            assert_eq!(oak.moss.len(), 1);
            let moss = &oak.moss[0];
            assert_eq!((moss.ground, moss.trunk, moss.leaves), (0.8, 0.4, 0.15));
            for (id, tip) in moss.hanging.into_iter().zip(["false", "true"]) {
                assert_eq!(
                    Some(id),
                    reg.block_state_id("minecraft:pale_hanging_moss", &[("tip", tip)])
                );
            }
        }
        Ok(())
    }

    #[test]
    fn rejects_missing_or_invalid_probability() {
        for v in [
            json!({}),
            json!({"p":-0.1}),
            json!({"p":1.1}),
            json!({"p":"1"}),
        ] {
            assert!(probability(&v, "p").is_err());
        }
        assert_eq!(probability(&json!({"p":0.4}), "p").unwrap(), 0.4);
    }
}
