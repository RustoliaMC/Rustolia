//! Dedicated-server settings are shared by every level. Only the idle
//! timeout is a persistent property. Saving starts enabled on each boot.
use super::{
    Roster, World,
    team::{Arg, Reply, failure, string, translated},
};
use crate::{commands::Command, play::time::Time};

pub(in crate::play) fn execute(
    world: &World,
    time: &Time,
    roster: &Roster,
    action: Command,
) -> Reply {
    let limits = roster.limits.clone();
    let apply = move |_: &Time| {
        Ok(match action {
            Command::IdleTimeout(minutes) => {
                limits.set_idle(minutes)?;
                let mut reply = if minutes == 0 {
                    translated(
                        "commands.setidletimeout.success.disabled",
                        "The player idle timeout is now disabled",
                        [],
                    )
                } else {
                    translated(
                        "commands.setidletimeout.success",
                        "The player idle timeout is now %s minute(s)",
                        [text(minutes)],
                    )
                };
                reply.value = minutes;
                reply
            }
            Command::AutoSave(enabled) => match (enabled, limits.change_autosave(enabled)) {
                (true, true) => translated(
                    "commands.save.enabled",
                    "Automatic saving is now enabled",
                    [],
                ),
                (false, true) => translated(
                    "commands.save.disabled",
                    "Automatic saving is now disabled",
                    [],
                ),
                (true, false) => failure("Saving is already turned on"),
                (false, false) => failure("Saving is already turned off"),
            },
            _ => unreachable!(),
        })
    };
    let result = if world.live.owns_global() {
        apply(time)
    } else if world.live.on_tick_owner() {
        return failure("Cannot wait for a global command on a tick owner");
    } else {
        time.on_global(world, apply)
    };
    result.unwrap_or_else(|e| failure(e.to_string()))
}

fn text(value: impl ToString) -> Arg {
    let text = value.to_string();
    Arg(string(&text), text)
}

/// Fixed build and pack fields come from the pinned server's version.json.
pub(in crate::play) fn version() -> [Reply; 11] {
    let protocol = crate::protocol::VERSION;
    [
        Reply::plain(crate::canvas_runtime::util::version::rustolia_version_line()),
        translated("commands.version.header", "Server version info:", []),
        translated("commands.version.id", "id = %s", [text("26.3")]),
        translated("commands.version.name", "name = %s", [text("26.3")]),
        translated(
            "commands.version.data",
            "data = %s",
            [text(crate::chunk::DATA_VERSION)],
        ),
        translated("commands.version.series", "series = %s", [text("main")]),
        translated(
            "commands.version.protocol",
            "protocol = %s (%s)",
            [text(protocol), text(format!("{protocol:#x}"))],
        ),
        translated(
            "commands.version.build_time",
            "build_time = %s",
            [text("Tue Sep 15 11:20:48 UTC 2026")],
        ),
        translated(
            "commands.version.pack.resource",
            "pack_resource = %s",
            [text("97.1")],
        ),
        translated(
            "commands.version.pack.data",
            "pack_data = %s",
            [text("121.0")],
        ),
        translated("commands.version.stable.yes", "stable = yes", []),
    ]
}

#[test]
fn live_version_reports_rustolia_and_keeps_vanilla_fields() {
    let [
        brand,
        header,
        id,
        name,
        data,
        series,
        protocol,
        time,
        resource,
        pack,
        stable,
    ] = version();
    assert_eq!(
        brand.console().unwrap(),
        "Rustolia (Canvas 26.3 implementation, Minecraft 26.3, Protocol 777)"
    );
    assert_eq!(
        [
            header, id, name, data, series, protocol, time, resource, pack, stable
        ]
        .map(|reply| reply.console().unwrap()),
        [
            "Server version info:",
            "id = 26.3",
            "name = 26.3",
            "data = 5023",
            "series = main",
            "protocol = 777 (0x309)",
            "build_time = Tue Sep 15 11:20:48 UTC 2026",
            "pack_resource = 97.1",
            "pack_data = 121.0",
            "stable = yes",
        ]
    );
}
