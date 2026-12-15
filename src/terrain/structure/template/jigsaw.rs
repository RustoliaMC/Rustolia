//! Shared pool-template decoding, transforms, junctions and voxel occupancy.
//! Selection, height projection and processing are specific to each family.
use super::read::{compound, field, int, list, string};
use super::*;
use std::collections::HashMap;

pub(super) struct Port {
    pub(super) local: Pos,
    pub(super) front: Pos,
    pub(super) top: Pos,
    pub(super) rollable: bool,
    pub(super) name: String,
    pub(super) target: String,
    pub(super) pool: String,
    pub(super) placement: u8,
    pub(super) selection: u8,
}

pub(super) struct Block {
    pub(super) local: Pos,
    pub(super) states: [u32; 4],
}

pub(super) type Bounds = [i32; 6];
pub(super) type Rng = WorldgenRandom<LegacyRandomSource>;

pub(super) struct Piece {
    pub(super) element: usize,
    pub(super) turn: usize,
    pub(super) origin: Pos,
    pub(super) bb: Bounds,
    pub(super) ground: i32,
    pub(super) junctions: Vec<Tag>,
    pub(super) anchors: Vec<Pos>,
}

pub(super) fn rotate([x, y, z]: Pos, turn: usize) -> Pos {
    match turn {
        1 => [-z, y, x],
        2 => [-x, y, -z],
        3 => [z, y, -x],
        _ => [x, y, z],
    }
}
pub(super) fn add(a: Pos, b: Pos) -> Pos {
    std::array::from_fn(|i| a[i] + b[i])
}
pub(super) fn neg(a: Pos) -> Pos {
    a.map(|n| -n)
}

impl Piece {
    pub(super) fn at(size: Pos, element: usize, turn: usize, origin: Pos) -> Self {
        let [x, y, z] = origin;
        let [u, v, w] = add(origin, rotate(size.map(|n| n - 1), turn));
        Self {
            element,
            turn,
            origin,
            bb: [x.min(u), y, z.min(w), x.max(u), v, z.max(w)],
            ground: 1,
            junctions: Vec::new(),
            anchors: vec![],
        }
    }
    pub(super) fn transform(&self, local: Pos) -> Pos {
        add(self.origin, rotate(local, self.turn))
    }
    pub(super) fn junction(&mut self, [x, y, z]: Pos, delta: i32, rigid: bool) {
        let mut n = Compound::new();
        n.insert("delta_y", Tag::Int(delta));
        n.insert("source_ground_y", Tag::Int(y));
        n.insert(
            "dest_proj",
            Tag::String(if rigid { "rigid" } else { "terrain_matching" }.into()),
        );
        n.insert("source_x", Tag::Int(x));
        n.insert("source_z", Tag::Int(z));
        self.anchors.push([x, y, z]);
        self.junctions.push(Tag::Compound(n));
    }
    pub(super) fn nbt(&self, data: &Compound) -> Tag {
        let mut n = Compound::new();
        n.insert("rotation", Tag::String(ROTATIONS[self.turn].into()));
        n.insert("pool_element", Tag::Compound(data.clone()));
        n.insert("junctions", Tag::List(self.junctions.clone()));
        n.insert("BB", Tag::IntArray(self.bb.to_vec()));
        n.insert("id", Tag::String("minecraft:jigsaw".into()));
        n.insert("O", Tag::Int(-1));
        n.insert("ground_level_delta", Tag::Int(self.ground));
        n.insert("PosZ", Tag::Int(self.origin[2]));
        n.insert("GD", Tag::Int(0));
        n.insert("PosY", Tag::Int(self.origin[1]));
        n.insert("PosX", Tag::Int(self.origin[0]));
        Tag::Compound(n)
    }
}

// The source voxel shape subtracts whole, integer-aligned boxes and tests
// candidates inset by 1/4 block. Inclusive integer intersections are exact.
pub(super) struct FreeSpace {
    pub(super) outer: Bounds,
    pub(super) occupied: Vec<Bounds>,
}
impl FreeSpace {
    pub(super) fn reserve(&mut self, bb: Bounds) -> bool {
        if (0..3).any(|i| bb[i] < self.outer[i] || bb[i + 3] > self.outer[i + 3])
            || self
                .occupied
                .iter()
                .any(|other| (0..3).all(|i| bb[i] <= other[i + 3] && bb[i + 3] >= other[i]))
        {
            return false;
        }
        self.occupied.push(bb);
        true
    }
}

