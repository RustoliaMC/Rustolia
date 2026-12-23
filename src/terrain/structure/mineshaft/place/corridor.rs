use super::*;

impl<L: Level> Builder<'_, L> {
    pub(super) fn corridor(
        &mut self,
        catalog: &Catalog,
        sections: i32,
        rails: bool,
        spiders: bool,
        can_spawn: bool,
    ) -> bool {
        let last = sections * 5 - 1;
        self.carve([0, 0, 0, 2, 1, last]);
        // generateMaybeBox draws for the whole piece even though placeBlock
        // is clipped. Its threshold comparison is inclusive.
        for x in 0..=2 {
            for z in 0..=last {
                if self.rng.next_float() <= 0.8 {
                    self.place([x, 2, z], self.palette.cave_air);
                }
            }
        }
        if spiders {
            for y in 0..=1 {
                for x in 0..=2 {
                    for z in 0..=last {
                        let at = [x, y, z];
                        if self.rng.next_float() <= 0.6 && self.interior(at) {
                            self.place(at, self.palette.web);
                        }
                    }
                }
            }
        }
        let mut placed = false;
        for section in 0..sections {
            let z = 2 + section * 5;
            self.support(z);
            for dz in [-1, 1, -2, 2] {
                let chance = if dz == 1 || dz == -1 { 0.1 } else { 0.05 };
                for x in [0, 2] {
                    let at = [x, 2, z + dz];
                    if self.interior(at) && self.rng.next_float() < chance && self.braced(at) {
                        self.place(at, self.palette.web);
                    }
                }
            }
            for at in [[2, 0, z - 1], [0, 0, z + 1]] {
                if self.rng.next_bounded(100) == 0 {
                    self.cart(at);
                }
            }
            if spiders && can_spawn && !placed {
                let at = [1, 0, z - 1 + self.rng.next_bounded(3)];
                let pos = self.piece.world(at);
                if self.inside(pos) && self.interior(at) {
                    let state = self.write(pos, self.palette.spawner, false);
                    if state == self.palette.spawner {
                        self.writes.entities.insert(
                            pos,
                            TemplateBlockEntity {
                                pos,
                                block: "minecraft:spawner".to_owned(),
                                data: crate::terrain::structure::spawner_nbt(
                                    pos,
                                    "minecraft:cave_spider",
                                ),
                            },
                        );
                    }
                    placed = true;
                }
            }
        }
        for x in 0..=2 {
            for z in 0..=last {
                self.floor([x, -1, z]);
            }
        }
        for z in [2, last - 2]
            .into_iter()
            .take(if sections > 1 { 2 } else { 1 })
        {
            for x in [0, 2] {
                let p = self.piece.world([x, -1, z]);
                if self.inside(p) && self.level.read(p) == self.palette.planks {
                    self.pillar_or_chain(catalog, p);
                }
            }
        }
        if rails {
            let rail = self.palette.rail[usize::from(self.piece.face.along_x())];
            for z in 0..=last {
                let below = self.piece.world([1, -1, z]);
                if !self.inside(below) || !self.meta(below).solid_render {
                    continue;
                }
                let pos = [1, 0, z];
                let probability = if self.interior(pos) { 0.7 } else { 0.9 };
                if self.rng.next_float() < probability {
                    self.place(pos, rail);
                }
            }
        }
        placed
    }

    fn cart(&mut self, at: Pos) {
        let p @ [x, y, z] = self.piece.world(at);
        if !self.inside(p) || !self.meta(p).is_air || self.meta([x, y - 1, z]).is_air {
            return;
        }
        let east_west = !self.rng.next_boolean() ^ self.piece.face.along_x();
        self.place(at, self.palette.rail[usize::from(east_west)]);
        let mut fields = Compound::new();
        fields.insert("id", Tag::String("minecraft:chest_minecart".into()));
        fields.insert("block", Tag::IntArray(p.to_vec()));
        fields.insert(
            "Pos",
            Tag::List(
                p.map(|n| Tag::Double((f64::from(n) + 0.5).to_bits()))
                    .to_vec(),
            ),
        );
        fields.insert("Rotation", Tag::List(vec![Tag::Float(0), Tag::Float(0)]));
        fields.insert(
            "LootTable",
            Tag::String("minecraft:chests/abandoned_mineshaft".into()),
        );
        fields.insert("LootTableSeed", Tag::Long(self.rng.next_long()));
        self.spawn(fields);
    }

    fn support(&mut self, z: i32) {
        if (0..=2).any(|x| self.air([x, 3, z])) {
            return;
        }
        let sides = if self.piece.face.along_x() { 0 } else { 2 };
        for (i, x) in [0, 2].into_iter().enumerate() {
            for y in [0, 1] {
                self.place([x, y, z], self.palette.attached[sides + i]);
            }
        }
        self.place([0, 2, z], self.palette.planks);
        self.place([2, 2, z], self.palette.planks);
        if self.rng.next_bounded(4) != 0 {
            self.place([1, 2, z], self.palette.planks);
            // The local south torch is mirrored before rotation.
            let dir = match self.piece.face {
                Face::North => 1,
                Face::South => 0,
                Face::West => 3,
                Face::East => 2,
            };
            if self.rng.next_float() < 0.05 {
                self.place([1, 2, z - 1], self.palette.torch[dir]);
            }
            if self.rng.next_float() < 0.05 {
                self.place([1, 2, z + 1], self.palette.torch[dir ^ 1]);
            }
        }
    }

    fn braced(&self, at: Pos) -> bool {
        let p = self.piece.world(at);
        (0..6)
            .filter(|&face| {
                let q = crate::redstone::offset(p, face);
                self.inside(q) && self.meta(q).sturdy_faces & (1 << (face ^ 1)) != 0
            })
            .take(2)
            .count()
            == 2
    }

    fn hangs_from(&self, catalog: &Catalog, p: Pos) -> bool {
        if self.meta(p).center_support_faces & 1 == 0 {
            return false;
        }
        let name = self.name(p);
        let Some(id) = self.registry.id("minecraft:block", name) else {
            return false;
        };
        !catalog.unstable.contains(&id)
            && !matches!(
                name,
                "minecraft:sand"
                    | "minecraft:red_sand"
                    | "minecraft:gravel"
                    | "minecraft:dragon_egg"
                    | "minecraft:suspicious_gravel"
                    | "minecraft:suspicious_sand"
                    | "minecraft:anvil"
                    | "minecraft:chipped_anvil"
                    | "minecraft:damaged_anvil"
            )
            && !name.ends_with("_concrete_powder")
    }

    // Search alternatingly. A valid floor wins ties with a ceiling, even
    // though the distance limit is different for the two searches.
    fn pillar_or_chain(&mut self, catalog: &Catalog, [x, y, z]: Pos) {
        let (mut down, mut up) = (true, true);
        let mut distance = 1;
        while down || up {
            if down {
                let p = [x, y - distance, z];
                let empty = self.replaceable(p) && self.name(p) != "minecraft:lava";
                if !empty && self.meta(p).sturdy_faces & 2 != 0 {
                    for j in p[1] + 1..y {
                        self.write([x, j, z], self.palette.log, false);
                    }
                    return;
                }
                down = distance <= 20 && empty && p[1] > -63;
            }
            if up {
                let p = [x, y + distance, z];
                let empty = self.replaceable(p);
                if !empty && self.hangs_from(catalog, p) {
                    self.write([x, y + 1, z], self.palette.fence, false);
                    for j in y + 2..p[1] {
                        self.write([x, j, z], self.palette.chain, false);
                    }
                    return;
                }
                up = distance <= 50 && empty && p[1] < 319;
            }
            distance += 1;
        }
    }
}
