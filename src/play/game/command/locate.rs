pub(in crate::play) mod biome;

use super::{
    World,
    team::{self, Arg, Reply, string, translation},
};
use crate::nbt::{Compound, Tag};

pub(in crate::play) fn execute(world: &World, name: &str, origin: [i32; 3]) -> Reply {
    let Some(targets) = crate::commands::locate::targets(name) else {
        return team::argument_error(
            "commands.locate.structure.invalid",
            vec![string(name)],
            format!(r#"There is no structure with type "{name}""#),
        );
    };
    let (found, pos) = match world.locate_structure(targets, origin) {
        Ok(Some(result)) => result,
        Ok(None) => {
            return team::argument_error(
                "commands.locate.structure.not_found",
                vec![string(name)],
                format!(r#"Could not find a structure of type "{name}" nearby"#),
            );
        }
        Err(error) => return team::failure(error.to_string()),
    };
    success(name, found, origin, pos, false)
}

fn success(
    name: &str,
    found: &str,
    origin: [i32; 3],
    [x, y, z]: [i32; 3],
    include_y: bool,
) -> Reply {
    let label = if name.starts_with('#') {
        format!("{name} ({found})")
    } else {
        name.to_owned()
    };
    let dx = f64::from(x.wrapping_sub(origin[0]));
    let dz = f64::from(z.wrapping_sub(origin[2]));
    let (distance, y, key) = if include_y {
        let dy = f64::from(y.wrapping_sub(origin[1]));
        let distance = ((dx * dx + dy * dy + dz * dz) as f32).sqrt().floor() as i32;
        (distance, y.to_string(), "commands.locate.biome.success")
    } else {
        (
            (dx.hypot(dz) as f32).floor() as i32,
            "~".to_owned(),
            "commands.locate.structure.success",
        )
    };
    let coordinates = translation(
        "chat.coordinates",
        vec![Tag::Int(x), string(&y), Tag::Int(z)],
    );
    let mut link = translation("chat.square_brackets", vec![Tag::Compound(coordinates)]);
    link.insert("color", string("green"));
    let mut click = Compound::new();
    click.insert("action", string("suggest_command"));
    click.insert("command", string(&format!("/tp @s {x} {y} {z}")));
    link.insert("click_event", Tag::Compound(click));
    let mut hover = Compound::new();
    hover.insert("action", string("show_text"));
    hover.insert(
        "value",
        Tag::Compound(translation("chat.coordinates.tooltip", vec![])),
    );
    link.insert("hover_event", Tag::Compound(hover));
    team::translated(
        key,
        "The nearest %s is at %s (%s blocks away)",
        [
            Arg(string(&label), label),
            Arg(Tag::Compound(link), format!("[{x}, {y}, {z}]")),
            Arg(Tag::Int(distance), distance.to_string()),
        ],
    )
}
