//! ServerPlayerGameMode's start, stop and delayed completion. Timing follows
//! the player's entity scheduler across region ownership changes.
use super::*;
use crate::registry::{MiningResult, MiningTool};

pub(super) struct Dig {
    pos: [i32; 3],
    state: BlockState,
    started: i64,
    delayed: bool,
}

fn progress(speed: f32, hardness: f32, correct: bool, grounded: bool) -> f32 {
    if hardness == -1.0 {
        return 0.0;
    }
    let mut speed = speed;
    if !grounded {
        speed /= 5.0;
    }
    speed / hardness / if correct { 30.0 } else { 100.0 }
}

impl Player {
    fn tool<'a>(&self, registry: &'a RegistrySnapshot) -> Option<&'a MiningTool> {
        let item = self.inventory[self.selected].as_ref()?;
        registry.mining_tool(registry.id("minecraft:item", &item.id)?)
    }

    fn mining_result(
        &self,
        registry: &RegistrySnapshot,
        target: &BlockState,
    ) -> io::Result<MiningResult> {
        let Some(tool) = self.tool(registry) else {
            return Ok(MiningResult::default());
        };
        let block = registry
            .id("minecraft:block", &target.name().to_string_lossy())
            .ok_or_else(|| invalid("unknown mining target"))?;
        Ok(tool.evaluate(block))
    }

    fn progress(&self, session: &Session<'_>, dig: &Dig) -> io::Result<f32> {
        let registry = session.registry;
        let state = registry
            .chunk_metadata(&dig.state)
            .ok_or_else(|| invalid("unknown mining target"))?;
        let tool = self.mining_result(registry, &dig.state)?;
        let water = hazards::Contact::at(session, self, false)?.underwater;
        let passives = self.passives();
        use crate::attributes::Key;
        let base = if tool.speed > 1. && self.attributes.has(Key::Efficiency) {
            tool.speed + self.command_value(Key::Efficiency, 0.) as f32
        } else {
            passives.mining_speed(tool.speed, false)
        };
        let mut speed =
            self.life.effects.dig_speed(base) * self.command_value(Key::BreakSpeed, 1.) as f32;
        if water {
            speed *= self.command_value(Key::Submerged, passives.submerged_mining_speed()) as f32;
        }
        let per_tick = progress(
            speed,
            state.destroy_speed,
            !state.requires_correct_tool || tool.correct_for_drops,
            self.pose.grounded,
        );
        let elapsed = session.slot.tick().wrapping_sub(dig.started) as i32;
        Ok(per_tick * elapsed.wrapping_add(1) as f32)
    }

    pub(super) fn start_mining(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        if session.spawn_protected(pos) {
            session.send_spawn_protection(pos)?;
            // Canvas keeps the previous dig. The ordinary sequence ACK
            // corrects this prediction without a separate block update.
            return Ok(true);
        }
        self.mining = None;
        let Some(state) = session.view.block(pos) else {
            return Ok(false);
        };
        if session.registry.is_air(&state)
            || matches!(
                state.name().to_string_lossy().as_str(),
                "minecraft:water" | "minecraft:lava"
            )
        {
            return Ok(false);
        }
        let dig = Dig {
            pos,
            state,
            started: session.slot.tick(),
            delayed: false,
        };
        if self.abilities.mode == GameMode::Creative {
            if self
                .tool(session.registry)
                .is_some_and(|t| !t.can_destroy_in_creative)
            {
                return Ok(false);
            }
            return self.harvest(session, dig);
        }
        if *dig.state.name() == crate::redstone::music::NOTE
            && session
                .world
                .strike_note(&session.view, pos, &dig.state, session.slot.id)?
        {
            self.stats.custom(session, "minecraft:play_noteblock", 1);
        }
        let progress = self.progress(session, &dig)?;
        if progress >= 1.0 {
            return self.harvest(session, dig);
        }
        if progress == 0.0 {
            return Ok(false);
        }
        self.mining = Some(dig);
        Ok(true)
    }

    pub(super) fn stop_mining(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        let Some(mut dig) = self.mining.take() else {
            return Ok(false);
        };
        if pos != dig.pos {
            self.mining = Some(dig);
            return Ok(false);
        }
        if self.progress(session, &dig)? >= 0.7 {
            return self.harvest(session, dig);
        }
        dig.delayed = true;
        self.mining = Some(dig);
        Ok(true)
    }

    pub(super) fn tick_mining(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let Some(dig) = self.mining.as_ref() else {
            return Ok(());
        };
        if !self.in_reach(dig.pos) || session.view.block(dig.pos).as_ref() != Some(&dig.state) {
            let pos = dig.pos;
            self.mining = None;
            return session.correct(pos);
        }
        if dig.delayed && self.progress(session, dig)? >= 1.0 {
            let dig = self.mining.take().unwrap();
            let pos = dig.pos;
            if !self.harvest(session, dig)? {
                session.correct(pos)?;
            }
        }
        Ok(())
    }

    fn harvest(&mut self, session: &mut Session<'_>, dig: Dig) -> io::Result<bool> {
        let registry = session.registry;
        let state = registry
            .chunk_metadata(&dig.state)
            .ok_or_else(|| invalid("unknown block"))?;
        // ServerPlayerGameMode checks the held tool before wear. Only an
        // eligible harvest reaches Block.playerDestroy and its exhaustion.
        let eligible = !state.requires_correct_tool
            || self.mining_result(registry, &dig.state)?.correct_for_drops;
        let replacement = if state.has_fluid {
            "minecraft:water"
        } else {
            "minecraft:air"
        };
        let mined = dig.state.name().to_string_lossy();
        let broken = registry.block_id(&dig.state);
        // TurtleEggBlock.playerDestroy restores the remaining clutch,
        // preserving the shared hatch stage. Creative skips playerDestroy.
        let replacement = if self.abilities.mode == GameMode::Survival
            && eligible
            && *dig.state.name() == world::farming::turtle::EGGS
            && world::farming::turtle::count(&dig.state) > 1
        {
            let count = world::farming::turtle::count(&dig.state) - 1;
            dig.state.clone().with_property("eggs", count.to_string())
        } else {
            BlockState::new(replacement)
        };
        if !session.world.compare_and_set(
            &session.view,
            dig.pos,
            dig.state,
            replacement,
            session.slot,
            if self.abilities.mode == GameMode::Survival {
                events::Action::Harvest(self.inventory[self.selected].clone())
            } else if mined == crate::redstone::tripwire::WIRE
                && self.inventory[self.selected]
                    .as_ref()
                    .is_some_and(|i| i.id == "minecraft:shears")
            {
                events::Action::Disarm
            } else {
                events::Action::Break
            },
        )? {
            return Ok(false);
        }
        if let Some(id) = broken {
            session
                .world
                .effects
                .level_event_except(dig.pos, 2001, id, Some(session.slot.id));
        }
        if self.abilities.mode == GameMode::Survival && eligible {
            self.stats.increment(session, statistics::MINED, &mined, 1);
            self.exhaust(session, "BLOCK_MINED", 0.005)?;
        }
        if self.abilities.mode == GameMode::Survival
            && state.destroy_speed != 0.0
            && let Some(tool) = self.tool(registry)
            && tool.damage_per_block > 0
        {
            let stack = self.inventory[self.selected].as_mut().unwrap();
            let id = registry.id("minecraft:item", &stack.id).unwrap();
            let max = registry.item_metadata(id).unwrap().max_damage;
            if self.wear_and_break(session, self.selected, tool.damage_per_block, max)? {
                session.flush()?;
                self.send_slot(session.conn, registry, self.selected)?;
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn break_speed_modifiers_use_java_float_order() {
        assert_eq!(progress(1., -1., true, true), 0.);
        assert!(progress(1., 0., true, true).is_infinite());
        assert_eq!(progress(1., 1.5, false, true), 1f32 / 1.5 / 100.);
        assert_eq!(
            progress(
                crate::enchantments::Passives::default().mining_speed(6., true),
                1.5,
                true,
                false
            ),
            6f32 * 0.2 / 5. / 1.5 / 30.
        );
    }
}
