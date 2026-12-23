//! Game-master commands and settings for the local world. The packet
//! dispatcher applies the same operator level as the command tree.
use super::*;
use crate::gamerules::{GameRules, Rule, Value};
use crate::nbt::{Compound, Tag};

#[derive(Clone, Copy)]
pub(super) struct ClientFlags {
    reduced_debug: bool,
    immediate_respawn: bool,
    pub(super) limited_crafting: bool,
}

impl From<GameRules> for ClientFlags {
    fn from(values: GameRules) -> Self {
        Self {
            reduced_debug: values.reduced_debug_info,
            immediate_respawn: values.immediate_respawn,
            limited_crafting: values.limited_crafting,
        }
    }
}

impl ClientFlags {
    pub(super) fn login(self) -> [u8; 3] {
        [
            self.reduced_debug as u8,
            (!self.immediate_respawn) as u8,
            self.limited_crafting as u8,
        ]
    }
}

fn decode_updates(mut input: &[u8]) -> io::Result<Option<Vec<(Rule, Value)>>> {
    let length = varint(&mut input, 5)?;
    if length > 128 {
        return Ok(None);
    }
    let mut changed = Vec::with_capacity(length as usize);
    for _ in 0..length {
        let name = crate::protocol::read_string(&mut input, 32767)?;
        let text = crate::protocol::read_string(&mut input, 32767)?;
        // ServerGamePacketListenerImpl ignores unknown IDs and unparseable
        // values independently. Decode the complete frame before applying it.
        if let Some(rule) = Rule::by_id(name)
            && let Ok(value) = rule.parse(text)
        {
            changed.push((rule, value));
        }
    }
    end(input)?;
    Ok(Some(changed))
}

impl Session<'_> {
    fn rule_owner(&self) -> &World {
        self.worlds
            .map_or(self.world, |levels| levels.primary().as_ref())
    }

    pub(super) fn send_rules(&mut self) -> io::Result<()> {
        let values = self.level_time.rules();
        let mut bytes = Vec::new();
        put_varint(&mut bytes, Rule::ALL.len());
        for &rule in Rule::ALL {
            put_string(&mut bytes, rule.identifier());
            put_string(&mut bytes, &values.get(rule).to_string());
        }
        self.conn.send(40, &bytes)
    }

    pub(super) fn set_rules(&mut self, input: &[u8]) -> io::Result<()> {
        let Some(changes) = decode_updates(input)? else {
            self.packet_diagnostics
                .rejected(PacketOutcome::Resync, "too many game rule updates");
            return self.send_rules();
        };
        if !changes.is_empty() {
            self.level_time
                .edit_rules(self.rule_owner(), self.slot.id, changes, false)?;
            self.sync_time()?;
        }
        Ok(())
    }

    pub(super) fn game_rule_command(&mut self, rule: Rule, new: Option<Value>) -> io::Result<()> {
        let changes = new.map(|value| (rule, value)).into_iter().collect();
        let previous =
            self.level_time
                .edit_rules(self.rule_owner(), self.slot.id, changes, true)?;
        let old = previous.get(rule);
        let unchanged = new == Some(old);
        let key = match new {
            None => "commands.gamerule.query",
            Some(_) if unchanged => "commands.gamerule.not_set",
            Some(_) => {
                self.sync_time()?;
                "commands.gamerule.set"
            }
        };
        let mut component = Compound::new();
        component.insert("translate", Tag::String(key.into()));
        component.insert(
            "with",
            Tag::List(vec![
                Tag::String(rule.id().into()),
                Tag::String(new.unwrap_or(old).to_string().into()),
            ]),
        );
        if unchanged {
            component.insert("color", Tag::String("red".into()));
        }
        if unchanged {
            self.system_message(Tag::Compound(component))
        } else {
            let text = format!("Game rule {} is now {}", rule.id(), new.unwrap_or(old));
            self.command_success(Tag::Compound(component), Some(&text))
        }
    }

    /// Apply player-facing rule updates at the next connection poll,
    /// coalescing repeated changes to a single current value.
    pub(super) fn sync_rule_changes(&mut self) -> io::Result<()> {
        self.send_rule_changes(false)
    }

    pub(super) fn send_rules_after_respawn(&mut self) -> io::Result<()> {
        self.send_rule_changes(true)
    }

    fn send_rule_changes(&mut self, respawn: bool) -> io::Result<()> {
        self.sync_simulation(false)?;
        let before = self.client_rules;
        let after = ClientFlags::from(self.level_time.rules());
        if respawn || before.reduced_debug != after.reduced_debug {
            let mut bytes = self.slot.id.to_be_bytes().to_vec();
            bytes.push(if after.reduced_debug { 22 } else { 23 });
            self.conn.send(34, &bytes)?;
        }
        for (id, old, new) in [
            (11, before.immediate_respawn, after.immediate_respawn),
            (12, before.limited_crafting, after.limited_crafting),
        ] {
            if old != new || (respawn && id == 11) {
                let mut bytes = vec![id];
                bytes.extend(f32::from(u8::from(new)).to_be_bytes());
                self.conn.send(39, &bytes)?;
            }
        }
        self.client_rules = after;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_limit_and_invalid_value_handling_match_packet_list() {
        let encode = |n| {
            let mut input = Vec::new();
            put_varint(&mut input, n);
            for i in 0..n {
                put_string(&mut input, "minecraft:random_tick_speed");
                put_string(&mut input, if i % 2 == 0 { "0" } else { "-1" });
            }
            input
        };
        assert!(decode_updates(&encode(129)).unwrap().is_none());
        let mut valid = encode(128);
        assert_eq!(
            decode_updates(&valid).unwrap().unwrap(),
            vec![(Rule::RandomTickSpeed, Value::Int(0)); 64]
        );
        valid.pop();
        assert!(decode_updates(&valid).is_err());
        assert!(decode_updates(&[0, 1]).is_err());
        assert!(decode_updates(&[0]).unwrap().unwrap().is_empty());
    }
}
