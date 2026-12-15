use super::{LevelOverrides, WorldGenSettings, check_directory, invalid, saved::read_namespaced};
use crate::nbt::{self, Compound};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

#[cfg(test)]
mod comparison;

/// Pinned world presets. Build limits include the space above the Nether
/// ceiling. The generator and portal search use a shorter logical height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinDimension {
    Overworld,
    Nether,
    End,
}

impl BuiltinDimension {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Overworld => "minecraft:overworld",
            Self::Nether => "minecraft:the_nether",
            Self::End => "minecraft:the_end",
        }
    }

    pub const fn min_section(self) -> i32 {
        match self {
            Self::Overworld => -4,
            Self::Nether | Self::End => 0,
        }
    }

    pub const fn sections(self) -> u16 {
        match self {
            Self::Overworld => 24,
            Self::Nether | Self::End => 16,
        }
    }

    pub fn section_range(self) -> std::ops::Range<i32> {
        let min = self.min_section();
        min..min + i32::from(self.sections())
    }

    /// Inclusive bottom and exclusive top used by Level.isInsideBuildHeight.
    /// The Nether has editable space above its logical ceiling.
    pub fn build_range(self) -> std::ops::Range<i32> {
        let sections = self.section_range();
        sections.start * 16..sections.end * 16
    }

    pub const fn logical_height(self) -> i32 {
        match self {
            Self::Overworld => 384,
            Self::Nether => 128,
            Self::End => 256,
        }
    }

    /// DimensionTypes sets WATER_EVAPORATES for the Nether.
    pub const fn water_evaporates(self) -> bool {
        matches!(self, Self::Nether)
    }

    pub const fn skylight(self) -> bool {
        !matches!(self, Self::Nether)
    }

    pub const fn coordinate_scale(self) -> f64 {
        match self {
            Self::Nether => 8.,
            Self::Overworld | Self::End => 1.,
        }
    }

    /// DimensionTypes supplies no default clock in the Nether. Game time
    /// remains available in every level, including when clocks are paused.
    pub const fn default_clock(self) -> Option<&'static str> {
        match self {
            Self::Overworld => Some(crate::clocks::OVERWORLD),
            Self::End => Some(crate::clocks::THE_END),
            Self::Nether => None,
        }
    }

    pub const fn sea_level(self) -> i32 {
        match self {
            Self::Overworld => 63,
            Self::Nether => 32,
            Self::End => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dimension {
    pub id: String,
    pub path: PathBuf,
}

impl Dimension {
    pub fn region_dir(&self) -> PathBuf {
        self.path.join("region")
    }
    pub fn entities_dir(&self) -> PathBuf {
        self.path.join("entities")
    }
    pub fn poi_dir(&self) -> PathBuf {
        self.path.join("poi")
    }
    pub fn data_dir(&self) -> PathBuf {
        self.path.join("data")
    }
    pub fn world_gen_settings_path(&self) -> PathBuf {
        self.data_dir().join("minecraft/world_gen_settings.dat")
    }
    pub fn level_overrides_path(&self) -> PathBuf {
        self.data_dir().join("paper/level_overrides.dat")
    }

    pub fn level_overrides(&self) -> io::Result<Option<LevelOverrides>> {
        self.saved_data(&self.level_overrides_path())?
            .map(|root| LevelOverrides::from_nbt(&self.id, root))
            .transpose()
    }

    /// The 26.3 data file is scoped to a dimension. Absence is different
    /// from corrupt settings, which must never silently select a new seed.
    pub fn world_gen_settings(&self) -> io::Result<Option<WorldGenSettings>> {
        self.saved_data(&self.world_gen_settings_path())?
            .map(WorldGenSettings::from_nbt)
            .transpose()
    }

    /// Small dimension settings use the canonical named data file, with
    /// independent encoded, decoded and estimated allocation budgets.
    pub(super) fn read_small_saved_data(&self, path: &Path) -> io::Result<Option<Compound>> {
        read_namespaced(&self.path, path, nbt::Limits::default())
    }

    fn saved_data(&self, path: &Path) -> io::Result<Option<Compound>> {
        read_namespaced(&self.path, path, nbt::Limits::uncompressed())
    }
}

fn valid(component: &str) -> bool {
    !matches!(component, "" | "." | "..")
        && component.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
        })
}

/// DimensionType.getStorageFolder uses the namespaced layout even for the
/// overworld. This constructs a path without reading or creating it.
pub fn dimension_path(root: impl AsRef<Path>, id: &str) -> io::Result<PathBuf> {
    let (namespace, suffix) = id.split_once(':').unwrap_or(("minecraft", id));
    if !valid(namespace) || !suffix.split('/').all(valid) {
        return Err(invalid("invalid dimension identifier"));
    }
    Ok(root
        .as_ref()
        .join("dimensions")
        .join(namespace)
        .join(suffix))
}

fn directories(path: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                format!("symbolic link under dimensions: {}", entry.path().display()),
            ));
        }
        if kind.is_dir()
            && let Some(name) = entry.file_name().to_str()
            && valid(name)
        {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

/// Discover the on-disk dimensions, including nested resource paths. A
/// namespace alone is not a dimension. Do not descend into region or data
/// stores, which can have their own unrelated namespace trees.
pub fn discover_dimensions(root: impl AsRef<Path>) -> io::Result<Vec<Dimension>> {
    let root = root.as_ref();
    check_directory(root)?;
    let base = root.join("dimensions");
    match check_directory(&base) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    }
    let mut result = Vec::new();
    for namespace in directories(&base)? {
        let mut stack = directories(&base.join(&namespace))?
            .into_iter()
            .map(|name| (format!("{namespace}:{name}"), false))
            .collect::<Vec<_>>();
        while let Some((id, under_dimension)) = stack.pop() {
            let path = dimension_path(root, &id)?;
            let children = directories(&path)?;
            let is_store = |name: &str| matches!(name, "region" | "entities" | "poi" | "data");
            let present = children.iter().any(|name| is_store(name))
                || matches!(
                    id.as_str(),
                    "minecraft:overworld" | "minecraft:the_nether" | "minecraft:the_end"
                )
                || (!under_dimension && children.is_empty());
            for child in children {
                if !is_store(&child) {
                    stack.push((format!("{id}/{child}"), present || under_dimension));
                }
            }
            if present {
                result.push(Dimension { id, path });
            }
        }
    }
    result.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    Ok(result)
}
