use super::*;
use crate::chat::{Component, ComponentSerialization, TranslationArg};
use crate::item_behaviors_inventory::{
    DebugProperty, DebugStickItem, DebugStickOutcome, DebugStickPermissions,
};

pub(in crate::play::game) const ID: &str = "minecraft:debug_stick";

fn permissions(mode: GameMode, level: Option<u8>) -> DebugStickPermissions {
    DebugStickPermissions {
        game_master: mode == GameMode::Creative && level.is_some_and(|level| level >= 2),
        ..DebugStickPermissions::default()
    }
}

fn properties(registry: &RegistrySnapshot, id: u32) -> Vec<DebugProperty> {
    let states = registry.block_states();
    let index = id as usize;
    let state = &states[index];
    let start = states[..index]
        .iter()
        .rposition(|candidate| candidate.name != state.name)
        .map_or(0, |previous| previous + 1);
    let mut properties = state
        .pairs()
        .map(|(name, value)| DebugProperty {
            name: name.to_owned(),
            values: Vec::new(),
            value: value.to_owned(),
        })
        .collect::<Vec<_>>();
    // The snapshot stores each family's state IDs in Java's Cartesian
    // product order. First occurrences recover each property's value order.
    for candidate in states[start..].iter().take_while(|s| s.name == state.name) {
        for (property, (_, value)) in properties.iter_mut().zip(candidate.pairs()) {
            if !property.values.iter().any(|current| current == value) {
                property.values.push(value.to_owned());
            }
        }
    }
    properties
}

fn overlay(session: &mut Session<'_>, key: &str, args: Vec<String>) -> io::Result<()> {
    let message =
        Component::translatable(key, args.into_iter().map(TranslationArg::String).collect());
    let tag = ComponentSerialization::to_nbt(&message).map_err(io::Error::other)?;
    let mut body = crate::nbt::write_network(&tag).map_err(io::Error::other)?;
    body.push(1);
    session.conn.send(124, &body)
}

