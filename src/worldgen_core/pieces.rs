//! Structure piece lists, serialization and generation-time bounding boxes.

use crate::{
    nbt::{Compound, Tag},
    phys::BlockPos,
    random::RandomSource,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundingBox {
    pub min: BlockPos,
    pub max: BlockPos,
}

impl BoundingBox {
    pub fn from_corners(a: BlockPos, b: BlockPos) -> Self {
        Self {
            min: std::array::from_fn(|i| a[i].min(b[i])),
            max: std::array::from_fn(|i| a[i].max(b[i])),
        }
    }

    pub fn contains(self, pos: BlockPos) -> bool {
        (0..3).all(|i| (self.min[i]..=self.max[i]).contains(&pos[i]))
    }

    pub fn intersects(self, other: Self) -> bool {
        (0..3).all(|i| self.min[i] <= other.max[i] && self.max[i] >= other.min[i])
    }

    pub fn encapsulate(self, other: Self) -> Self {
        Self {
            min: std::array::from_fn(|i| self.min[i].min(other.min[i])),
            max: std::array::from_fn(|i| self.max[i].max(other.max[i])),
        }
    }

    pub fn y_span(self) -> i32 {
        self.max[1] - self.min[1] + 1
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructurePiece {
    pub piece_type: String,
    pub bounding_box: BoundingBox,
    /// Horizontal direction ID, with None for an unoriented piece.
    pub orientation: Option<u8>,
    pub generation_depth: i32,
    pub data: Compound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceContextKind {
    Contextless,
    Templates,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructurePieceType {
    pub id: &'static str,
    pub context: PieceContextKind,
}

pub struct StructurePieceSerializationContext<'a, R = (), G = (), T = ()> {
    pub resource_manager: &'a R,
    pub registry_access: &'a G,
    pub template_manager: &'a T,
}

/// World implementations can use their template and registry context to decode
/// individual piece payloads. The default preserves the payload as NBT.
pub trait PieceCodec {
    fn load(&self, kind: &str, tag: &Compound) -> Result<StructurePiece, &'static str> {
        StructurePiece::load(kind, tag)
    }

    fn save(&self, piece: &StructurePiece) -> Compound {
        piece.save()
    }

    fn knows(&self, kind: &str) -> bool {
        StructurePieceType::get(kind).is_some()
    }
}

impl<R, G, T> PieceCodec for StructurePieceSerializationContext<'_, R, G, T> {}
impl PieceCodec for () {}

impl StructurePiece {
    pub fn load(kind: &str, tag: &Compound) -> Result<Self, &'static str> {
        let values = match tag.get("BB") {
            Some(Tag::IntArray(values)) => values.clone(),
            Some(Tag::List(values)) => values
                .iter()
                .map(|value| numeric(Some(value)).ok_or("invalid bounding box coordinate"))
                .collect::<Result<Vec<_>, _>>()?,
            _ => return Err("missing bounding box"),
        };
        let [x0, y0, z0, x1, y1, z1] = values.as_slice() else {
            return Err("expected six bounding box coordinates");
        };
        let bounding_box = BoundingBox::from_corners([*x0, *y0, *z0], [*x1, *y1, *z1]);
        let orientation = numeric(tag.get("O")).unwrap_or(0);
        let orientation = (orientation != -1).then(|| (orientation % 4).unsigned_abs() as u8);
        let generation_depth = numeric(tag.get("GD")).unwrap_or(0);
        let mut data = tag.clone();
        for key in ["id", "BB", "O", "GD"] {
            data.remove(key);
        }
        Ok(Self {
            piece_type: kind.into(),
            bounding_box,
            orientation,
            generation_depth,
            data,
        })
    }

    pub fn save(&self) -> Compound {
        let mut tag = self.data.clone();
        let BoundingBox { min, max } = self.bounding_box;
        tag.insert("id", Tag::String(self.piece_type.as_str().into()));
        tag.insert("BB", Tag::IntArray([min, max].concat()));
        tag.insert("O", Tag::Int(self.orientation.map_or(-1, i32::from)));
        tag.insert("GD", Tag::Int(self.generation_depth));
        tag
    }

    pub fn move_vertical(&mut self, offset: i32) {
        self.bounding_box.min[1] += offset;
        self.bounding_box.max[1] += offset;
    }
}

pub(super) fn numeric(value: Option<&Tag>) -> Option<i32> {
    Some(match value? {
        Tag::Byte(x) => i32::from(*x),
        Tag::Short(x) => i32::from(*x),
        Tag::Int(x) => *x,
        Tag::Long(x) => *x as i32,
        Tag::Float(x) => f32::from_bits(*x).floor() as i32,
        Tag::Double(x) => f64::from_bits(*x).floor() as i32,
        _ => return None,
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PiecesContainer(Vec<StructurePiece>);

impl PiecesContainer {
    pub fn new(pieces: Vec<StructurePiece>) -> Self {
        Self(pieces)
    }

    pub fn pieces(&self) -> &[StructurePiece] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn is_inside_piece(&self, pos: BlockPos) -> bool {
        self.0.iter().any(|piece| piece.bounding_box.contains(pos))
    }

    pub fn calculate_bounding_box(&self) -> Option<BoundingBox> {
        self.0
            .iter()
            .map(|piece| piece.bounding_box)
            .reduce(BoundingBox::encapsulate)
    }

    pub fn save(&self, codec: &impl PieceCodec) -> Tag {
        Tag::List(
            self.0
                .iter()
                .map(|piece| Tag::Compound(codec.save(piece)))
                .collect(),
        )
    }

    pub fn load(
        children: &Tag,
        codec: &impl PieceCodec,
        mut report: impl FnMut(&str, &str),
    ) -> Self {
        let Tag::List(children) = children else {
            return Self::default();
        };
        let mut pieces = Vec::new();
        for child in children {
            let Tag::Compound(tag) = child else {
                report("", "expected a piece compound");
                continue;
            };
            let old_id = match tag.get("id") {
                Some(Tag::String(value)) => value.to_string_lossy().to_lowercase(),
                _ => String::new(),
            };
            let Some(mut id) = super::identifier(&old_id) else {
                report(&old_id, "invalid piece identifier");
                continue;
            };
            if matches!(
                id.as_str(),
                "minecraft:nvi"
                    | "minecraft:pcp"
                    | "minecraft:bastionremnant"
                    | "minecraft:runtime"
            ) {
                id = "minecraft:jigsaw".into();
            }
            if codec.knows(&id) {
                match codec.load(&id, tag) {
                    Ok(piece) => pieces.push(piece),
                    Err(error) => report(&id, error),
                }
            } else {
                report(&id, "unknown structure piece");
            }
        }
        Self(pieces)
    }
}

#[derive(Default)]
pub struct StructurePiecesBuilder {
    pieces: Vec<StructurePiece>,
}

impl StructurePiecesBuilder {
    pub fn add_piece(&mut self, piece: StructurePiece) {
        self.pieces.push(piece);
    }

    pub fn find_collision_piece(&self, bounding_box: BoundingBox) -> Option<&StructurePiece> {
        self.pieces
            .iter()
            .find(|piece| piece.bounding_box.intersects(bounding_box))
    }

    pub fn offset_pieces_vertically(&mut self, dy: i32) {
        for piece in &mut self.pieces {
            piece.move_vertical(dy);
        }
    }

    pub fn move_below_sea_level(
        &mut self,
        sea_level: i32,
        min_y: i32,
        random: &mut impl RandomSource,
        offset: i32,
    ) -> Option<i32> {
        let max_y = sea_level - offset;
        let bounds = self.bounding_box()?;
        let mut top = bounds.y_span() + min_y + 1;
        if top < max_y {
            top += random.next_bounded(max_y - top);
        }
        let dy = top - bounds.max[1];
        self.offset_pieces_vertically(dy);
        Some(dy)
    }

    pub fn move_inside_heights(
        &mut self,
        random: &mut impl RandomSource,
        lowest: i32,
        highest: i32,
    ) {
        if let Some(bounds) = self.bounding_box() {
            let span = highest - lowest + 1 - bounds.y_span();
            let bottom = if span > 1 {
                lowest + random.next_bounded(span)
            } else {
                lowest
            };
            self.offset_pieces_vertically(bottom - bounds.min[1]);
        }
    }

    pub fn build(&self) -> PiecesContainer {
        PiecesContainer(self.pieces.clone())
    }

    pub fn into_container(self) -> PiecesContainer {
        PiecesContainer(self.pieces)
    }

    pub fn clear(&mut self) {
        self.pieces.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    pub fn bounding_box(&self) -> Option<BoundingBox> {
        self.pieces
            .iter()
            .map(|piece| piece.bounding_box)
            .reduce(BoundingBox::encapsulate)
    }
}

macro_rules! piece_types {
    ($($name:ident => ($id:literal, $context:ident)),+ $(,)?) => {
        impl StructurePieceType {
            $(pub const $name: Self = Self { id: concat!("minecraft:", $id), context: PieceContextKind::$context };)+
            pub const ALL: &'static [Self] = &[$(Self::$name),+];

            pub fn get(id: &str) -> Option<Self> {
                let id = super::identifier(id)?;
                Self::ALL.iter().copied().find(|kind| kind.id == id)
            }
        }
    };
}

piece_types! {
    MINE_SHAFT_CORRIDOR => ("mscorridor", Contextless),
    MINE_SHAFT_CROSSING => ("mscrossing", Contextless),
    MINE_SHAFT_ROOM => ("msroom", Contextless),
    MINE_SHAFT_STAIRS => ("msstairs", Contextless),
    NETHER_FORTRESS_BRIDGE_CROSSING => ("nebcr", Contextless),
    NETHER_FORTRESS_BRIDGE_END_FILLER => ("nebef", Contextless),
    NETHER_FORTRESS_BRIDGE_STRAIGHT => ("nebs", Contextless),
    NETHER_FORTRESS_CASTLE_CORRIDOR_STAIRS => ("neccs", Contextless),
    NETHER_FORTRESS_CASTLE_CORRIDOR_T_BALCONY => ("nectb", Contextless),
    NETHER_FORTRESS_CASTLE_ENTRANCE => ("nece", Contextless),
    NETHER_FORTRESS_CASTLE_SMALL_CORRIDOR_CROSSING => ("nescsc", Contextless),
    NETHER_FORTRESS_CASTLE_SMALL_CORRIDOR_LEFT_TURN => ("nesclt", Contextless),
    NETHER_FORTRESS_CASTLE_SMALL_CORRIDOR => ("nesc", Contextless),
    NETHER_FORTRESS_CASTLE_SMALL_CORRIDOR_RIGHT_TURN => ("nescrt", Contextless),
    NETHER_FORTRESS_CASTLE_STALK_ROOM => ("necsr", Contextless),
    NETHER_FORTRESS_MONSTER_THRONE => ("nemt", Contextless),
    NETHER_FORTRESS_ROOM_CROSSING => ("nerc", Contextless),
    NETHER_FORTRESS_STAIRS_ROOM => ("nesr", Contextless),
    NETHER_FORTRESS_START => ("nestart", Contextless),
    STRONGHOLD_CHEST_CORRIDOR => ("shcc", Contextless),
    STRONGHOLD_FILLER_CORRIDOR => ("shfc", Contextless),
    STRONGHOLD_FIVE_CROSSING => ("sh5c", Contextless),
    STRONGHOLD_LEFT_TURN => ("shlt", Contextless),
    STRONGHOLD_LIBRARY => ("shli", Contextless),
    STRONGHOLD_PORTAL_ROOM => ("shpr", Contextless),
    STRONGHOLD_PRISON_HALL => ("shph", Contextless),
    STRONGHOLD_RIGHT_TURN => ("shrt", Contextless),
    STRONGHOLD_ROOM_CROSSING => ("shrc", Contextless),
    STRONGHOLD_STAIRS_DOWN => ("shsd", Contextless),
    STRONGHOLD_START => ("shstart", Contextless),
    STRONGHOLD_STRAIGHT => ("shs", Contextless),
    STRONGHOLD_STRAIGHT_STAIRS_DOWN => ("shssd", Contextless),
    JUNGLE_PYRAMID_PIECE => ("tejp", Contextless),
    OCEAN_RUIN => ("orp", Templates),
    IGLOO => ("iglu", Templates),
    RUINED_PORTAL => ("rupo", Full),
    SWAMPLAND_HUT => ("tesh", Contextless),
    DESERT_PYRAMID_PIECE => ("tedp", Contextless),
    OCEAN_MONUMENT_BUILDING => ("omb", Contextless),
    OCEAN_MONUMENT_CORE_ROOM => ("omcr", Contextless),
    OCEAN_MONUMENT_DOUBLE_X_ROOM => ("omdxr", Contextless),
    OCEAN_MONUMENT_DOUBLE_XY_ROOM => ("omdxyr", Contextless),
    OCEAN_MONUMENT_DOUBLE_Y_ROOM => ("omdyr", Contextless),
    OCEAN_MONUMENT_DOUBLE_YZ_ROOM => ("omdyzr", Contextless),
    OCEAN_MONUMENT_DOUBLE_Z_ROOM => ("omdzr", Contextless),
    OCEAN_MONUMENT_ENTRY_ROOM => ("omentry", Contextless),
    OCEAN_MONUMENT_PENTHOUSE => ("ompenthouse", Contextless),
    OCEAN_MONUMENT_SIMPLE_ROOM => ("omsimple", Contextless),
    OCEAN_MONUMENT_SIMPLE_TOP_ROOM => ("omsimplet", Contextless),
    OCEAN_MONUMENT_WING_ROOM => ("omwr", Contextless),
    END_CITY_PIECE => ("ecp", Templates),
    WOODLAND_MANSION_PIECE => ("wmp", Templates),
    BURIED_TREASURE_PIECE => ("btp", Contextless),
    SHIPWRECK_PIECE => ("shipwreck", Templates),
    NETHER_FOSSIL => ("nefos", Templates),
    JIGSAW => ("jigsaw", Full),
}
