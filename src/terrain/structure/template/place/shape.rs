//! StructureTemplate.updateShapeAtEdge and the subsequent shape pass for
//! connecting blocks in templates and fossil neighbors. The first pass
//! visits exposed faces along Z, Y, then X. A later chunk may update a
//! facing stair or fence on the other side of a shared edge.
use super::*;

const NAMES: [&str; 4] = ["north", "east", "south", "west"];
const OFFSETS: [Pos; 6] = [
    [0, 0, -1],
    [1, 0, 0],
    [0, 0, 1],
    [-1, 0, 0],
    [0, -1, 0],
    [0, 1, 0],
];
const OPPOSITE: [usize; 6] = [2, 3, 0, 1, 5, 4];
const SUPPORT: [u8; 6] = [3, 4, 2, 5, 1, 0];

fn neighbor(p: Pos, d: usize) -> Pos {
    let [x, y, z] = OFFSETS[d];
    [p[0] + x, p[1] + y, p[2] + z]
}
fn property<'a>(s: &'a BlockState, name: &str) -> Option<&'a str> {
    s.pairs().find(|&(k, _)| k == name).map(|(_, v)| v)
}
fn facing(state: &BlockState) -> io::Result<usize> {
    NAMES
        .iter()
        .position(|&n| Some(n) == property(state, "facing"))
        .ok_or_else(|| invalid("missing template facing"))
}