impl Player {
    pub(in crate::play::game) fn use_debug_stick(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: BlockState,
        slot: usize,
        cycle: bool,
    ) -> io::Result<bool> {
        let permissions = permissions(self.abilities.mode, session.slot.operator_level());
        if !permissions.game_master || self.dead() || self.has_transient_items() {
            return Ok(false);
        }
        let Some(id) = session.registry.block_id(&state) else {
            return Ok(false);
        };
        let block = state.name().to_string_lossy();
        let stack = self.inventory[slot].as_mut().expect("held debug stick");
        let mut stick = DebugStickItem::default();
        if let Some(property) = stack.debug_stick_property(&block) {
            stick.remember(&block, &property);
        }
        let outcome = stick.interact(
            &block,
            &mut properties(session.registry, id),
            cycle,
            self.motion.shift,
            permissions,
        );
        let (key, property, value) = match outcome {
            DebugStickOutcome::Selected { property, value } => {
                ("item.minecraft.debug_stick.select", property, value)
            }
            DebugStickOutcome::Updated { property, value } => {
                let Some(next) = state.expanded_state(session.registry) else {
                    return Ok(false);
                };
                let next = next.with_property(property.as_str(), value.as_str());
                if next != state
                    && !session
                        .world
                        .update_debug_stick_block(&session.view, pos, state, next)?
                {
                    return Ok(false);
                }
                ("item.minecraft.debug_stick.update", property, value)
            }
            DebugStickOutcome::NoProperties => {
                overlay(session, "item.minecraft.debug_stick.empty", vec![block])?;
                return Ok(false);
            }
            DebugStickOutcome::Denied | DebugStickOutcome::MissingState => return Ok(false),
        };
        if stack.debug_stick_property(&block).as_deref() != Some(property.as_str()) {
            stack.set_debug_stick_property(&block, &property);
        }
        overlay(session, key, vec![property, value])?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn debug_stick_requires_creative_and_game_master_permission() {
        for mode in [
            GameMode::Survival,
            GameMode::Adventure,
            GameMode::Spectator,
            GameMode::Creative,
        ] {
            for level in [None, Some(0), Some(1), Some(2), Some(3), Some(4)] {
                assert_eq!(
                    permissions(mode, level).game_master,
                    mode == GameMode::Creative && matches!(level, Some(2..=4))
                );
            }
        }
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn debug_stick_live_clicks_select_cycle_and_respect_permission() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let settings = PlaySettings::default();
        let (mut world, executor) = World::open(dir.path(), settings.rate)?;
        world.registry = Some(registry.clone());
        world.install_ground(
            dir.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let operators = Arc::new(Operators::empty(2));
        let mut roster = Roster::default();
        roster.operators = Some(operators.clone());
        let profile = Profile {
            id: [3; 16],
            name: "Editor".into(),
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let (view, _) = world.watch(CENTER)?;
        let (watcher, _) = world.watch(CENTER)?;
        let pos = [40, 65, 40];
        let original = BlockState::new("minecraft:oak_stairs")
            .with_property("facing", "north")
            .with_property("half", "bottom")
            .with_property("shape", "straight")
            .with_property("waterlogged", "false");
        world.edit(&view, pos, Some(original.clone()))?;
        let stone = [41, 65, 40];
        world.edit(&view, stone, Some(BlockState::new("minecraft:stone")))?;
        watcher.changes()?.for_each(drop);
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        let mut player = Player {
            abilities: PlayerAbilities::new(GameMode::Creative),
            waiting: false,
            ..Default::default()
        };
        player.inventory[0] = Some(Item::new(ID, 1)?);
        let above = [40, 66, 40];
        assert!(!player.start_mining(&mut session, pos)?);
        assert!(!player.place(&mut session, above, 0, 1, [0.5; 3])?);
        assert_eq!(watcher.block(pos), Some(original.clone()));
        assert!(!player.inventory[0].as_ref().unwrap().has_components());

        operators.update("Editor", true, false, Some(profile.id))?;
        assert!(!player.start_mining(&mut session, pos)?);
        assert_eq!(
            player.inventory[0]
                .as_ref()
                .unwrap()
                .debug_stick_property("minecraft:oak_stairs")
                .as_deref(),
            Some("facing")
        );
        assert!(!player.start_mining(&mut session, pos)?);
        assert!(player.place(&mut session, above, 0, 1, [0.5; 3])?);
        assert_eq!(
            watcher.block(pos),
            Some(original.clone().with_property("half", "top"))
        );
        assert!(watcher.changes()?.any(|change| {
            change.pos == pos
                && change
                    .state
                    .property("half")
                    .is_some_and(|half| *half == "top")
        }));
        player.motion.shift = true;
        assert!(player.place(&mut session, above, 0, 1, [0.5; 3])?);
        assert_eq!(watcher.block(pos), Some(original));
        assert_eq!(
            player.inventory[0]
                .as_ref()
                .unwrap()
                .debug_stick_property("minecraft:oak_stairs")
                .as_deref(),
            Some("half")
        );
        assert!(!player.start_mining(&mut session, stone)?);
        session.conn.flush_packets()?;
        let transport::Transport::Memory(stream) = session.conn.stream() else {
            unreachable!()
        };
        let mut client = Connection::new(Cursor::new(stream.get_ref().clone()));
        let mut feedback = Vec::new();
        while client.stream().position() < stream.position() {
            let packet = client.receive()?;
            if packet.id == 124 {
                let (tag, length) =
                    crate::nbt::read_network_prefix(&packet.payload, crate::nbt::Limits::default())
                        .map_err(io::Error::other)?;
                assert_eq!(&packet.payload[length..], &[1]);
                let crate::nbt::Tag::Compound(body) = tag else {
                    unreachable!()
                };
                let Some(crate::nbt::Tag::String(key)) = body.get("translate") else {
                    unreachable!()
                };
                feedback.push(key.to_string_lossy());
            }
        }
        assert_eq!(
            feedback,
            [
                "item.minecraft.debug_stick.select",
                "item.minecraft.debug_stick.select",
                "item.minecraft.debug_stick.update",
                "item.minecraft.debug_stick.update",
                "item.minecraft.debug_stick.empty",
            ]
        );
        drop(session);
        drop(watcher);
        executor.shutdown().unwrap();
        Ok(())
    }
}
