use super::ensure_namespaced;
use super::namespaced_schema::identifier_parts;

mod item_names;

/// The field and string operations needed by the legacy hooks.
///
/// Implementations should preserve a value when a field operation is
/// unsupported and distinguish a missing field from a present non-string value.
pub trait SchemaValue: Sized {
    fn field(&self, name: &str) -> Option<&Self>;
    fn field_mut(&mut self, name: &str) -> Option<&mut Self>;
    fn as_string(&self) -> Option<&str>;
    fn from_string(value: &str) -> Self;
    fn from_fields<const N: usize>(fields: [(&str, Self); N]) -> Self;
    fn set_field(&mut self, name: &str, value: Self);
    fn remove_field(&mut self, name: &str);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookWarning {
    UnresolvedBlockEntity { item_id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemaHook {
    Identity,
    AddItemNamesV99,
    AddItemNamesV704,
    AddItemNamesV705,
    UnpackObjectiveId,
    RepackObjectiveId,
}

impl SchemaHook {
    /// Runs the hook in place and returns any warning produced by Canvas.
    pub fn apply(self, value: &mut impl SchemaValue) -> Option<HookWarning> {
        match self {
            Self::Identity => {}
            Self::AddItemNamesV99 | Self::AddItemNamesV704 | Self::AddItemNamesV705 => {
                return self.add_item_names(value);
            }
            Self::UnpackObjectiveId => unpack_objective_id(value),
            Self::RepackObjectiveId => repack_objective_id(value),
        }
        None
    }

    fn add_item_names(self, value: &mut impl SchemaValue) -> Option<HookWarning> {
        let item = value.field("id").and_then(SchemaValue::as_string);
        let block_item = ensure_namespaced(item.unwrap_or("minecraft:air"));
        let block_id = if self == Self::AddItemNamesV99 {
            item_names::v99_block_entity(&block_item)
        } else {
            item_names::v704_block_entity(&block_item)
        };
        let entity_item = ensure_namespaced(item.unwrap_or_default());
        let entity_id = if self == Self::AddItemNamesV705 {
            item_names::v705_entity(&entity_item)
        } else {
            item_names::v99_entity(&entity_item)
        };
        let warning = (block_id.is_none()
            && block_item != "minecraft:air"
            && value
                .field("tag")
                .and_then(|tag| tag.field("BlockEntityTag"))
                .is_some())
        .then(|| HookWarning::UnresolvedBlockEntity {
            item_id: block_item.into_owned(),
        });

        let tag = value.field_mut("tag")?;
        if let (Some(block_id), Some(block)) = (block_id, tag.field_mut("BlockEntityTag")) {
            set_string(block, "id", block_id);
        }
        if let (Some(entity_id), Some(entity)) = (entity_id, tag.field_mut("EntityTag"))
            && entity.field("id").is_none()
        {
            set_string(entity, "id", entity_id);
        }
        warning
    }
}

const SPECIAL_OBJECTIVE_MARKER: &str = "_special";

fn unpack_objective_id<T: SchemaValue>(value: &mut T) {
    let Some(name) = value.field("CriteriaName").and_then(SchemaValue::as_string) else {
        return;
    };
    let (stat_type, stat_id) = name
        .split_once(':')
        .and_then(|(stat_type, stat_id)| {
            Some((
                identifier_parts(stat_type, '.')?,
                identifier_parts(stat_id, '.')?,
            ))
        })
        .map_or_else(
            || (SPECIAL_OBJECTIVE_MARKER.to_owned(), name.to_owned()),
            |((type_ns, type_path), (id_ns, id_path))| {
                (
                    format!("{type_ns}:{type_path}"),
                    format!("{id_ns}:{id_path}"),
                )
            },
        );
    value.set_field(
        "CriteriaType",
        T::from_fields([
            ("type", T::from_string(&stat_type)),
            ("id", T::from_string(&stat_id)),
        ]),
    );
}

fn repack_objective_id(value: &mut impl SchemaValue) {
    let Some(criterion) = value.field("CriteriaType") else {
        return;
    };
    let (Some(stat_type), Some(stat_id)) = (
        criterion.field("type").and_then(SchemaValue::as_string),
        criterion.field("id").and_then(SchemaValue::as_string),
    ) else {
        return;
    };
    let name = if stat_type == SPECIAL_OBJECTIVE_MARKER {
        stat_id.to_owned()
    } else {
        format!(
            "{}:{}",
            pack_namespaced_with_dot(stat_type),
            pack_namespaced_with_dot(stat_id)
        )
    };
    set_string(value, "CriteriaName", &name);
    value.remove_field("CriteriaType");
}

fn set_string<T: SchemaValue>(value: &mut T, field: &str, string: &str) {
    value.set_field(field, T::from_string(string));
}

/// Packs a valid identifier into the dotted form used by legacy statistics.
pub fn pack_namespaced_with_dot(location: &str) -> String {
    identifier_parts(location, ':').map_or_else(
        || location.to_owned(),
        |(namespace, path)| format!("{namespace}.{path}"),
    )
}
