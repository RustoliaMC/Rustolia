use super::*;
use crate::{advancements::Event, player_data::Item};

impl Session<'_> {
    pub(in crate::play::game) fn triggers_disabled(&self) -> bool {
        self.world.reload.get(
            self.worlds
                .and_then(|worlds| worlds.get(self.world.dimension()))
                .is_some_and(|level| level.settings.disable_criterion_trigger),
            |s| s.disable_criterion_trigger,
        )
    }
}

impl Progress {
    pub(in crate::play::game) fn save_entry(&self, data: &mut crate::player_data::PlayerData) {
        data.set_entered_nether(self.entered_nether);
    }
}

impl Player {
    pub(in crate::play::game) fn advance_spyglass(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let Some(progress) = &self.advancements else {
            return Ok(());
        };
        if session.triggers_disabled()
            || !progress
                .tree
                .events
                .get(&Event::Spyglass)
                .is_some_and(|entries| {
                    entries
                        .values()
                        .flatten()
                        .any(|&criterion| !progress.granted(criterion))
                })
        {
            return Ok(());
        }
        let mut from = self.pose.pos;
        from[1] += self.geometry().eye();
        let direction = crate::targeting::view_vector(self.pose.rotation);
        let end = std::array::from_fn(|i| from[i] + 100. * direction[i]);
        if let Some(key) = session
            .world
            .spyglass_target(session.tracking_view(), from, end, || {
                session.slot.rocket_contacts()
            })
        {
            self.advance_event(session, Event::Spyglass, key)?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn advance_event(
        &mut self,
        session: &mut Session<'_>,
        event: Event,
        key: &str,
    ) -> io::Result<()> {
        self.refresh_datapack_advancements(session);
        let Some(progress) = &self.advancements else {
            return Ok(());
        };
        if session.triggers_disabled() {
            return Ok(());
        }
        let tree = progress.tree.clone();
        let typed = match event {
            Event::Sleep => Some(TriggerEvent::SleptInBed),
            Event::Loot => Some(TriggerEvent::PlayerGeneratesContainerLoot { table: key }),
            Event::RaidWon => Some(TriggerEvent::HeroOfTheVillage),
            Event::RaidCaptain => Some(TriggerEvent::VoluntaryExile),
            Event::AvoidVibration => Some(TriggerEvent::AvoidVibration),
            _ => None,
        };
        if let Some(event) = typed {
            self.advance_trigger(session, event)?;
        }
        let Some(entries) = tree.events.get(&event) else {
            return Ok(());
        };
        if let Some(targets) = entries.get("") {
            self.trigger_advancements(session, targets.iter().copied())?;
        }
        if !key.is_empty()
            && let Some(targets) = entries.get(key)
        {
            self.trigger_advancements(session, targets.iter().copied())?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn advance_item_event(
        &mut self,
        session: &mut Session<'_>,
        event: Event,
        stack: &Item,
    ) -> io::Result<()> {
        self.advance_with_item(session, stack, |item| match event {
            Event::Consume => TriggerEvent::ConsumeItem { item },
            Event::Totem => TriggerEvent::UsedTotem { item },
            Event::FilledBucket => TriggerEvent::FilledBucket { item },
            _ => unreachable!("invalid item criterion event"),
        })?;
        self.advance_event(session, event, &stack.id)
    }

    pub(in crate::play::game) fn advance_with_item(
        &mut self,
        session: &mut Session<'_>,
        stack: &Item,
        event: impl for<'a> FnOnce(crate::predicates::item::ItemView<'a>) -> TriggerEvent<'a>,
    ) -> io::Result<()> {
        if self.advancements.is_none() {
            return Ok(());
        }
        let prototype = crate::loot::LootTables::item_components(session.registry, &stack.id);
        let components = crate::components::SavedComponents::new(stack.components(), &prototype);
        self.advance_trigger(
            session,
            event(crate::predicates::item::ItemView {
                id: &stack.id,
                count: i32::from(stack.count),
                components: &components,
            }),
        )
    }

    pub(in crate::play::game) fn advance_effects(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        if self.advancements.is_none() || session.triggers_disabled() {
            return Ok(());
        }
        self.advance_trigger(session, TriggerEvent::EffectsChanged { source: None })?;
        let progress = self.advancements.as_ref().unwrap();
        let tree = progress.tree.clone();
        for (target, required) in &tree.effects {
            if required
                .iter()
                .all(|&kind| self.life.effects.get(kind).is_some())
            {
                self.trigger_advancements(session, [*target])?;
            }
        }
        Ok(())
    }

    pub(in crate::play::game) fn advance_owner_events(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        for (dimension, event) in session.slot.take_gameplay_criteria() {
            if dimension == session.world.dimension() {
                self.advance_gameplay(session, event)?;
            }
        }
        for ((event, key, dimension), attempts) in session.slot.take_criteria() {
            if dimension == session.world.dimension() {
                for _ in 0..attempts {
                    self.advance_event(session, event, key.as_ref())?;
                }
            }
        }
        Ok(())
    }

    pub(in crate::play::game) fn advance_location(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        if self.advancements.is_none() || session.triggers_disabled() {
            return Ok(());
        }
        self.advance_trigger(session, TriggerEvent::Location)?;
        // Level.getBiome samples the zoomed quart, which may be in the
        // adjacent chunk. Do not load terrain for this passive check.
        let cell = self.pose.pos.map(|axis| axis.floor() as i32);
        let zoom = crate::climate::BiomeZoom::new(session.world.seed().unwrap_or_default());
        let [x, y, z] = zoom.quart(cell).map(|q| q << 2);
        let range = session.world.dimension().build_range();
        if let Some(chunk) = session.view.chunk(ChunkPos::new(x >> 4, z >> 4))
            && let Some(biome) = chunk.biome(x, y.clamp(range.start, range.end - 1), z)
        {
            self.advance_event(session, Event::Biome, &biome.to_string_lossy())?;
        }
        self.advance_structures(session, cell)
    }

    pub(in crate::play::game) fn remember_nether(&mut self, entry: [f64; 3]) {
        if let Some(progress) = &mut self.advancements {
            progress.entered_nether = Some(entry);
        }
    }

    pub(in crate::play::game) fn advance_dimension(
        &mut self,
        session: &mut Session<'_>,
        from: BuiltinDimension,
        respawning: bool,
    ) -> io::Result<()> {
        use BuiltinDimension::{Nether, Overworld};
        let to = session.world.dimension();
        let Some(progress) = &mut self.advancements else {
            return Ok(());
        };
        let start = if to != Nether {
            progress.entered_nether.take()
        } else {
            None
        };
        if from == to || session.triggers_disabled() {
            return Ok(());
        }
        let tree = progress.tree.clone();
        self.advance_trigger(
            session,
            TriggerEvent::ChangedDimension {
                from: from.id(),
                to: to.id(),
            },
        )?;
        self.trigger_advancements(
            session,
            tree.dimensions.iter().filter_map(|(target, change)| {
                (change.from.as_deref().is_none_or(|id| id == from.id())
                    && change.to.as_deref().is_none_or(|id| id == to.id()))
                .then_some(*target)
            }),
        )?;
        if !respawning
            && from == Nether
            && to == Overworld
            && let Some(entry) = start
        {
            self.advance_trigger(session, TriggerEvent::NetherTravel { start: entry })?;
            // DistancePredicate.matches narrows the deltas before squaring.
            let dx = (entry[0] - self.pose.pos[0]) as f32;
            let dz = (entry[2] - self.pose.pos[2]) as f32;
            let squared = f64::from(dx * dx + dz * dz);
            self.trigger_advancements(
                session,
                tree.travel
                    .iter()
                    .filter_map(|&(target, min)| (squared >= min).then_some(target)),
            )?;
        }
        Ok(())
    }
}
