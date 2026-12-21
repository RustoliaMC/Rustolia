//! Zombie villager conversion after a lethal resident strike.
use super::*;

impl Pack<'_> {
    pub(super) fn infects(&self, source: &mut Mob) -> bool {
        if !matches!(
            source.kind,
            Kind::Zombie | Kind::ZombieVillager | Kind::Drowned | Kind::Husk
        ) {
            return false;
        }
        let chance = self
            .sim
            .zombie_villager_infection_chance
            .unwrap_or_else(|| match self.sim.difficulty() {
                Difficulty::Hard => 100.,
                Difficulty::Normal => 50.,
                _ => 0.,
            });
        let mut rng = source.brain.rng();
        let roll = rng.next_double() * 100.;
        source.brain.random = rng.state().seed;
        roll < chance
    }
}
