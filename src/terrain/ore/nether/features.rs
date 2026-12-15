//! Extra Nether placements. The snapshot is checked against the supported
//! modifier chains before compiling block/tag references into numeric IDs.
use super::*;

mod basalt;
mod fungus;
mod vines;

pub(in crate::terrain::ore) const NAMES: [&str; 8] = [
    "minecraft:delta",
    "minecraft:small_basalt_columns",
    "minecraft:large_basalt_columns",
    "minecraft:basalt_pillar",
    "minecraft:warped_fungi",
    "minecraft:crimson_fungi",
    "minecraft:twisting_vines",
    "minecraft:weeping_vines",
];

pub(in crate::terrain::ore) struct Nether(Kind);

enum Kind {
    Delta(basalt::Delta),
    Columns(basalt::Columns),
    Pillar(u32),
    Fungus(fungus::Fungus),
    Vines(vines::Vines),
}

type Pos = [i32; 3];

fn uniform(min: i32, max: i32) -> Value {
    json!({"type":"minecraft:uniform","min_inclusive":min,"max_inclusive":max})
}

fn air() -> Value {
    json!({"type":"minecraft:matching_block_tag","tag":"minecraft:air"})
}

fn shift(x: i32, y: i32, z: i32) -> Value {
    json!({"type":"minecraft:offset", "x":x, "y":y, "z":z})
}

fn filter(other: Value) -> Value {
    json!({"type":"minecraft:block_predicate_filter", "predicate":{
        "type":"minecraft:all_of","predicates":[air(),other]}})
}

fn state(registry: &RegistrySnapshot, name: &str) -> io::Result<u32> {
    registry
        .default_block_state(name)
        .ok_or_else(|| invalid("missing Nether state"))
}

fn blocks(registry: &RegistrySnapshot, ids: &Value) -> io::Result<Vec<u32>> {
    let ids = list(ids)?;
    if ids.is_empty() || ids.len() > 256 {
        return Err(invalid("invalid Nether block set"));
    }
    ids.iter().map(|id| block_id(registry, text(id)?)).collect()
}

impl Nether {
    pub(in crate::terrain::ore) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let modifiers = list(&row["placement"])?;
        let def = &row["definition"];
        let name = text(&row["name"])?;
        let pack = |kind| Feature::Nether(Box::new(Self(kind)));
        let biome = json!({"type":"minecraft:biome"});
        if let [count, last] = modifiers {
            let (attempts, kind) = match name {
                "minecraft:delta" => (40, Kind::Delta(basalt::Delta::read(registry, def)?)),
                "minecraft:small_basalt_columns" | "minecraft:large_basalt_columns" => {
                    let large = name == "minecraft:large_basalt_columns";
                    (
                        if large { 2 } else { 4 },
                        Kind::Columns(basalt::Columns::read(registry, root, def, large)?),
                    )
                }
                "minecraft:crimson_fungi" | "minecraft:warped_fungi" => (
                    8,
                    Kind::Fungus(fungus::Fungus::read(
                        registry,
                        def,
                        name == "minecraft:crimson_fungi",
                    )?),
                ),
                _ => return Err(invalid("unexpected Nether layer feature")),
            };
            if *last != biome
                || *count != json!({"type":"minecraft:count_on_every_layer","count":attempts})
            {
                return Err(invalid("invalid Nether layer count"));
            }
            let layers = Layers::new(registry, attempts, Vec::new())?;
            return Ok((Count::Fixed(1), Placement::EveryLayer(layers), pack(kind)));
        }
        let [count, square, range, rest @ ..] = modifiers else {
            return Err(invalid("incomplete Nether placement"));
        };
        let height = height(range)?;
        if *count != json!({"type":"minecraft:count","count":10})
            || *square != json!({"type":"minecraft:in_square"})
            || height.low != 0
        {
            return Err(invalid("invalid Nether placement"));
        }
        let kind = match (name, rest) {
            ("minecraft:basalt_pillar", [predicate, last]) if *last == biome => {
                Kind::Pillar(basalt::read_pillar(registry, def, predicate)?)
            }
            ("minecraft:twisting_vines" | "minecraft:weeping_vines", [first, chain @ ..])
                if *first == biome =>
            {
                Kind::Vines(vines::Vines::read(
                    registry,
                    def,
                    chain,
                    name == "minecraft:twisting_vines",
                )?)
            }
            _ => return Err(invalid("unsupported Nether placement")),
        };
        Ok((Count::Fixed(10), Placement::Range(height), pack(kind)))
    }

    pub(in crate::terrain::ore) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        pos: Pos,
    ) -> bool {
        match &self.0 {
            Kind::Delta(d) => d.place(grid, random, pos),
            Kind::Columns(c) => c.place(grid, random, pos),
            Kind::Pillar(id) => basalt::pillar(grid, random, pos, *id),
            Kind::Fungus(f) => f.place(grid, random, pos),
            Kind::Vines(v) => v.place(grid, random, pos),
        }
    }
}
