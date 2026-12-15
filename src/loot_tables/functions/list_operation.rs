use crate::loot_tables::codec::{Fields, decode, invalid, list, string};
use serde_json::Value;
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListOperation {
    ReplaceAll,
    ReplaceSection { offset: usize, size: Option<usize> },
    Insert { offset: usize },
    Append,
}

impl ListOperation {
    pub const UNLIMITED: usize = i32::MAX as usize;

    pub fn from_json(value: &Value, limit: usize) -> io::Result<Self> {
        let fields = Fields::new(value)?;
        let offset = || {
            fields
                .optional("offset", nonnegative)
                .map(Option::unwrap_or_default)
        };
        Ok(match string(fields.required("mode")?)? {
            "replace_all" => Self::ReplaceAll,
            "append" => Self::Append,
            "insert" => Self::Insert { offset: offset()? },
            "replace_section" => {
                let size = fields.optional("size", nonnegative)?;
                if size.is_some_and(|size| size > limit) {
                    return Err(invalid("section size exceeds list limit"));
                }
                Self::ReplaceSection {
                    offset: offset()?,
                    size,
                }
            }
            mode => return Err(invalid(format!("unknown list operation {mode}"))),
        })
    }

    pub fn apply<T: Clone>(self, original: &[T], replacement: &[T], limit: usize) -> Vec<T> {
        let (offset, remove) = match self {
            Self::ReplaceAll => return replacement.to_vec(),
            Self::Append => (original.len(), 0),
            Self::Insert { offset } => (offset, 0),
            Self::ReplaceSection { offset, size } => (offset, size.unwrap_or(replacement.len())),
        };
        if offset > original.len() {
            return original.to_vec();
        }
        let resume = offset.saturating_add(remove).min(original.len());
        if offset
            .saturating_add(replacement.len())
            .saturating_add(original.len() - resume)
            > limit
        {
            return original.to_vec();
        }
        [&original[..offset], replacement, &original[resume..]].concat()
    }
}

fn nonnegative(value: &Value) -> io::Result<usize> {
    usize::try_from(decode::<i32>(value)?).map_err(invalid)
}

#[derive(Clone, Debug)]
pub struct StandAlone<T> {
    pub values: Vec<T>,
    pub operation: ListOperation,
}

impl<T> StandAlone<T> {
    pub fn from_json(
        value: &Value,
        limit: usize,
        element: impl Fn(&Value) -> io::Result<T>,
    ) -> io::Result<Self> {
        let values = list(Fields::new(value)?.required("values")?, element)?;
        if values.len() > limit {
            return Err(invalid("replacement exceeds list limit"));
        }
        Ok(Self {
            values,
            operation: ListOperation::from_json(value, limit)?,
        })
    }
}
