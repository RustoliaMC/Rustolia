use super::*;
use crate::consumption::Animation;
use crate::random::RandomSource;

impl Player {
    // Consumable.emitParticlesAndSounds. Player.playSound excludes the
    // player locally animating the item. Level.addParticle is a no-op on
    // the server, but spawnItemParticles still consumes four draws apiece.
    pub(super) fn use_sound(
        &mut self,
        session: &Session<'_>,
        animation: Animation,
        name: &str,
        particles: bool,
        count: usize,
    ) {
        let volume = if self.random.next_boolean() { 0.5 } else { 1. };
        let eat = self.random.triangle_float(1., 0.2);
        let drink = 0.9 + self.random.next_float() * (1.0 - 0.9);
        if particles {
            for _ in 0..count * 4 {
                self.random.next_float();
            }
        }
        let (volume, pitch) = match animation {
            Animation::Eat => (volume, eat),
            Animation::Drink => (0.5, drink),
        };
        if let Some(sound) = session.registry.id("minecraft:sound_event", name) {
            session.world.effects.sound_at(
                self.pose.pos,
                sound,
                crate::protocol::sound::PLAYERS,
                volume,
                pitch,
                Some(session.slot.id),
            );
        }
    }

    // FoodProperties.onConsume uses a separate neutral-category sound.
    // Both this and the burp include the consumer.
    pub(super) fn food_sound(&mut self, session: &Session<'_>, name: &str) {
        let pitch = self.random.triangle_float(1., 0.4);
        if let Some(sound) = session.registry.id("minecraft:sound_event", name) {
            session
                .world
                .effects
                .sound_at(self.pose.pos, sound, 6, 1., pitch, None);
        }
    }

    pub(super) fn burp(&mut self, session: &Session<'_>) {
        let pitch = 0.9 + self.random.next_float() * (1.0 - 0.9);
        if let Some(sound) = session
            .registry
            .id("minecraft:sound_event", "minecraft:entity.player.burp")
        {
            session.world.effects.sound_at(
                self.pose.pos,
                sound,
                crate::protocol::sound::PLAYERS,
                0.5,
                pitch,
                None,
            );
        }
    }
}
