//! Dedicated-server settings are shared by every level. Only the idle
//! timeout is a persistent property. Saving starts enabled on each boot.
use super::{
    Roster, Session, World,
    team::{Arg, Reply, failure, string, translated},
};
use crate::{
    commands::Command,
    play::{LocalServer, PlayerEntities, SaveAllSink, dimensions::Worlds, time::Time},
};
use std::{
    collections::HashMap,
    io,
    sync::{
        Arc, LazyLock, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

struct PlayerSaveHost {
    server: Weak<LocalServer>,
    autosave_pearls: bool,
    active: Arc<AtomicBool>,
}

static SAVE_HOSTS: LazyLock<Mutex<HashMap<usize, PlayerSaveHost>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn world_key(worlds: &Worlds) -> usize {
    std::ptr::from_ref(worlds) as usize
}

struct SaveHostRegistration(usize);

impl Drop for SaveHostRegistration {
    fn drop(&mut self) {
        SAVE_HOSTS.lock().unwrap().remove(&self.0);
    }
}

impl LocalServer {
    /// Expose the host's checkpoint to native player commands while the
    /// server runs. Return ownership to the host for normal shutdown.
    pub fn with_player_saves<T>(
        self,
        autosave_pearls: bool,
        run: impl FnOnce(&Self) -> T,
    ) -> (Self, T) {
        let server = Arc::new(self);
        let key = world_key(&server.worlds);
        SAVE_HOSTS.lock().unwrap().insert(
            key,
            PlayerSaveHost {
                server: Arc::downgrade(&server),
                autosave_pearls,
                active: Arc::default(),
            },
        );
        let registration = SaveHostRegistration(key);
        let result = run(&server);
        drop(registration);
        // Command dispatch retains a strong reference only under SAVE_HOSTS.
        (
            Arc::into_inner(server).expect("player save host released"),
            result,
        )
    }
}

pub(super) fn player_saves_enabled(worlds: Option<&Worlds>) -> bool {
    worlds.is_some_and(|worlds| SAVE_HOSTS.lock().unwrap().contains_key(&world_key(worlds)))
}

pub(super) fn save_all(session: &mut Session<'_>, flush: bool) -> io::Result<()> {
    let started = {
        let hosts = SAVE_HOSTS.lock().unwrap();
        session
            .worlds
            .and_then(|worlds| hosts.get(&world_key(worlds)))
            .and_then(|host| {
                let server = host.server.upgrade()?;
                if host.active.swap(true, Ordering::AcqRel) {
                    return None;
                }
                let sink = PlayerSaveFeedback {
                    players: session.slot.roster.entities(),
                    player: session.slot.id,
                    feedback: session.level_time.rules().send_command_feedback,
                    reported: false,
                    active: host.active.clone(),
                };
                // The save worker owns its context, and the player loop sends
                // queued feedback after this command returns.
                drop(server.save_all_async(flush, host.autosave_pearls, sink));
                Some(())
            })
    };
    if started.is_some() {
        session.success("Saving the game (this may take a moment!)")
    } else {
        session.command_reply(failure(
            "A save is already in progress or the server is stopping",
        ))
    }
}

struct PlayerSaveFeedback {
    players: PlayerEntities,
    player: i32,
    feedback: bool,
    reported: bool,
    active: Arc<AtomicBool>,
}

impl PlayerSaveFeedback {
    fn report(&mut self, message: &str) {
        if !self.reported {
            self.reported = true;
            let _ = self
                .players
                .plugin_messages(self.player, vec![message.into()]);
        }
    }
}

impl SaveAllSink for PlayerSaveFeedback {
    fn message(&mut self, message: &str) {
        if message == "Saved the game" {
            if self.feedback {
                self.report(message);
            }
            self.reported = true;
        }
    }

    fn failure(&mut self, message: &str, error: &io::Error) {
        eprintln!("{message}: {error}");
        self.report(message);
    }
}

impl Drop for PlayerSaveFeedback {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
    }
}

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
