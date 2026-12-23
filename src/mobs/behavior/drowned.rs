//! Amphibious movement and goal priorities for Drowned. All path nodes are
//! evaluated against resident blocks, including the vertical water links.
use super::*;

#[derive(Clone, Debug, Default)]
pub(crate) struct Drowned {
    coat: Coat,
    pub water: bool,
    pub swimming: bool,
    pub aiming: bool,
    pub release: bool,
    visible_ticks: u8,
    pub bright: bool,
    pub sea_level: i32,
    pub speed: f32,
    beach_delay: i32,
    seeking_water: bool,
    ascending: bool,
}

impl Terrain<'_> {
    pub(super) fn water(&self, at: Cell) -> bool {
        self.cell(at).is_some_and(|(_, m)| {
            m.has_fluid
                && self
                    .registry
                    .fluid_properties(m)
                    .ok()
                    .flatten()
                    .is_some_and(|(fluid, _)| fluid == "water")
        })
    }

    pub(super) fn swimming_target(&self, target: &Target) -> bool {
        let min = target.body.min.map(|v| (v + 0.001).floor() as i32);
        let max = target.body.max.map(|v| (v - 0.001).floor() as i32);
        for y in min[1]..=max[1] {
            for z in min[2]..=max[2] {
                for x in min[0]..=max[0] {
                    if let Some((_, m)) = self.cell([x, y, z])
                        && m.has_fluid
                        && let Some(("water", height)) =
                            self.registry.fluid_properties(m).ok().flatten()
                        && f64::from(y) + f64::from(height) >= target.body.min[1] + 0.001
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn beach(&self, [x, y, z]: Cell) -> Option<Cell> {
        // MoveToBlockGoal scans alternating offsets on each square perimeter.
        for dy in [0, 1, -1, 2, -2] {
            for r in 0..8i32 {
                for dx in -r..=r {
                    for dz in -r..=r {
                        if dx.abs().max(dz.abs()) != r {
                            continue;
                        }
                        let pos = [x + dx, y + dy, z + dz];
                        if self.cell(pos).is_some_and(|(n, _)| n == "minecraft:air")
                            && self
                                .cell([pos[0], pos[1] + 1, pos[2]])
                                .is_some_and(|(n, _)| n == "minecraft:air")
                            && self.support(pos)
                        {
                            return Some(pos);
                        }
                    }
                }
            }
        }
        None
    }
}

impl Mob {
    pub(crate) fn drowned_trident(&self) -> Option<crate::player_data::Item> {
        if self.kind != Kind::Drowned {
            return None;
        }
        let mut trident = self.equipped_item(0)?;
        if trident.id != "minecraft:trident" {
            return None;
        }
        trident.count = 1;
        Some(trident)
    }

    // RangedAttackGoal, fixed 40-tick interval. Ten blocks is the
    // navigation stop distance, not an extra projectile range check.
    pub(super) fn trident_goal(
        &mut self,
        terrain: &Terrain<'_>,
        players: &[Target],
        select: bool,
        rng: &mut LegacyRandomSource,
    ) {
        let target = self.select_prey(terrain, players, select, rng);
        let brain = &mut self.brain;
        brain.drowned.release = false;
        let Some((target, seen)) = target else {
            if brain.drowned.aiming {
                brain.path.clear();
                brain.pursuing = false;
                brain.target = None;
            }
            brain.drowned.aiming = false;
            brain.drowned.visible_ticks = 0;
            brain.attack_delay = -1;
            return;
        };
        brain.pursuing = true;
        brain.drowned.aiming = true;
        brain.look_target = Some(target.eyes());
        brain.looking_around = false;
        brain.look_ticks = 2;
        brain.drowned.visible_ticks = if seen {
            brain.drowned.visible_ticks.saturating_add(1)
        } else {
            0
        };
        let candidate = target.pos.map(|n| n.floor() as i32);
        if distance_sq(self.pose.pos, target.pos) <= 100. && brain.drowned.visible_ticks >= 5 {
            brain.path.clear();
            brain.target = None;
            brain.repath_delay = 0;
        } else if brain.repath_delay <= 0
            && (brain.path.is_empty()
                || brain.target.map(|p| p.map(|n| n.floor() as i32)) != Some(candidate))
        {
            let start = terrain.node_at(self.pose.pos);
            if let Some(path) = terrain.path_to(
                start,
                terrain.node_at(target.pos),
                candidate,
                0,
                Some(target.id),
            ) {
                brain.path = path;
                brain.target = Some(target.pos);
                brain.cooldown = 100;
            } else {
                brain.path.clear();
                brain.target = None;
            }
            brain.repath_delay = 5;
        } else {
            brain.repath_delay = (brain.repath_delay - 1).max(0);
        }
        brain.attack_delay -= 1;
        if brain.attack_delay == 0 && seen {
            brain.drowned.release = true;
            brain.attack_delay = 40;
        } else if brain.attack_delay < 0 {
            brain.attack_delay = 40;
        }
    }

    pub(super) fn seek_water(
        &mut self,
        terrain: &Terrain<'_>,
        start: Cell,
        select: bool,
        rng: &mut LegacyRandomSource,
    ) -> bool {
        let brain = &mut self.brain;
        if !brain.drowned.bright || brain.drowned.water {
            brain.drowned.seeking_water = false;
            return false;
        }
        if brain.drowned.seeking_water && !brain.path.is_empty() {
            return true;
        }
        brain.drowned.seeking_water = false;
        if !select {
            return false;
        }
        for _ in 0..10 {
            let at = [
                start[0] + rng.next_bounded(20) - 10,
                start[1] + 2 - rng.next_bounded(8),
                start[2] + rng.next_bounded(20) - 10,
            ];
            if !terrain
                .cell(at)
                .is_some_and(|(name, _)| name == "minecraft:water")
            {
                continue;
            }
            let path = terrain.path(start, at);
            if path.is_empty() {
                break;
            }
            brain.drowned.seeking_water = true;
            brain.drowned.aiming = false;
            brain.drowned.release = false;
            brain.drowned.visible_ticks = 0;
            brain.attack_delay = -1;
            brain.pursuing = false;
            brain.path = path;
            brain.target = Some(terrain.waypoint(at));
            brain.cooldown = 100;
            return true;
        }
        false
    }

    pub(super) fn seek_land(
        &mut self,
        terrain: &Terrain<'_>,
        start: Cell,
        select: bool,
        rng: &mut LegacyRandomSource,
    ) {
        let brain = &mut self.brain;
        if brain.drowned.bright || !brain.drowned.water || brain.prey.is_some() {
            brain.drowned.ascending = false;
            return;
        }
        let sea = brain.drowned.sea_level;
        let y = self.pose.pos[1];
        if y >= f64::from(sea - 2) {
            brain.drowned.ascending = false;
        }
        if !select {
            return;
        }
        if brain.drowned.beach_delay > 0 {
            brain.drowned.beach_delay -= 1;
        } else {
            brain.drowned.beach_delay = (201 + rng.next_bounded(200)) / 2;
            if y >= f64::from(sea - 3)
                && let Some(goal) = terrain.beach(start)
            {
                brain.path = terrain.path(start, goal);
                brain.target = Some(terrain.waypoint(goal));
                brain.cooldown = 100;
                brain.drowned.ascending = false;
                return;
            }
        }
        if y >= f64::from(sea - 2) || brain.drowned.ascending && !brain.path.is_empty() {
            return;
        }
        // Short, upward-biased intermediate paths prevent remote terrain loads.
        brain.drowned.ascending = false;
        for _ in 0..10 {
            let at = [
                start[0] + rng.next_bounded(9) - 4,
                (start[1] + 1 + rng.next_bounded(8)).min(sea - 1),
                start[2] + rng.next_bounded(9) - 4,
            ];
            if !terrain.water(at) || !terrain.clear(at) {
                continue;
            }
            let path = terrain.path(start, at);
            if path.is_empty() {
                break;
            }
            brain.drowned.ascending = true;
            brain.path = path;
            brain.target = Some(terrain.waypoint(at));
            brain.cooldown = 100;
            break;
        }
    }

    pub(super) fn drive_drowned(
        &mut self,
        terrain: &Terrain<'_>,
        targets: &[Target],
        next: Option<Point>,
        random: &mut LegacyRandomSource,
    ) -> bool {
        let target = targets
            .iter()
            .find(|p| Some(p.id) == self.brain.prey)
            .copied()
            .or_else(|| terrain.residents?(self, Some(self.brain.prey?), random));
        let moving =
            self.brain.drowned.ascending || target.is_some_and(|p| terrain.swimming_target(&p));
        self.brain.drowned.swimming = moving && self.brain.eyes_in_water;
        if !moving || !self.brain.drowned.water {
            self.brain.drowned.speed = 0.;
            if !self.pose.grounded {
                self.pose.motion[1] -= 0.008;
            }
            return false;
        }
        if self.brain.drowned.ascending || target.is_some_and(|p| p.pos[1] > self.pose.pos[1]) {
            self.pose.motion[1] += 0.002;
        }
        let Some([x, y, z]) = next else {
            self.brain.drowned.speed = 0.;
            return true;
        };
        let [px, py, pz] = self.pose.pos;
        let (dx, dy, dz) = (x - px, y - py, z - pz);
        let len = (dx * dx + dy * dy + dz * dz).sqrt();
        if len > 1e-7 {
            self.brain.body_yaw = self.pose.rotation[0];
            let speed = self.brain.drowned.speed;
            self.brain.drowned.speed = speed + 0.125 * (self.movement_speed() - speed);
            let speed = f64::from(self.brain.drowned.speed);
            self.pose.motion[0] += speed * dx * 0.005;
            self.pose.motion[1] += speed * (dy / len) * 0.1;
            self.pose.motion[2] += speed * dz * 0.005;
        }
        true
    }
}

// Transient water contact travels with the resident across region handoffs.
#[derive(Clone, Copy, Debug, Default)]
enum Coat {
    #[default]
    Dry,
    Wet,
    Shaking(u8),
}

impl Mob {
    pub(crate) fn wolf_wetness(&mut self, wet: bool) -> Option<u8> {
        let coat = &mut self.brain.drowned.coat;
        if wet {
            let cancel = matches!(coat, Coat::Shaking(_));
            *coat = Coat::Wet;
            return cancel.then_some(56);
        }
        match *coat {
            Coat::Wet if self.pose.grounded && self.brain.path.is_empty() => {
                *coat = Coat::Shaking(40);
                return Some(8);
            }
            Coat::Shaking(1) => *coat = Coat::Dry,
            Coat::Shaking(left) => *coat = Coat::Shaking(left - 1),
            _ => {}
        }
        None
    }
}
