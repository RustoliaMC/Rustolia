//! ColumnPosArgument uses integer absolute coordinates, fractional
//! relative offsets and no centering. Resolve after execute redirections.
use super::{CommandError, UNKNOWN, coordinates};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Column {
    values: [f64; 2],
    relative: [bool; 2],
}

impl Column {
    fn parse(x: &str, z: &str) -> Result<Self, CommandError> {
        let ([a, _, b], _) = coordinates(&format!("{x} 0 {z}"), [0.; 3], true)?;
        Ok(Self {
            values: [a, b],
            relative: [x.starts_with('~'), z.starts_with('~')],
        })
    }

    pub(crate) fn resolve(self, [x, _, z]: [f64; 3]) -> [i32; 2] {
        std::array::from_fn(|i| {
            let origin = if self.relative[i] { [x, z][i] } else { 0. };
            (origin + self.values[i]).floor() as i32
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ForceLoad {
    List,
    Query(Column),
    Clear,
    Change { add: bool, from: Column, to: Column },
}

pub(super) fn parse(args: &str) -> Result<ForceLoad, CommandError> {
    let fields = args.split(' ').collect::<Vec<_>>();
    Ok(match fields.as_slice() {
        ["query"] => ForceLoad::List,
        ["query", x, z] => ForceLoad::Query(Column::parse(x, z)?),
        ["remove", "all"] => ForceLoad::Clear,
        [operation @ ("add" | "remove"), x, z, rest @ ..] => {
            let from = Column::parse(x, z)?;
            let to = match rest {
                [] => from,
                [x, z] => Column::parse(x, z)?,
                _ => return Err(UNKNOWN),
            };
            ForceLoad::Change {
                add: *operation == "add",
                from,
                to,
            }
        }
        _ => return Err(UNKNOWN),
    })
}