pub(super) fn shuffle<T>(rng: &mut Rng, mut values: Vec<T>) -> Vec<T> {
    for i in (2..=values.len()).rev() {
        values.swap(i - 1, rng.next_bounded(i as i32) as usize);
    }
    values
}

pub(super) type States = HashMap<u32, [u32; 4]>;

pub(super) fn text(t: &Compound, k: &str) -> io::Result<String> {
    string(field(t, k)?)
}
pub(super) fn array<const N: usize>(t: &Compound, k: &str) -> io::Result<[i32; N]> {
    let Tag::IntArray(values) = field(t, k)? else {
        return Err(invalid("invalid jigsaw vector"));
    };
    values
        .as_slice()
        .try_into()
        .map_err(|_| invalid("invalid jigsaw vector length"))
}
fn direction(t: &Compound, k: &str) -> io::Result<Pos> {
    Ok(match text(t, k)?.as_str() {
        "up" => [0, 1, 0],
        "down" => [0, -1, 0],
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        _ => return Err(invalid("unknown jigsaw direction")),
    })
}
pub(super) fn chance(t: &Compound, k: &str) -> io::Result<f32> {
    if let Tag::Float(bits) = field(t, k)?
        && (0.0..=1.0).contains(&f32::from_bits(*bits))
    {
        return Ok(f32::from_bits(*bits));
    }
    Err(invalid("invalid jigsaw chance"))
}

pub(super) fn rotations(root: &Compound, registry: &RegistrySnapshot) -> io::Result<States> {
    let mut all = HashMap::new();
    let data = compound(field(root, "transforms")?)?;
    for (name, _) in data.iter() {
        let key = name.to_string_lossy();
        let id = key
            .parse::<u32>()
            .map_err(|_| invalid("invalid jigsaw state"))?;
        let state = registry
            .block_state(id)
            .ok_or_else(|| invalid("unknown jigsaw state"))?;
        let ids = array::<4>(data, &key)?.map(|i| i as u32);
        if ids[0] != id
            || ids
                .iter()
                .any(|&i| registry.block_state(i).is_none_or(|s| s.name != state.name))
            || all.insert(id, ids).is_some()
        {
            return Err(invalid("inconsistent jigsaw rotation"));
        }
    }
    Ok(all)
}
pub(super) fn decode(
    t: &Compound,
    states: &States,
    allow_empty: bool,
) -> io::Result<(Pos, Vec<Port>, Vec<Block>)> {
    let size = array::<3>(t, "size")?;
    if !(allow_empty && size == [0; 3]) && size.iter().any(|n| !(1..=48).contains(n)) {
        return Err(invalid("invalid jigsaw size"));
    }
    let inside = |p: Pos| p.into_iter().zip(size).all(|(n, s)| (0..s).contains(&n));
    let mut ports = vec![];
    for j in list(field(t, "jigsaws")?)? {
        let j = compound(j)?;
        let local = array::<3>(j, "pos")?;
        let priority = |k| -> io::Result<u8> {
            let n = int(field(j, k)?)?;
            if !(0..=3).contains(&n) || (!allow_empty && n != 0) {
                return Err(invalid("unsupported jigsaw priority"));
            }
            Ok(n as u8)
        };
        if !inside(local) || ports.len() >= 64 {
            return Err(invalid("unsupported jigsaw connector"));
        }
        let rollable = match text(j, "joint")?.as_str() {
            "ROLLABLE" => true,
            "ALIGNED" => false,
            _ => return Err(invalid("unknown jigsaw joint")),
        };
        ports.push(Port {
            local,
            rollable,
            front: direction(j, "front")?,
            top: direction(j, "top")?,
            name: text(j, "name")?,
            target: text(j, "target")?,
            pool: text(j, "pool")?,
            placement: priority("place")?,
            selection: priority("select")?,
        });
    }
    let Tag::IntArray(blocks) = field(t, "blocks")? else {
        return Err(invalid("invalid jigsaw blocks"));
    };
    let (blocks, rest) = blocks.as_chunks::<2>();
    if !rest.is_empty()
        || (!allow_empty && blocks.is_empty())
        || blocks.len() > size.into_iter().product::<i32>() as usize
    {
        return Err(invalid("invalid jigsaw block count"));
    }
    let mut cells = Vec::with_capacity(blocks.len());
    for &[p, id] in blocks {
        let local = [p >> 16, (p >> 8) & 255, p & 255];
        if !inside(local) {
            return Err(invalid("invalid jigsaw block position"));
        }
        let states = *states
            .get(&(id as u32))
            .ok_or_else(|| invalid("missing jigsaw rotation"))?;
        cells.push(Block { local, states });
    }
    Ok((size, ports, cells))
}
