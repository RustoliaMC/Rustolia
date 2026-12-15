use super::*;
use crate::commands::view::RideResult;
use crate::nbt::Tag;

fn entity(kind: &str) -> team::Arg {
    let key = format!("entity.{}", kind.replace(':', "."));
    let label = kind
        .trim_start_matches("minecraft:")
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
            })
        })
        .collect::<Vec<_>>()
        .join(" ");
    team::Arg(Tag::Compound(team::translation(&key, vec![])), label)
}

pub(super) fn feedback(target: &Target, vehicle: Option<&Target>, result: RideResult) -> Reply {
    let label = target.label();
    match result {
        RideResult::Mounted => translated(
            "commands.ride.mount.success",
            "%s started riding %s",
            [label, vehicle.expect("mount vehicle").label()],
        ),
        RideResult::Dismounted(kind) => translated(
            "commands.ride.dismount.success",
            "%s stopped riding %s",
            [label, entity(kind)],
        ),
        RideResult::Already(kind) => {
            failure(format!("{} is already riding {}", label.1, entity(kind).1))
        }
        RideResult::Loop => failure("Can't mount entity on itself or any of its passengers"),
        RideResult::NotRiding => failure(format!("{} is not riding any vehicle", label.1)),
        RideResult::Player => failure("Players can't be ridden"),
        RideResult::CrossRegion => failure("Cannot mount entities cross-region"),
        RideResult::Missing => missing_entity(),
        RideResult::Failed => match vehicle {
            Some(v) => failure(format!("{} couldn't start riding {}", label.1, v.label().1)),
            None => failure(format!("{} is not riding any vehicle", label.1)),
        },
    }
}
