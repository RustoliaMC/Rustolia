use crate::chunk::DATA_VERSION;
use crate::level::saved::data;
use crate::nbt::{Compound, Tag};
use crate::player_data::DYE_COLORS;
use crate::protocol::invalid;
use std::collections::HashMap;
use std::io;

pub(super) const PIXELS: usize = 128 * 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapData {
    pub x: i32,
    pub z: i32,
    pub scale: u8,
    pub locked: bool,
    pub colors: Vec<u8>,
    pub tracking: bool,
    pub unlimited: bool,
    pub dimension: String,
}

// MapItemSavedData.createFresh floors (origin + 64.0) / size, including
// at negative block coordinates. Use a wide intermediate before Java's
// final signed int arithmetic.
fn center(origin: i32, scale: u8) -> i32 {
    let size = 128i64 << scale;
    ((i64::from(origin) + 64).div_euclid(size) * size + size / 2 - 64) as i32
}

fn dimension(fields: &Compound) -> io::Result<String> {
    let Some(Tag::String(value)) = fields.get("dimension") else {
        return Err(invalid("missing map dimension"));
    };
    let id = value.to_string_lossy();
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", &id));
    let valid =
        |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-');
    if namespace.is_empty()
        || !namespace.bytes().all(valid)
        || path.is_empty()
        || !path.bytes().all(|b| b == b'/' || valid(b))
    {
        return Err(invalid("invalid map dimension"));
    }
    Ok(format!("{namespace}:{path}"))
}

impl MapData {
    pub(super) fn fresh(
        x: i32,
        z: i32,
        scale: u8,
        tracking: bool,
        unlimited: bool,
        dimension: String,
    ) -> Self {
        Self {
            x: center(x, scale),
            z: center(z, scale),
            scale,
            locked: false,
            tracking,
            unlimited,
            colors: vec![0; PIXELS],
            dimension,
        }
    }

    pub(super) fn decode(root: &Compound) -> io::Result<Self> {
        let fields = data(root)?;
        let int = |name| match fields.get(name) {
            Some(Tag::Int(value)) => Ok(*value),
            _ => Err(invalid("missing or invalid map center")),
        };
        let flag = |name, default| match fields.get(name) {
            None => Ok(default),
            Some(Tag::Byte(0)) => Ok(false),
            Some(Tag::Byte(1)) => Ok(true),
            _ => Err(invalid("invalid map flag")),
        };
        let scale = match fields.get("scale") {
            None => 0,
            Some(Tag::Byte(value)) => (*value).clamp(0, 4) as u8,
            _ => return Err(invalid("invalid map scale")),
        };
        let colors = match fields.get("colors") {
            Some(Tag::ByteArray(pixels)) if pixels.len() == PIXELS => pixels.clone(),
            _ => return Err(invalid("invalid saved map pixels")),
        };
        Ok(Self {
            x: int("xCenter")?,
            z: int("zCenter")?,
            scale,
            tracking: flag("trackingPosition", true)?,
            unlimited: flag("unlimitedTracking", false)?,
            locked: flag("locked", false)?,
            dimension: dimension(fields)?,
            colors,
        })
    }

    pub(super) fn encode(&self, original: Option<&Compound>) -> Compound {
        let mut root = original.cloned().unwrap_or_else(|| {
            let mut fields = Compound::new();
            fields.insert("dimension", Tag::String(self.dimension.as_str().into()));
            fields.insert("xCenter", Tag::Int(self.x));
            fields.insert("zCenter", Tag::Int(self.z));
            if self.scale != 0 {
                fields.insert("scale", Tag::Byte(self.scale as i8));
            }
            if !self.tracking {
                fields.insert("trackingPosition", Tag::Byte(0));
            }
            if self.unlimited {
                fields.insert("unlimitedTracking", Tag::Byte(1));
            }
            if self.locked {
                fields.insert("locked", Tag::Byte(1));
            }
            saved(fields)
        });
        // Banners and frames apply their own patches after the pixels.
        // Preserve UUIDs, optional defaults and unrecognized extensions.
        content(&mut root).insert("colors", Tag::ByteArray(self.colors.clone()));
        root
    }

