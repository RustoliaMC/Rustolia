//! Registry-backed /place planning. The command worker holds only immutable
//! columns. The owner revalidates every column used by the plan at commit.
use super::read::{bounded_payload, invalid, read_bounded};
use super::{GeneratedBlockTick, SpringTick};
use crate::commands::{Place, PlaceKind};
use crate::nbt::{Compound, Limits, Tag, read_network};
use crate::random::{LegacyRandomSource, RandomSource, position_seed};
use crate::registry::RegistrySnapshot;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read};
use std::sync::OnceLock;

type Pos = [i32; 3];
const LIMIT: usize = 64 * 1024 * 1024;
#[derive(Default)]
pub(crate) struct Plan {
    pub cells: Vec<(Pos, u32)>,
    pub records: HashMap<Pos, Compound>,
    pub ticks: Vec<GeneratedBlockTick>,
    pub fluids: Vec<SpringTick>,
}

struct Catalog {
    names: HashMap<&'static str, Vec<String>>,
    templates: Compound,
    links: HashMap<String, Vec<String>>,
    transforms: HashMap<u32, [i32; 12]>,
}

fn compound(value: Option<&Tag>) -> io::Result<&Compound> {
    match value {
        Some(Tag::Compound(c)) => Ok(c),
        _ => Err(invalid("invalid placement data")),
    }
}

fn decode(data: &[u8]) -> io::Result<Compound> {
    let Tag::Compound(root) =
        read_network(data, Limits::uncompressed()).map_err(io::Error::other)?
    else {
        return Err(invalid("missing placement root"));
    };
    Ok(root)
}

impl Catalog {
    fn load() -> io::Result<Self> {
        let bytes = read_bounded(
            crate::assets_path::resolve("target/registry/place.bin"),
            LIMIT,
        )?;
        let mut root = decode(bounded_payload(&bytes, b"RPLC", 1, LIMIT)?)?;
        let Some(Tag::Compound(templates)) = root.remove("templates") else {
            return Err(invalid("missing templates"));
        };
        let mut names = HashMap::new();
        let mut ids: Vec<_> = templates
            .iter()
            .map(|(key, _)| key.to_string_lossy())
            .collect();
        ids.sort_unstable();
        names.insert("template", ids);
        for (branch, table) in [
            ("jigsaw", "template_pool"),
            ("feature", "feature"),
            ("structure", "structure"),
        ] {
            let Some(Tag::List(entries)) = root.remove(&format!("worldgen/{table}")) else {
                return Err(invalid("missing placement registry"));
            };
            let mut ids = Vec::with_capacity(entries.len());
            for e in entries {
                let Tag::String(id) = e else {
                    return Err(invalid("invalid placement key"));
                };
                ids.push(id.to_string_lossy());
            }
            ids.sort_unstable();
            names.insert(branch, ids);
        }
        let mut links = HashMap::<String, Vec<String>>::new();
        for (placed, feature) in compound(root.get("links"))?.iter() {
            let Tag::String(feature) = feature else {
                return Err(invalid("invalid feature reference"));
            };
            links
                .entry(feature.to_string_lossy())
                .or_default()
                .push(placed.to_string_lossy());
        }
        let mut transforms = HashMap::new();
        for (id, states) in compound(root.get("transforms"))?.iter() {
            let Tag::IntArray(states) = states else {
                return Err(invalid("missing block transforms"));
            };
            let id = id
                .to_string_lossy()
                .parse::<u32>()
                .map_err(|_| invalid("invalid block state"))?;
            let row: [i32; 12] = states
                .as_slice()
                .try_into()
                .map_err(|_| invalid("invalid block transforms"))?;
            if row[0] != id as i32 {
                return Err(invalid("inconsistent block transforms"));
            }
            transforms.insert(id, row);
        }
        Ok(Self {
            names,
            templates,
            links,
            transforms,
        })
    }
}

fn catalog() -> io::Result<&'static Catalog> {
    static DATA: OnceLock<io::Result<Catalog>> = OnceLock::new();
    DATA.get_or_init(Catalog::load)
        .as_ref()
        .map_err(|e| invalid(e.to_string()))
}

pub(crate) fn names(branch: &str) -> io::Result<&'static [String]> {
    Ok(catalog()?
        .names
        .get(branch)
        .map(Vec::as_slice)
        .unwrap_or_default())
}

pub(in crate::terrain) fn configured(id: &str, placed: &str) -> bool {
    catalog().is_ok_and(|c| {
        c.links
            .get(id)
            .is_some_and(|list| list.iter().any(|name| name == placed))
    })
}

pub(crate) struct Template {
    pub size: Pos,
    cells: Vec<i32>,
    records: Compound,
    random: LegacyRandomSource,
    loot: LegacyRandomSource,
}

