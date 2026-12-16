use super::*;
use crate::commands::view::Swing;

impl Player {
    pub(in crate::play::game) fn held_swing(&self, offhand: bool) -> Swing {
        self.item_swing(offhand, true)
    }

    pub(in crate::play::game) fn item_swing(&self, offhand: bool, attack: bool) -> Swing {
        let slot = if offhand { 40 } else { self.selected };
        Swing {
            offhand,
            ..self.inventory[slot]
                .as_ref()
                .map_or(Swing::DEFAULT, |item| item_animation(item, attack))
        }
    }

    pub(in crate::play::game) fn swing_interaction(
        &mut self,
        session: &mut Session<'_>,
        offhand: bool,
        predicted: bool,
    ) -> io::Result<()> {
        let animation = session.interaction_swings.map_or_else(
            || self.item_swing(offhand, false),
            |swings| swings[usize::from(offhand)],
        );
        self.swing_animation(session, animation, predicted, true)
    }

    pub(in crate::play::game) fn punch(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        // handlePunch resets attack strength even if SwingState rejects the restart.
        self.attack.on_attack(session.slot.tick());
        self.swing_animation(session, self.held_swing(false), true, false)
    }

    pub(in crate::play::game) fn stab_swing(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let Some(item) = self.inventory[self.selected].as_ref() else {
            return Ok(());
        };
        let Some(modifier) = held_speed(&item.id).filter(|_| item.id.ends_with("_spear")) else {
            return Ok(());
        };
        if !session
            .registry
            .id("minecraft:item", &item.id)
            .and_then(|id| session.registry.item_metadata(id))
            .is_some_and(|meta| meta.enabled)
            || item
                .components()
                .get("!minecraft:piercing_weapon")
                .is_some()
        {
            return Ok(());
        }
        let components = item.components();
        let minimum = if components.get("!minecraft:minimum_attack_charge").is_some() {
            0.
        } else if let Some(crate::nbt::Tag::Float(bits)) =
            components.get("minecraft:minimum_attack_charge")
        {
            f32::from_bits(*bits)
        } else {
            1.
        };
        self.tick_attack(session)?;
        let tick = session.slot.tick();
        let speed = self.command_value(
            crate::attributes::Key::AttackSpeed,
            self.life.effects.attack_speed().value(modifier),
        );
        let legacy = session
            .world
            .combat_settings()
            .restore_old_attack_delay_mechanics;
        if attack_scale(speed, self.attack.elapsed(tick), legacy, 5.) >= minimum {
            self.swing_animation(session, self.held_swing(false), true, true)?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn swing_animation(
        &mut self,
        session: &mut Session<'_>,
        animation: Swing,
        predicted: bool,
        reset_attack: bool,
    ) -> io::Result<()> {
        // SwingState allows another start on the same tick. The previous
        // swing stores its duration, even if the effects have changed since.
        let tick = session.slot.tick();
        if self.attack.last_swing.is_some_and(|(start, duration)| {
            (1..=i64::from(duration / 2)).contains(&tick.saturating_sub(start))
        }) {
            return Ok(());
        }
        self.attack.last_swing = Some((tick, self.life.effects.swing_duration(animation.duration)));
        if reset_attack {
            self.attack.since = Some(tick);
        }

        let data = animation.body(session.slot.id);
        session.slot.swing_event(&data);
        if !predicted {
            session.conn.send(Swing::PACKET_ID, &data)?;
        }
        Ok(())
    }
}

fn item_animation(item: &Item, attack: bool) -> Swing {
    use crate::nbt::Tag;

    let (component, removed) = if attack {
        ("minecraft:attack_animation", "!minecraft:attack_animation")
    } else {
        (
            "minecraft:interact_animation",
            "!minecraft:interact_animation",
        )
    };
    let components = item.components();
    if components.get(removed).is_some() {
        return Swing::DEFAULT;
    }
    // Older saved stacks may still have the component from before the
    // attack and interaction animations were split.
    let prototype;
    let fields = match components.get(component).or_else(|| {
        if attack {
            components.get("minecraft:swing_animation")
        } else {
            None
        }
    }) {
        Some(Tag::Compound(fields)) => fields,
        Some(_) => return Swing::DEFAULT,
        None => {
            let Some(fields) = crate::item_behaviors_inventory::ItemId::by_name(&item.id)
                .and_then(|id| id.item().component(component))
                .and_then(|value| crate::nbt::snbt::compound(value).ok())
            else {
                return Swing::DEFAULT;
            };
            prototype = fields;
            &prototype
        }
    };
    let animation = match fields.get("type") {
        Some(Tag::String(name)) if name == &"none" => 0,
        Some(Tag::String(name)) if name == &"stab" => 2,
        _ => Swing::DEFAULT.animation,
    };
    let duration = match fields.get("duration") {
        Some(Tag::Byte(value)) if *value >= 0 => i32::from(*value),
        Some(Tag::Short(value)) if *value >= 0 => i32::from(*value),
        Some(Tag::Int(value)) if *value >= 0 => *value,
        _ => Swing::DEFAULT.duration,
    };
    Swing {
        animation,
        duration,
        ..Swing::DEFAULT
    }
}
