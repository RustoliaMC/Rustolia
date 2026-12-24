//! StructurePiece local placement and StrongholdPieces.SmoothStoneSelector.
use super::*;

const CARDINAL: [&str; 4] = ["north", "east", "south", "west"];

fn orient(value: &str, face: usize) -> &str {
    let Some(mut i) = CARDINAL.iter().position(|v| *v == value) else {
        return value;
    };
    // Orientation.SOUTH and WEST apply LEFT_RIGHT before the rotation.
    if face < 2 && i % 2 == 0 {
        i ^= 2;
    }
    CARDINAL[(i + (face & 1)) % 4]
}

impl Builder<'_> {
    fn inside(&self, [x, y, z]: Pos) -> bool {
        x >> 4 == self.chunk.x && z >> 4 == self.chunk.z && (-63..320).contains(&y)
    }

    fn get(&self, p: Pos) -> u32 {
        self.surface
            .blocks
            .get(&p)
            .copied()
            .unwrap_or_else(|| (self.read)(p))
    }

    fn id(&self, short: &str, props: &[(&str, &str)], face: usize) -> io::Result<u32> {
        let name = format!("minecraft:{short}");
        let default = self
            .registry
            .default_block_state(&name)
            .ok_or_else(|| invalid(format!("missing stronghold state {short}")))?;
        let state = self.registry.block_state(default).unwrap();
        if state.properties.is_empty() && props.is_empty() {
            return Ok(default);
        }
        let mut properties = Vec::with_capacity(state.properties.len());
        for (k, base) in state.pairs() {
            let mut v = props
                .iter()
                .find(|(key, _)| *key == k)
                .map_or(base, |(_, value)| *value);
            if k == "facing" {
                v = orient(v, face);
            }
            if k == "hinge" && face < 2 {
                v = if v == "left" { "right" } else { "left" };
            }
            // Iron bars and fences rotate their four connection properties.
            properties.push((orient(k, face), v));
        }
        self.registry
            .block_state_id(&name, &properties)
            .ok_or_else(|| invalid(format!("invalid {short} stronghold orientation")))
    }

    fn put(&mut self, p: Pos, id: u32, short: &str) {
        self.put_with_data(p, id, short, None);
    }

    fn put_with_data(&mut self, p: Pos, id: u32, short: &str, mut data: Option<Compound>) {
        let id = if let Some(mut scope) = self.surface.placement.take() {
            let transformed = scope.block_with_data(|pos| self.get(pos), p, id, &mut data);
            for edit in scope.take_block_edits() {
                if self.inside(edit.pos) {
                    self.write(edit.pos, edit.state, edit.data);
                }
            }
            self.surface.placement = Some(scope);
            self.registry
                .block_state(transformed)
                .map_or(id, |_| transformed)
        } else {
            id
        };
        self.write(p, id, data);
        if matches!(
            short,
            "torch" | "wall_torch" | "oak_fence" | "ladder" | "iron_bars"
        ) {
            self.surface.posts.push(p);
        }
        if matches!(short, "water" | "lava") {
            self.surface.fluids.push(SpringTick::immediate(p, id));
        }
    }

    pub(super) fn write(&mut self, p: Pos, id: u32, data: Option<Compound>) {
        let Some(state) = self.registry.block_state(id) else { return };
        self.surface.blocks.insert(p, id);
        self.surface.entities.remove(&p);
        if let Some(data) = data
            && self.registry.block_metadata(id).is_some_and(|meta| meta.has_block_entity)
        {
            self.surface.entities.insert(p, TemplateBlockEntity {
                pos: p, block: state.name.clone(), data,
            });
        }
    }

    pub(super) fn state(
        &mut self,
        pos: Pos,
        short: &str,
        props: &[(&str, &str)],
    ) -> io::Result<()> {
        let p = self.piece.world(pos);
        if self.inside(p) {
            let id = self.id(short, props, self.piece.face)?;
            self.put(p, id, short);
        }
        Ok(())
    }
    pub(super) fn block(&mut self, pos: Pos, short: &str) -> io::Result<()> {
        self.state(pos, short, &[])
    }
    pub(super) fn fill(&mut self, lo: Pos, hi: Pos, short: &str) -> io::Result<()> {
        let id = self.id(short, &[], self.piece.face)?;
        for y in lo[1]..=hi[1] {
            for x in lo[0]..=hi[0] {
                for z in lo[2]..=hi[2] {
                    let p = self.piece.world([x, y, z]);
                    if self.inside(p) {
                        self.put(p, id, short);
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn stone(&mut self, lo: Pos, hi: Pos, skip_air: bool) -> io::Result<()> {
        let palette = [
            "cracked_stone_bricks",
            "mossy_stone_bricks",
            "infested_stone_bricks",
            "stone_bricks",
            "cave_air",
        ];
        let [a, b, c, d, e] = palette.map(|s| self.id(s, &[], 2));
        let ids = [a?, b?, c?, d?, e?];
        for y in lo[1]..=hi[1] {
            for x in lo[0]..=hi[0] {
                for z in lo[2]..=hi[2] {
                    let local = [x, y, z];
                    let p = self.piece.world(local);
                    let inside = self.inside(p);
                    // getBlock outside the current chunk returns air. With
                    // skipAir=false, off-chunk edges still advance the RNG.
                    if skip_air
                        && (!inside
                            || self
                                .registry
                                .block_metadata(self.get(p))
                                .is_none_or(|m| m.is_air))
                    {
                        continue;
                    }
                    let i = if (0..3).any(|axis| local[axis] == lo[axis] || local[axis] == hi[axis])
                    {
                        let v = self.rng.next_float();
                        if v < 0.2 {
                            0
                        } else if v < 0.5 {
                            1
                        } else if v < 0.55 {
                            2
                        } else {
                            3
                        }
                    } else {
                        4
                    };
                    if inside {
                        self.put(p, ids[i], palette[i]);
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn door(&mut self, door: Door, [x, y, z]: Pos) -> io::Result<()> {
        match door {
            Door::Opening => self.fill([x, y, z], [x + 2, y + 2, z], "cave_air"),
            Door::Grates => {
                self.fill([x + 1, y, z], [x + 1, y + 1, z], "cave_air")?;
                for h in y..=y + 1 {
                    self.state([x, h, z], "iron_bars", &[("west", "true")])?;
                    self.state([x + 2, h, z], "iron_bars", &[("east", "true")])?;
                }
                for at in x..=x + 2 {
                    self.state(
                        [at, y + 2, z],
                        "iron_bars",
                        &[("east", "true"), ("west", "true")],
                    )?;
                }
                Ok(())
            }
            Door::Wood | Door::Iron => {
                for at in [x, x + 2] {
                    self.fill([at, y, z], [at, y + 2, z], "stone_bricks")?;
                }
                self.block([x + 1, y + 2, z], "stone_bricks")?;
                let kind = if door == Door::Iron {
                    "iron_door"
                } else {
                    "oak_door"
                };
                self.block([x + 1, y, z], kind)?;
                self.state([x + 1, y + 1, z], kind, &[("half", "upper")])?;
                if door == Door::Iron {
                    self.state(
                        [x + 2, y + 1, z + 1],
                        "stone_button",
                        &[("facing", "north")],
                    )?;
                    self.state(
                        [x + 2, y + 1, z - 1],
                        "stone_button",
                        &[("facing", "south")],
                    )?;
                }
                Ok(())
            }
        }
    }

    pub(super) fn chest(&mut self, at: Pos, table: &str) -> io::Result<()> {
        let pos @ [x, y, z] = self.piece.world(at);
        if !self.inside(pos)
            || self
                .registry
                .block_state(self.get(pos))
                .is_some_and(|s| s.name == "minecraft:chest")
        {
            return Ok(());
        }
        let loot_table = match table {
            "stronghold_library" => "minecraft:chests/stronghold_library",
            "stronghold_crossing" => "minecraft:chests/stronghold_crossing",
            "stronghold_corridor" => "minecraft:chests/stronghold_corridor",
            _ => return Err(invalid("unknown stronghold loot table")),
        };
        let adjacent = treasure::HORIZONTAL.map(|[dx, _, dz]| self.get([x + dx, y, z + dz]));
        let facing = CARDINAL[treasure::chest_facing(self.registry, adjacent)];
        let id = self.id("chest", &[("facing", facing)], 2)?;
        let chest = GeneratedChest {
            pos,
            loot_table,
            loot_seed: self.rng.next_long(),
        };
        self.put_with_data(pos, id, "chest", Some(chest.to_nbt()));
        Ok(())
    }

    pub(super) fn special(&mut self, local: Pos, short: &str) -> io::Result<()> {
        let pos @ [x, y, z] = self.piece.world(local);
        if !self.inside(pos) {
            return Ok(());
        }
        let data = if short == "spawner" {
            spawner_nbt(pos, "minecraft:silverfish")
        } else {
            [
                ("id", Tag::String("minecraft:end_portal".into())),
                ("x", Tag::Int(x)),
                ("y", Tag::Int(y)),
                ("z", Tag::Int(z)),
                ("components", Tag::Compound(Compound::new())),
            ]
            .into_iter()
            .collect()
        };
        self.put_with_data(pos, self.id(short, &[], self.piece.face)?, short, Some(data));
        Ok(())
    }
}
