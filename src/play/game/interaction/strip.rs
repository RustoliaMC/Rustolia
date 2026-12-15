use super::*;

// BlockTransformers.axeStrippables uses CopyPropertiesProvider. Resolve the
// palette first so a compact default state also contributes its axis.
fn stripped(registry: &RegistrySnapshot, clicked: &BlockState) -> Option<BlockState> {
    let old = registry.block_state(registry.block_id(clicked)?)?;
    let path = old.name.strip_prefix("minecraft:")?;
    let (_, axis) = old.pairs().find(|(key, _)| *key == "axis")?;
    let next = BlockState::new(format!("minecraft:stripped_{path}")).with_property("axis", axis);
    registry.block_id(&next)?;
    Some(next)
}

impl Player {
    pub(super) fn strip_log(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        clicked: &BlockState,
        hand: u32,
    ) -> io::Result<bool> {
        let index = match hand {
            0 => self.selected,
            1 => 40,
            _ => return Ok(false),
        };
        let Some(axe) = self.inventory[index].as_ref() else {
            return Ok(false);
        };
        if !matches!(
            axe.id.as_str(),
            "minecraft:wooden_axe"
                | "minecraft:stone_axe"
                | "minecraft:copper_axe"
                | "minecraft:iron_axe"
                | "minecraft:golden_axe"
                | "minecraft:diamond_axe"
                | "minecraft:netherite_axe"
        ) {
            return Ok(false);
        }
        // BlockTransformer gives a blocking offhand item priority unless
        // the player is using the secondary action.
        if hand == 0
            && !self.motion.shift
            && self.inventory[40]
                .as_ref()
                .is_some_and(|s| s.id == "minecraft:shield")
        {
            return Ok(false);
        }
        let registry = session.registry;
        let Some(next) = stripped(registry, clicked) else {
            return Ok(false);
        };
        let Ok(meta) = crate::menu::metadata(registry, axe) else {
            return Ok(false);
        };
        if self.waiting
            || self.dead()
            || self.has_transient_items()
            || !self.abilities.mode.may_build()
            || !self.in_reach(pos)
            || session.spawn_protected(pos)
            || meta.max_damage == 0
            || axe.count != 1
        {
            self.force_held_slot(session, index)?;
            return Ok(true);
        }
        let sound = registry
            .id("minecraft:sound_event", "minecraft:item.axe.strip")
            .ok_or_else(|| invalid("missing axe strip sound"))?;

        // Defer wear and its RNG draw until the owner accepts the edit.
        let survival = self.abilities.mode == GameMode::Survival;
        let original = axe.clone();
        let placement = BlockPlacement {
            door: None,
            against: pos,
            hand,
            item: axe.clone(),
        };
        if !session.world.compare_and_set(
            &session.view,
            pos,
            clicked.clone(),
            next,
            session.slot,
            events::Action::Place(placement),
        )? {
            self.force_held_slot(session, index)?;
            return Ok(true);
        }
        session
            .world
            .effects
            .block_sound(pos, sound, 1., 1., Some(session.slot.id));
        if survival {
            self.wear_and_break(session, index, 1, meta.max_damage)?;
        }
        self.complete_block_action(session, index, &original)?;
        if survival {
            self.send_slot(session.conn, registry, index)?;
        }
        Ok(true)
    }
}
