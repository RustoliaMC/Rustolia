//! Map-field, list-field and nested data walkers.

use super::{
    Conversion, DataKind, Result,
    types::{MapType, Value},
};

#[derive(Clone, Debug)]
pub struct DataWalkerTypePaths {
    pub kind: DataKind,
    pub paths: Vec<String>,
}

impl DataWalkerTypePaths {
    pub fn new(kind: DataKind, paths: &[&str]) -> Self {
        Self {
            kind,
            paths: paths.iter().map(|path| (*path).into()).collect(),
        }
    }

    pub fn walk(&self, value: &mut Value, ctx: &Conversion<'_>) -> Result<()> {
        if let Some(map) = value.as_map_mut() {
            for key in &self.paths {
                WalkerUtils::field(self.kind, map, key, ctx)?;
            }
        }
        Ok(())
    }

    pub fn block_names(paths: &[&str]) -> Self {
        Self::new(DataKind::BlockName, paths)
    }
    pub fn item_names(paths: &[&str]) -> Self {
        Self::new(DataKind::ItemName, paths)
    }
    pub fn items(paths: &[&str]) -> Self {
        Self::new(DataKind::ItemStack, paths)
    }
    pub fn tile_entities(paths: &[&str]) -> Self {
        Self::new(DataKind::TileEntity, paths)
    }
    pub fn block_states(paths: &[&str]) -> Self {
        Self::new(DataKind::BlockState, paths)
    }
}

#[derive(Clone, Debug)]
pub struct DataWalkerListPaths(DataWalkerTypePaths);

impl DataWalkerListPaths {
    pub fn new(kind: DataKind, paths: &[&str]) -> Self {
        Self(DataWalkerTypePaths::new(kind, paths))
    }
    pub fn item_lists(paths: &[&str]) -> Self {
        Self::new(DataKind::ItemStack, paths)
    }

    pub fn walk(&self, value: &mut Value, ctx: &Conversion<'_>) -> Result<()> {
        if let Some(map) = value.as_map_mut() {
            for key in &self.0.paths {
                WalkerUtils::list_field(self.0.kind, map, key, ctx)?;
            }
        }
        Ok(())
    }
}

pub fn game_event_listener(value: &mut Value, ctx: &Conversion<'_>) -> Result<()> {
    if let Some(event) = value
        .as_map_mut()
        .and_then(|map| map.map_mut("listener"))
        .and_then(|map| map.map_mut("event"))
    {
        WalkerUtils::field(DataKind::GameEventName, event, "game_event", ctx)?;
    }
    Ok(())
}

pub struct WalkerUtils;

impl WalkerUtils {
    pub fn field(kind: DataKind, map: &mut MapType, key: &str, ctx: &Conversion<'_>) -> Result<()> {
        if let Some(value) = map.get_mut(key)
            && *value != Value::Null
        {
            ctx.walk(kind, value)?;
        }
        Ok(())
    }

    pub fn list(kind: DataKind, values: &mut [Value], ctx: &Conversion<'_>) -> Result<()> {
        for value in values {
            ctx.walk(kind, value)?;
        }
        Ok(())
    }

    pub fn list_field(
        kind: DataKind,
        map: &mut MapType,
        key: &str,
        ctx: &Conversion<'_>,
    ) -> Result<()> {
        if let Some(values) = map.list_mut(key) {
            Self::list(kind, values, ctx)?;
        }
        Ok(())
    }

    pub fn list_path(
        kind: DataKind,
        map: &mut MapType,
        key: &str,
        path: &[&str],
        ctx: &Conversion<'_>,
    ) -> Result<()> {
        let Some((last, parents)) = path.split_last() else {
            return Self::list_field(kind, map, key, ctx);
        };
        if let Some(values) = map.list_mut(key) {
            for value in values {
                let parent = value
                    .as_map_mut()
                    .and_then(|map| parents.iter().try_fold(map, |map, key| map.map_mut(key)));
                if let Some(parent) = parent {
                    Self::field(kind, parent, last, ctx)?;
                }
            }
        }
        Ok(())
    }

    pub fn keys(kind: DataKind, map: &mut MapType, ctx: &Conversion<'_>) -> Result<()> {
        let mut changes = Vec::new();
        for (key, _) in map.iter() {
            let mut updated = Value::String(key.clone());
            ctx.walk(kind, &mut updated)?;
            if let Value::String(updated) = updated
                && &updated != key
            {
                changes.push((key.clone(), updated));
            }
        }
        let renamed: Vec<_> = changes
            .into_iter()
            .filter_map(|(from, to)| Some((to, map.remove_key(&from)?)))
            .collect();
        for (key, value) in renamed {
            map.insert(key, value);
        }
        Ok(())
    }

    pub fn values(kind: DataKind, map: &mut MapType, ctx: &Conversion<'_>) -> Result<()> {
        for value in map.values_mut() {
            ctx.walk(kind, value)?;
        }
        Ok(())
    }
}
