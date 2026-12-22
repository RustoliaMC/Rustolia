//! Both spawn commands resolve coordinates and rotation against the command
//! source. Only personal spawn defers checking the destination until death.
use super::{Player, Roster, Session, World, team, time};
use crate::nbt::{Compound, Tag};
use crate::player_data::RespawnConfig;
use std::io;

fn position_args(dimension: &str, [x, y, z]: [i32; 3], [yaw, pitch]: [f32; 2]) -> Vec<Tag> {
    vec![
        Tag::Int(x),
        Tag::Int(y),
        Tag::Int(z),
        Tag::Float(yaw.to_bits()),
        Tag::Float(pitch.to_bits()),
        Tag::String(dimension.into()),
    ]
}

pub(super) fn world_feedback(dimension: &str, pos: [i32; 3], rotation: [f32; 2]) -> Tag {
    let mut component = Compound::new();
    component.insert(
        "translate",
        Tag::String("commands.setworldspawn.success".into()),
    );
    component.insert("with", Tag::List(position_args(dimension, pos, rotation)));
    Tag::Compound(component)
}

pub(in crate::play) fn run(
    time: &time::Time,
    world: &World,
    roster: &Roster,
    sender: Option<i32>,
    target: Option<&[super::targets::Target]>,
    pos: [i32; 3],
    rotation: [f32; 2],
) -> io::Result<(String, Tag)> {
    if sender.is_none() && target.is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "A player is required to run this command here",
        ));
    }
    if !rotation.into_iter().all(f32::is_finite) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid spawn rotation",
        ));
    }
    let dimension = world.dimension().id();
    let names = roster.set_selected_spawnpoint(
        &world.live,
        sender,
        target.unwrap_or_default(),
        RespawnConfig {
            dimension: dimension.into(),
            pos,
            rotation,
            forced: true,
        },
    )?;
    let (kind, who, label) = if let [name] = names.as_slice() {
        let (tag, display) = team::player_label(name, time.teams().by_member(name));
        ("single", tag, display)
    } else {
        (
            "multiple",
            Tag::Int(names.len() as i32),
            format!("{} players", names.len()),
        )
    };
    let [x, y, z] = pos;
    let [yaw, pitch] = rotation;
    let mut component = Compound::new();
    component.insert(
        "translate",
        Tag::String(format!("commands.spawnpoint.success.{kind}").into()),
    );
    let mut args = position_args(dimension, pos, rotation);
    args.push(who);
    component.insert("with", Tag::List(args));
    let text =
        format!("Set spawn point to {x}, {y}, {z} [{yaw:?}, {pitch:?}] in {dimension} for {label}");
    Ok((text, Tag::Compound(component)))
}

pub(super) fn missing_player() -> Tag {
    let mut message = Compound::new();
    message.insert(
        "translate",
        Tag::String("argument.entity.notfound.player".into()),
    );
    let mut fields = Compound::new();
    fields.insert("text", Tag::String("".into()));
    fields.insert("color", Tag::String("red".into()));
    fields.insert("extra", Tag::List(vec![Tag::Compound(message)]));
    Tag::Compound(fields)
}

pub(in crate::play) enum Change {
    Personal(Option<Vec<super::targets::Target>>, [i32; 3], [f32; 2]),
    World([i32; 3], [f32; 2]),
}

impl Change {
    pub(super) fn apply(
        self,
        player: &mut Player,
        world: &World,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let feedback = world
            .time
            .as_ref()
            .unwrap_or(session.time)
            .rules()
            .send_command_feedback;
        match self {
            Self::World(pos, rotation) => {
                let spawn = match world.set_spawn(pos, rotation) {
                    Ok(spawn) => spawn,
                    Err(error) if error.kind() == io::ErrorKind::InvalidInput => {
                        return session.message(&error.to_string());
                    }
                    Err(_) => return session.message("Could not update the world spawn"),
                };
                session.sync_spawn()?;
                if feedback {
                    session.system_message(world_feedback(
                        world.dimension().id(),
                        pos,
                        spawn.rotation,
                    ))?;
                }
                Ok(())
            }
            Self::Personal(target, pos, rotation) => {
                let result = run(
                    session.time,
                    world,
                    &session.slot.roster,
                    Some(session.slot.id),
                    target.as_deref(),
                    pos,
                    rotation,
                );
                session
                    .slot
                    .receive_spawnpoint(&mut player.life.respawn, false);
                match result {
                    Ok((_, component)) if feedback => session.system_message(component),
                    Ok(_) => Ok(()),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        session.system_message(missing_player())
                    }
                    Err(error) => session.message(&error.to_string()),
                }
            }
        }
    }

    pub(in crate::play) fn console(
        self,
        time: &time::Time,
        world: &World,
        roster: &Roster,
    ) -> io::Result<String> {
        match self {
            Self::World(pos, rotation) => {
                let spawn = world.set_spawn(pos, rotation)?;
                let [x, y, z] = pos;
                // SetWorldSpawnCommand uses the legacy success key. Its
                // English translation displays only the first four arguments.
                Ok(format!(
                    "Set the world spawn point to {x}, {y}, {z} [{:?}]",
                    spawn.rotation[0]
                ))
            }
            Self::Personal(target, pos, rotation) => {
                run(time, world, roster, None, target.as_deref(), pos, rotation)
                    .map(|(text, _)| text)
            }
        }
    }
}
