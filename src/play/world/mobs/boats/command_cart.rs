//! Activator rails enqueue commands for the command worker. The region owner
//! never waits for a command that could dispatch back to the same region.
use super::*;
use crate::nbt::{Compound, Tag};
use std::sync::Weak;

pub(in crate::play::world::mobs) const COMMAND_FIELDS: &[&str] = &[
    "Command",
    "SuccessCount",
    "LastOutput",
    "TrackOutput",
    "CustomName",
    "UpdateLastExecution",
    "LastExecution",
];

#[derive(Debug)]
pub(super) struct CommandCart {
    data: Compound,
    last_activated: i32,
    next: u64,
    completed: u64,
}

impl Default for CommandCart {
    fn default() -> Self {
        let mut data = Compound::new();
        data.insert("Command", Tag::String("".into()));
        data.insert("SuccessCount", Tag::Int(0));
        data.insert("TrackOutput", Tag::Byte(1));
        data.insert("UpdateLastExecution", Tag::Byte(1));
        Self {
            data,
            last_activated: 0,
            next: 0,
            completed: 0,
        }
    }
}

#[derive(Default, PartialEq)]
pub(in crate::play) struct CommandMetadata {
    pub command: Option<Arc<str>>,
    pub output: Option<Arc<[u8]>>,
    pub name: Option<Arc<[u8]>>,
}

pub(in crate::play) struct CartCommand {
    pub position: [f64; 3],
    pub rotation: [f32; 2],
    pub input: String,
    pub name: String,
    sequence: u64,
    target: Weak<Mutex<CommandCart>>,
}

impl CartCommand {
    pub(in crate::play) fn live(&self) -> bool {
        self.target.strong_count() != 0
    }

    pub(in crate::play) fn finish(self, result: io::Result<String>, feedback: bool) {
        let Some(target) = self.target.upgrade() else {
            return;
        };
        let mut target = target.lock().unwrap();
        if target.completed >= self.sequence {
            return;
        }
        target.completed = self.sequence;
        let success = result.is_ok();
        target
            .data
            .insert("SuccessCount", Tag::Int(i32::from(success)));
        target.data.remove("LastOutput");
        if target.data.get("TrackOutput") != Some(&Tag::Byte(0)) && (!success || feedback) {
            let output = result.unwrap_or_else(|_| "Command failed".to_owned());
            target.data.insert("LastOutput", Tag::String(output.into()));
        }
    }
}

impl CommandCart {
    fn activate(&mut self, ticks: i32, time: i64, enabled: bool) -> Option<(u64, String, String)> {
        if ticks.saturating_sub(self.last_activated) < 4 {
            return None;
        }
        self.last_activated = ticks;
        if self.data.get("LastExecution") == Some(&Tag::Long(time)) {
            return None;
        }
        if self.data.get("UpdateLastExecution") != Some(&Tag::Byte(0)) {
            self.data.insert("LastExecution", Tag::Long(time));
        }
        let Some(Tag::String(command)) = self.data.get("Command") else {
            return None;
        };
        let input = command.to_string_lossy();
        if input.eq_ignore_ascii_case("Searge") {
            self.data.insert("SuccessCount", Tag::Int(1));
            self.data
                .insert("LastOutput", Tag::String("#itzlipofutzli".into()));
            return None;
        }
        if !enabled || input.is_empty() {
            self.data.insert("SuccessCount", Tag::Int(0));
            return None;
        }
        let name = self
            .data
            .get("CustomName")
            .and_then(|tag| crate::chat::ComponentSerialization::from_nbt(tag).ok())
            .map_or_else(|| "@".to_owned(), |component| component.get_string());
        self.next += 1;
        Some((self.next, input, name))
    }
}

impl Boat {
    pub(in crate::play) const COMMAND_CART: &'static str = "minecraft:command_block_minecart";

    pub(in crate::play::world::mobs) fn load_command_cart(
        &mut self,
        fields: &mut Compound,
    ) -> io::Result<()> {
        let Some(cart) = &mut self.command_cart else {
            return Ok(());
        };
        let mut state = CommandCart::default();
        for &key in COMMAND_FIELDS {
            if let Some(value) = fields.remove(key) {
                let valid = match key {
                    "Command" => matches!(&value, Tag::String(s) if s.as_utf16().len() <= 32_767),
                    "SuccessCount" => matches!(value, Tag::Int(_)),
                    "LastOutput" | "CustomName" => {
                        displays::component(&value)?;
                        true
                    }
                    "TrackOutput" | "UpdateLastExecution" => matches!(value, Tag::Byte(0 | 1)),
                    "LastExecution" => matches!(value, Tag::Long(_)),
                    _ => unreachable!(),
                };
                if !valid {
                    return Err(invalid("invalid command minecart field"));
                }
                state.data.insert(key, value);
            }
        }
        {
            let previous = cart.lock().unwrap();
            if previous.data == state.data {
                return Ok(());
            }
            state.last_activated = previous.last_activated;
        }
        *cart = Arc::new(Mutex::new(state));
        Ok(())
    }