impl Template {
    pub(crate) fn read(request: &Place, fallback: i64) -> io::Result<Option<Self>> {
        let PlaceKind::Template {
            seed, integrity, ..
        } = request.kind
        else {
            return Ok(None);
        };
        let catalog = catalog()?;
        let Some(Tag::ByteArray(deflated)) = catalog.templates.get(&request.id) else {
            return Ok(None);
        };
        let mut data = vec![];
        flate2::read::ZlibDecoder::new(deflated.as_slice())
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut data)?;
        if data.len() > LIMIT {
            return Err(invalid("placement template too large"));
        }
        let mut tag = decode(&data)?;
        let Some(Tag::IntArray(size)) = tag.remove("size") else {
            return Err(invalid("invalid template size"));
        };
        let size: Pos = size
            .try_into()
            .map_err(|_| invalid("invalid template size"))?;
        let Some(Tag::List(mut palettes)) = tag.remove("palettes") else {
            return Err(invalid("missing template palettes"));
        };
        if palettes.is_empty() || size.into_iter().any(|s| !(1..=256).contains(&s)) {
            return Ok(None);
        }
        // Palette selection is positional unless a BlockRotProcessor installs
        // a separate seeded stream. Loot seeds never advance that stream.
        let [x, y, z] = request.pos;
        let seed = if seed == 0 { fallback } else { i64::from(seed) };
        let mut random = LegacyRandomSource::new(if integrity < 1. {
            seed
        } else {
            position_seed(x, y, z)
        });
        let select = random.next_bounded(palettes.len() as i32) as usize;
        let Tag::Compound(mut records) = palettes.swap_remove(select) else {
            return Err(invalid("invalid template palette"));
        };
        let Some(Tag::IntArray(cells)) = records.remove("cells") else {
            return Err(invalid("invalid template cells"));
        };
        if !cells.len().is_multiple_of(4) {
            return Err(invalid("invalid template position"));
        }
        if cells.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            size,
            cells,
            records,
            random,
            loot: LegacyRandomSource::new(seed),
        }))
    }

    pub(crate) fn plan(
        mut self,
        request: &Place,
        registry: &RegistrySnapshot,
        read: &dyn Fn(Pos) -> u32,
    ) -> io::Result<Plan> {
        use super::ore::liquids::{Source, Waterlogging, wet_state};
        let PlaceKind::Template {
            rotation,
            mirror,
            integrity,
            strict,
            ..
        } = request.kind
        else {
            unreachable!()
        };
        let mut plan = Plan::default();
        let mut blocks = BTreeMap::new();
        let mut order = vec![];
        let mut liquids = Waterlogging::default();
        let catalog = catalog()?;
        for (index, cell) in self.cells.as_chunks::<4>().0.iter().enumerate() {
            if integrity < 1. && self.random.next_float() > integrity {
                continue;
            }
            let [mut x, y, mut z] = [cell[0], cell[1], cell[2]];
            if [x, y, z]
                .into_iter()
                .zip(self.size)
                .any(|(v, n)| !(0..n).contains(&v))
            {
                return Err(invalid("invalid template cell"));
            }
            if mirror == 1 {
                z = -z;
            } else if mirror == 2 {
                x = -x;
            }
            let local = match rotation {
                1 => [-z, y, x],
                2 => [-x, y, -z],
                3 => [z, y, -x],
                _ => [x, y, z],
            };
            let pos = std::array::from_fn(|i| request.pos[i] + local[i]);
            let state = catalog
                .transforms
                .get(&(cell[3] as u32))
                .and_then(|states| states.get(mirror * 4 + rotation))
                .copied()
                .ok_or_else(|| invalid("missing block transform"))? as u32;
            let state = liquids.place(
                pos,
                state,
                wet_state(registry, state),
                Source::at(registry, state),
                || Source::at(registry, read(pos)),
            );
            if let Some(Tag::Compound(mut data)) = self.records.remove(&index.to_string()) {
                if data.remove("rollSeed").is_some() {
                    data.insert("LootTableSeed", Tag::Long(self.loot.next_long()));
                }
                plan.records.insert(pos, data);
            }
            blocks.insert(pos, state);
            order.push(pos);
        }
        liquids.fill(
            &mut blocks,
            |blocks, p| {
                let id = blocks.get(&p).copied().unwrap_or_else(|| read(p));
                Ok::<_, io::Error>((id, Source::at(registry, id)))
            },
            |blocks, p, id| {
                blocks.insert(p, id);
            },
        )?;
        if !strict {
            let edge = super::structure::feature_edges(
                registry,
                &|p| blocks.get(&p).copied().unwrap_or_else(|| read(p)),
                &order,
            )?;
            blocks.extend(edge.blocks);
            plan.ticks = edge.ticks;
            plan.fluids = edge.fluids;
        }
        for pos in order {
            if let Some(state) = blocks.remove(&pos) {
                plan.cells.push((pos, state));
            }
        }
        plan.cells.extend(blocks);
        Ok(plan)
    }
}

pub(crate) struct Site<'a> {
    pub read: &'a dyn Fn(Pos) -> u32,
    pub column:
        &'a dyn Fn(crate::region::ChunkPos) -> Option<std::sync::Arc<crate::chunk::ChunkData>>,
    pub range: std::ops::Range<i32>,
    pub seed: i64,
}