    pub(super) fn write_metadata(&self, root: &mut Compound) {
        let fields = content(root);
        fields.insert("xCenter", Tag::Int(self.x));
        fields.insert("zCenter", Tag::Int(self.z));
        fields.insert("scale", Tag::Byte(self.scale as i8));
        fields.insert("trackingPosition", Tag::Byte(i8::from(self.tracking)));
        fields.insert("unlimitedTracking", Tag::Byte(i8::from(self.unlimited)));
        fields.insert("locked", Tag::Byte(i8::from(self.locked)));
        if !matches!(fields.get("dimension"), Some(Tag::String(current)) if current.to_string_lossy() == self.dimension) {
            fields.insert("dimension", Tag::String(self.dimension.as_str().into()));
            fields.remove("UUID");
            fields.remove("UUIDLeast");
            fields.remove("UUIDMost");
        }
    }

    /// MapItemSavedData.locked copies bannerMarkers and live decorations
    /// other than players. Live decorations have no SavedData field, and
    /// frameMarkers itself is not copied. Rebuild the new map's own data
    /// instead of inheriting unrelated extension data from the original.
    pub(super) fn locked_template(
        &self,
        source: Option<&Compound>,
    ) -> io::Result<Option<Compound>> {
        let Some(source) = source else {
            return Ok(None);
        };
        let banners = match data(source)?.get("banners") {
            None => return Ok(None),
            Some(Tag::List(list)) if list.is_empty() => return Ok(None),
            Some(Tag::List(list)) => list,
            _ => return Err(invalid("invalid map banner list")),
        };
        let mut root = self.encode(None);
        content(&mut root).insert("banners", copy_banners(banners)?);
        // Adding the locked flag to a near-limit import must not allocate
        // an ID for a map that the next checkpoint cannot persist.
        crate::nbt::checked_gzip(&root, crate::nbt::Limits::default())?;
        Ok(Some(root))
    }
}

pub(super) fn banner_hash([x, y, z]: [i32; 3]) -> usize {
    let key = format!("banner-{x},{y},{z}");
    let hash = key
        .bytes()
        .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    (hash ^ (hash >> 16)) as usize
}

fn copy_banners(banners: &[Tag]) -> io::Result<Tag> {
    let mut indices = HashMap::new();
    let mut markers = Vec::new();
    for entry in banners {
        let Tag::Compound(fields) = entry else {
            return Err(invalid("invalid saved map banner"));
        };
        let Some(Tag::IntArray(pos)) = fields.get("pos") else {
            return Err(invalid("missing map banner position"));
        };
        let &[x, y, z] = pos.as_slice() else {
            return Err(invalid("invalid map banner position"));
        };
        let mut banner = Compound::new();
        banner.insert("pos", Tag::IntArray(pos.clone()));
        // MapBanner.CODEC uses white as its lenient default.
        if let Some(Tag::String(color)) = fields.get("color")
            && DYE_COLORS[1..].iter().any(|&name| *color == name)
        {
            banner.insert("color", Tag::String(color.clone()));
        }
        if let Some(name @ (Tag::String(_) | Tag::Compound(_) | Tag::List(_))) = fields.get("name")
        {
            banner.insert("name", name.clone());
        }
        let index = *indices.entry([x, y, z]).or_insert_with(|| {
            markers.push((banner_hash([x, y, z]), Tag::End));
            markers.len() - 1
        });
        markers[index].1 = Tag::Compound(banner);
    }
    // The original HashMap starts at 16. HashMap.putAll on the new
    // empty map pre-sizes it for the marker count at load factor 0.75.
    let capacity = (markers.len() * 4).div_ceil(3).next_power_of_two();
    markers.sort_by_key(|&(hash, _)| (hash & (capacity - 1), hash & (capacity.max(16) - 1)));
    Ok(Tag::List(
        markers.into_iter().map(|(_, entry)| entry).collect(),
    ))
}

fn saved(fields: Compound) -> Compound {
    [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("data", Tag::Compound(fields)),
    ]
    .into_iter()
    .collect()
}

fn content(root: &mut Compound) -> &mut Compound {
    let Some(Tag::Compound(fields)) = root.get_mut("data") else {
        unreachable!()
    };
    fields
}

pub(super) fn last_id(root: &Compound) -> io::Result<i32> {
    match data(root)?.get("map") {
        None => Ok(-1),
        Some(Tag::Int(id)) if *id >= -1 => Ok(*id),
        _ => Err(invalid("invalid map index")),
    }
}

pub(super) fn index(last: i32, original: Option<&Compound>) -> Compound {
    let mut root = original.cloned().unwrap_or_else(|| saved(Compound::new()));
    content(&mut root).insert("map", Tag::Int(last));
    root
}