impl World<'_> {
    fn stair(&self, p: Pos, s: &BlockState) -> io::Result<&'static str> {
        let f = facing(s)?;
        let same_half = |s2: &BlockState| {
            s2.name.ends_with("_stairs") && property(s2, "half") == property(s, "half")
        };
        for (d, outer) in [(f, true), (OPPOSITE[f], false)] {
            let other = self.state(neighbor(p, d))?;
            if !same_half(other) {
                continue;
            }
            let facing_other = facing(other)?;
            if f % 2 == facing_other % 2 {
                continue;
            }
            let side = if outer {
                OPPOSITE[facing_other]
            } else {
                facing_other
            };
            let blocker = self.state(neighbor(p, side))?;
            if same_half(blocker) && facing(blocker)? == f {
                continue;
            }
            let left = facing_other == (f + 3) % 4;
            return Ok(match (outer, left) {
                (true, true) => "outer_left",
                (true, false) => "outer_right",
                (false, true) => "inner_left",
                (false, false) => "inner_right",
            });
        }
        Ok("straight")
    }

    fn wall_connection(&self, p: Pos, d: usize) -> io::Result<bool> {
        let q = neighbor(p, d);
        let state = self.state(q)?;
        let name = state.name.as_str();
        if name.ends_with("_wall")
            || name.ends_with("_bars")
            || name.ends_with("_pane")
            || name.ends_with("_fence_gate")
                && crate::redstone::gate::connects(state, usize::from(SUPPORT[d]))
        {
            return Ok(true);
        }
        if name.ends_with("_leaves")
            || name.ends_with("shulker_box")
            || matches!(
                name,
                "minecraft:barrier"
                    | "minecraft:carved_pumpkin"
                    | "minecraft:jack_o_lantern"
                    | "minecraft:melon"
                    | "minecraft:pumpkin"
            )
        {
            return Ok(false);
        }
        Ok(self.meta(q)?.sturdy_faces & (1 << SUPPORT[d]) != 0)
    }

    // A fossil presents a sturdy bone face to each adjacent wall. A portal
    // can instead place open sides, stairs or iron bars next to its walls.
    fn wall(&mut self, p: Pos, d: usize, connected: bool, state: &BlockState) -> io::Result<()> {
        if d == 4 {
            return Ok(());
        }
        let above = neighbor(p, 5);
        let top = self.state(above)?;
        let meta = self.meta(above)?;
        let tests = [[7, 0, 9, 9], [7, 7, 16, 9], [7, 7, 9, 16], [0, 7, 9, 9]];
        let sides = std::array::from_fn::<_, 4, _>(|i| {
            let absent = if d == i {
                !connected
            } else {
                property(state, NAMES[i]) == Some("none")
            };
            if absent {
                "none"
            } else if covered(meta, tests[i]) {
                "tall"
            } else {
                "low"
            }
        });
        let [n, e, s, w] = sides.map(|v| v != "none");
        let corner = !(n || e || s || w) || n != s || e != w;
        let tall = (sides[0] == "tall" && sides[2] == "tall")
            || (sides[1] == "tall" && sides[3] == "tall");
        let post = corner
            || (top.name.ends_with("_wall") && property(top, "up") == Some("true"))
            || !tall
                && (covered(meta, [7, 7, 9, 9])
                    || self
                        .registry
                        .tag_ids("minecraft:block", "minecraft:wall_post_override")?
                        .is_some_and(|ids| {
                            self.registry
                                .id("minecraft:block", &top.name)
                                .is_some_and(|n| ids.contains(&n))
                        }));
        let pairs = state
            .pairs()
            .map(|(key, v)| {
                let value = if key == "up" {
                    if post { "true" } else { "false" }
                } else if let Some(i) = NAMES.iter().position(|&k| k == key) {
                    sides[i]
                } else {
                    v
                };
                (key, value)
            })
            .collect::<Vec<_>>();
        let next = self
            .registry
            .block_state_id(&state.name, &pairs)
            .ok_or_else(|| invalid("invalid template wall"))?;
        if next != self.get(p)? {
            self.set(p, next);
        }
        Ok(())
    }

    fn update(&mut self, p: Pos, d: usize, beside_bone: bool) -> io::Result<()> {
        let id = self.get(p)?;
        let name = self.registry.block_state(id).unwrap().name.as_str();
        let delay = match name {
            "minecraft:sand"
            | "minecraft:gravel"
            | "minecraft:suspicious_gravel"
            | "minecraft:suspicious_sand" => 2,
            "minecraft:water"
                if d == 4
                    && self.fluid(p)? == Some("minecraft:water")
                    && matches!(
                        self.state(neighbor(p, d))?.name.as_str(),
                        "minecraft:magma_block" | "minecraft:soul_sand"
                    ) =>
            {
                20
            }
            _ => 0,
        };
        if delay > 0 && self.scheduled_blocks.insert((p, id)) {
            self.block_ticks.push(crate::terrain::GeneratedBlockTick {
                pos: p,
                id: name.to_owned(),
                delay,
                priority: 0,
            });
        }
        let registry = self.registry;
        let s = registry.block_state(id).unwrap();
        let name = s.name.as_str();
        // LiquidBlock schedules its own fluid type if either contacting
        // state is a source. A flowing state is distinct in ProtoChunkTicks.
        if matches!(name, "minecraft:water" | "minecraft:lava") {
            if let Some(kind) = self.fluid(p)?.and_then(FluidKind::from_name)
                && (kind.source()
                    || self
                        .fluid(neighbor(p, d))?
                        .and_then(FluidKind::from_name)
                        .is_some_and(FluidKind::source))
            {
                self.liquid_tick(p, id, kind);
            }
        } else if property(s, "waterlogged") == Some("true")
            || self.fluid(p)? == Some("minecraft:water")
        {
            self.water_tick(p);
        }
        // A neighboring piece can still be absent at a chunk edge when
        // this pass runs. Ladders need a sturdy face, banners a solid block.
        let wall_support = name.ends_with("_wall_banner") || name.ends_with("_wall_sign");
        if d < 4
            && (name == "minecraft:ladder" || name.ends_with("wall_torch") || wall_support)
            && d == OPPOSITE[facing(s)?]
        {
            let support = neighbor(p, d);
            let holds = if wall_support {
                if let Some(solid) = self.city_solid {
                    solid[self.get(support)? as usize]
                } else {
                    self.meta(support)?.legacy_solid
                }
            } else {
                self.meta(support)?.sturdy_faces & (1 << SUPPORT[d]) != 0
            };
            if !holds {
                self.set(p, self.air);
            }
            return Ok(());
        }
        if d == 4 {
            let holds =
                if name.ends_with("_sign") && !wall_support && !name.ends_with("_hanging_sign")
                    || name.ends_with("_banner") && !wall_support
                {
                    self.meta(neighbor(p, d))?.legacy_solid
                } else if matches!(
                    name,
                    "minecraft:torch"
                        | "minecraft:redstone_torch"
                        | "minecraft:soul_torch"
                        | "minecraft:copper_torch"
                ) {
                    self.meta(neighbor(p, d))?.center_support_faces & 2 != 0
                } else if name.ends_with("_carpet") && name != "minecraft:pale_moss_carpet" {
                    !self.meta(neighbor(p, d))?.is_air
                } else {
                    true
                };
            if !holds {
                self.set(p, self.air);
                return Ok(());
            }
        }
        if name.ends_with("_wall") {
            let connected = d < 4 && (beside_bone || self.wall_connection(p, d)?);
            return self.wall(p, d, connected, s);
        }
        if d < 4 && crate::redstone::fence::supports(name) {
            let next = crate::redstone::fence::update(
                registry,
                id,
                usize::from(SUPPORT[d] ^ 1),
                self.get(neighbor(p, d))?,
            )
            .ok_or_else(|| invalid("invalid template fence"))?;
            if next != id {
                self.set(p, next);
            }
            return Ok(());
        }
        let (base, key, value) = if name.ends_with("_stairs") && d < 4 {
            (s, "shape", self.stair(p, s)?)
        } else if d < 4
            && name.ends_with("_fence_gate")
            && crate::redstone::gate::connects(s, usize::from(SUPPORT[d] ^ 1))
        {
            let wall = self.state(neighbor(p, d))?.name.ends_with("_wall")
                || self
                    .state(neighbor(p, OPPOSITE[d]))?
                    .name
                    .ends_with("_wall");
            (s, "in_wall", if wall { "true" } else { "false" })
        } else if name.ends_with("_door") && d >= 4 {
            let lower = property(s, "half") == Some("lower");
            let q = neighbor(p, d);
            if lower != (d == 5) {
                if lower && self.meta(q)?.sturdy_faces & 2 == 0 {
                    self.set(p, self.air);
                }
                return Ok(());
            }
            let other = self.state(q)?;
            if !other.name.ends_with("_door") || property(s, "half") == property(other, "half") {
                self.set(p, self.air);
                return Ok(());
            }
            (other, "half", if lower { "lower" } else { "upper" })
        } else {
            return Ok(());
        };
        if std::ptr::eq(base, s) && property(s, key) == Some(value) {
            return Ok(());
        }
        let pairs = base
            .pairs()
            .map(|(k, v)| (k, if k == key { value } else { v }))
            .collect::<Vec<_>>();
        let next = registry
            .block_state_id(&base.name, &pairs)
            .ok_or_else(|| invalid("invalid template shape"))?;
        self.set(p, next);
        Ok(())
    }

    pub(super) fn finish(&mut self, placed: &[Pos], bones: bool) -> io::Result<()> {
        let occupied: HashSet<_> = placed.iter().copied().collect();
        let mut order = placed.to_vec();
        for (axes, negative) in [([0, 1, 2], 0), ([2, 0, 1], 4), ([1, 2, 0], 3)] {
            order.sort_unstable_by_key(|p| axes.map(|i| p[i]));
            for &p in &order {
                for d in [negative, OPPOSITE[negative]] {
                    let q = neighbor(p, d);
                    if occupied.contains(&q) {
                        continue;
                    }
                    self.update(p, d, false)?;
                    self.update(q, OPPOSITE[d], bones)?;
                }
            }
        }
        for &p in placed {
            for d in [3, 1, 0, 2, 4, 5] {
                self.update(p, d, false)?;
            }
        }
        Ok(())
    }
}

// Test a rectangle in sixteenths against the union of the bottom faces.
// Splitting at box edges also handles a stair built from multiple boxes.
fn covered(meta: &BlockMetadata, region: [i32; 4]) -> bool {
    if meta.full_collision {
        return true;
    }
    let [x0, z0, x1, z1] = region.map(|n| f64::from(n) / 16.0);
    let boxes = meta
        .collision
        .iter()
        .filter(|b| b.min[1] <= 0.0 && b.max[1] > 0.0);
    let mut x = x0;
    while x < x1 {
        let mut right = x1;
        let mut z = z0;
        while z < z1 {
            let Some(b) = boxes
                .clone()
                .find(|b| b.min[0] <= x && b.max[0] > x && b.min[2] <= z && b.max[2] > z)
            else {
                return false;
            };
            right = right.min(b.max[0]);
            z = b.max[2];
        }
        x = right;
    }
    true
}
