use super::{
    Command, CommandError, RegistrySnapshot, UNKNOWN, coordinates, data::Selector, numeric, summon,
};

pub(super) const REGISTRY: &str = "minecraft:damage_type";
// Damage events and combat history retain static keys after the command
// and registry snapshot are dropped. Intern only validated registry entries,
// once per distinct name, never raw command input.
fn damage_key(registry: &RegistrySnapshot, key: &str) -> Option<&'static str> {
    use std::{
        collections::HashSet,
        sync::{LazyLock, Mutex},
    };
    static KEYS: LazyLock<Mutex<HashSet<&'static str>>> = LazyLock::new(Default::default);
    let key = crate::data_core::Identifier::parse(key).ok()?.to_string();
    let name = registry.name(REGISTRY, registry.id(REGISTRY, &key)?)?;
    let mut keys = KEYS.lock().unwrap();
    if let Some(key) = keys.get(name) {
        return Some(*key);
    }
    let key: &'static str = name.to_owned().leak();
    keys.insert(key);
    Some(key)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Harm {
    pub(crate) targets: Selector,
    pub(crate) kill: bool,
    pub(crate) amount: f32,
    pub(crate) kind: &'static str,
    pub(crate) direct: Option<Selector>,
    pub(crate) cause: Option<Selector>,
    position: Option<[f64; 3]>,
    local: Option<[f64; 3]>,
}

impl Harm {
    pub(crate) fn position(&self, rotation: [f32; 2]) -> Option<[f64; 3]> {
        let pos = self.position?;
        Some(match self.local {
            None => pos,
            Some(local) => summon::local_position(pos, rotation, local),
        })
    }
}

fn word<'a>(args: &mut &'a str) -> &'a str {
    let (key, rest) = args.split_once(' ').unwrap_or((*args, ""));
    *args = rest.trim_start_matches(' ');
    key
}

pub(super) fn parse(
    mut args: &str,
    kill: bool,
    origin: [f64; 3],
    registry: &RegistrySnapshot,
) -> Result<Command, CommandError> {
    args = args.trim_start_matches(' ');
    let targets = if kill && args.is_empty() {
        Selector::SelfPlayer
    } else {
        Selector::read_entities(&mut args, kill).map_err(|_| UNKNOWN)?
    };
    let mut request = Harm {
        targets,
        kill,
        amount: f32::MAX,
        kind: "minecraft:generic_kill",
        position: None,
        local: None,
        direct: None,
        cause: None,
    };
    if !kill {
        let raw = word(&mut args);
        request.amount = raw
            .parse::<f32>()
            .ok()
            .filter(|a| raw.chars().all(numeric) && a.is_finite() && *a >= 0.)
            .ok_or(UNKNOWN)?;
        request.kind = if args.is_empty() {
            "minecraft:generic"
        } else {
            let key = word(&mut args);
            damage_key(registry, key).ok_or(CommandError("Unknown damage type"))?
        };
        if !args.is_empty() {
            match word(&mut args) {
                "at" if args.starts_with('^') => {
                    let (offset, rest) = summon::local(args)?;
                    request.position = Some(origin);
                    request.local = Some(offset);
                    args = rest;
                }
                "at" => {
                    let (pos, rest) = coordinates(args, origin, false)?;
                    request.position = Some(pos);
                    args = rest;
                }
                "by" => {
                    request.direct = Some(Selector::read(&mut args).map_err(|_| UNKNOWN)?);
                    if !args.is_empty() {
                        if word(&mut args) != "from" {
                            return Err(UNKNOWN);
                        }
                        request.cause = Some(Selector::read(&mut args).map_err(|_| UNKNOWN)?);
                    }
                }
                _ => return Err(UNKNOWN),
            }
        }
    }
    if !args.is_empty() {
        return Err(UNKNOWN);
    }
    Ok(Command::Harm(Box::new(request)))
}