    pub(in crate::play::world::mobs) fn save_command_cart(&self, fields: &mut Compound) {
        if let Some(cart) = &self.command_cart {
            for (key, value) in cart.lock().unwrap().data.iter() {
                fields.insert(key.clone(), value.clone());
            }
        }
    }

    pub(super) fn set_placement_name(&mut self, name: Option<Arc<str>>) {
        if let Some(cart) = &self.command_cart {
            if let Some(name) = name {
                cart.lock()
                    .unwrap()
                    .data
                    .insert("CustomName", Tag::String(name.as_ref().into()));
            }
        } else {
            self.name = name;
        }
    }

    pub(in crate::play) fn command_metadata(&self) -> CommandMetadata {
        let Some(cart) = &self.command_cart else {
            return CommandMetadata::default();
        };
        let cart = cart.lock().unwrap();
        let command = match cart.data.get("Command") {
            Some(Tag::String(value)) if *value != "" => Some(value.to_string_lossy().into()),
            _ => None,
        };
        let component = |key| {
            cart.data
                .get(key)
                .filter(|tag| !matches!(tag, Tag::String(value) if *value == ""))
                .and_then(|tag| crate::nbt::write_network(tag).ok())
                .map(Arc::from)
        };
        CommandMetadata {
            command,
            output: component("LastOutput"),
            name: component("CustomName"),
        }
    }

    pub(super) fn activate_command(&self, sim: &Simulation) {
        let Some(cart) = &self.command_cart else {
            return;
        };
        let Some((sequence, input, name)) = cart.lock().unwrap().activate(
            self.ticks,
            sim.clock.game_time(),
            sim.clock.rules().command_blocks_work,
        ) else {
            return;
        };
        sim.cart_commands.lock().unwrap().push(CartCommand {
            sequence,
            input,
            name,
            target: Arc::downgrade(cart),
            position: self.pose.pos,
            rotation: self.pose.rotation,
        });
    }
}

impl World {
    pub(in crate::play) fn take_cart_commands(&self) -> Vec<CartCommand> {
        self.mobs.get().map_or_else(Vec::new, |sim| {
            std::mem::take(&mut *sim.cart_commands.lock().unwrap())
        })
    }
}

#[test]
fn command_minecart_activates_every_four_ticks() {
    let mut cart = CommandCart::default();
    cart.data
        .insert("Command", Tag::String("say running".into()));
    let activations: Vec<_> = (1..=15)
        .filter_map(|tick| {
            cart.activate(tick, i64::from(tick), true)
                .map(|run| (tick, run))
        })
        .collect();
    assert_eq!(
        activations
            .iter()
            .map(|(tick, _)| *tick)
            .collect::<Vec<_>>(),
        [4, 8, 12]
    );
    assert_eq!(activations[1].1.1, "say running");
    assert_eq!(cart.data.get("LastExecution"), Some(&Tag::Long(12)));
    assert!(cart.activate(16, 12, true).is_none());
    assert!(cart.activate(20, 20, false).is_none());
    assert_eq!(cart.data.get("SuccessCount"), Some(&Tag::Int(0)));
}

#[test]
fn command_minecart_tracks_dispatch_result() {
    let target = Arc::new(Mutex::new(CommandCart::default()));
    let command = |sequence| CartCommand {
        position: [0.; 3],
        rotation: [0.; 2],
        input: "say example".into(),
        name: "@".into(),
        sequence,
        target: Arc::downgrade(&target),
    };
    command(1).finish(Ok("example".to_owned()), true);
    let get = |key| target.lock().unwrap().data.get(key).cloned();
    assert_eq!(get("SuccessCount"), Some(Tag::Int(1)));
    assert_eq!(get("LastOutput"), Some(Tag::String("example".into())));
    target
        .lock()
        .unwrap()
        .data
        .insert("TrackOutput", Tag::Byte(0));
    command(2).finish(Ok("hidden".to_owned()), true);
    assert_eq!(get("SuccessCount"), Some(Tag::Int(1)));
    assert_eq!(get("LastOutput"), None);
}

impl Boat {
    pub(super) fn command_success(&self) -> u8 {
        self.command_cart.as_ref().map_or(0, |cart| {
            match cart.lock().unwrap().data.get("SuccessCount") {
                Some(Tag::Int(n)) => (*n).clamp(0, 15) as u8,
                _ => 0,
            }
        })
    }
}
