use super::{
    Command, CommandError, RegistrySnapshot, UNKNOWN, coordinates, data::Selector, numeric, summon,
};

pub(super) const REGISTRY: &str = "minecraft:damage_type";
// Builtin keys have stable lifetimes throughout player and mob damage handling.
pub(super) const TYPES: &[&str] = &[
    "minecraft:in_fire",
    "minecraft:campfire",
    "minecraft:lightning_bolt",
    "minecraft:on_fire",
    "minecraft:lava",
    "minecraft:hot_floor",
    "minecraft:sulfur_cube_hot",
    "minecraft:in_wall",
    "minecraft:cramming",
    "minecraft:drown",
    "minecraft:starve",
    "minecraft:cactus",
    "minecraft:fall",
    "minecraft:ender_pearl",
    "minecraft:fly_into_wall",
    "minecraft:out_of_world",
    "minecraft:generic",
    "minecraft:magic",
    "minecraft:wither",
    "minecraft:dragon_breath",
    "minecraft:dry_out",
    "minecraft:sweet_berry_bush",
    "minecraft:freeze",
    "minecraft:stalagmite",
    "minecraft:falling_block",
    "minecraft:falling_anvil",
    "minecraft:falling_stalactite",
    "minecraft:sting",
    "minecraft:mob_attack",
    "minecraft:mob_attack_no_aggro",
    "minecraft:player_attack",
    "minecraft:spear",
    "minecraft:arrow",
    "minecraft:trident",
    "minecraft:mob_projectile",
    "minecraft:spit",
    "minecraft:wind_charge",
    "minecraft:fireworks",
    "minecraft:fireball",
    "minecraft:unattributed_fireball",
    "minecraft:wither_skull",
    "minecraft:thrown",
    "minecraft:indirect_magic",
    "minecraft:thorns",
    "minecraft:explosion",
    "minecraft:player_explosion",
    "minecraft:sonic_boom",
    "minecraft:bad_respawn_point",
    "minecraft:outside_border",
    "minecraft:generic_kill",
    "minecraft:mace_smash",
];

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
            TYPES
                .iter()
                .copied()
                .find(|id| {
                    (*id == key || id.strip_prefix("minecraft:") == Some(key))
                        && registry.id(REGISTRY, id).is_some()
                })
                .ok_or(CommandError("Unknown damage type"))?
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
