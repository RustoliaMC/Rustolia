//! State and content-dependent behavior for sulfur cubes.
use super::Mob;
use crate::entity_core::sulfur_cube::{SulfurCubeArchetype, SulfurCubeArchetypes};
use crate::random::RandomSource;
use std::sync::OnceLock;

pub(crate) fn archetypes() -> &'static [(SulfurCubeArchetypes, SulfurCubeArchetype)] {
    static BUILTINS: OnceLock<Vec<(SulfurCubeArchetypes, SulfurCubeArchetype)>> = OnceLock::new();
    BUILTINS.get_or_init(|| SulfurCubeArchetypes::bootstrap().collect())
}

impl Mob {
    pub(crate) fn sulfur_body_item(&self) -> Option<&crate::player_data::Item> {
        self.sulfur_cube?;
        self.mouth.as_deref()
    }

    pub(crate) fn filled_sulfur_cube(&self) -> bool {
        self.sulfur_body_item().is_some()
    }

    pub(crate) fn sulfur_archetypes(
        &self,
    ) -> impl DoubleEndedIterator<Item = &'static SulfurCubeArchetype> {
        let mask = self
            .sulfur_cube
            .filter(|_| self.mouth.is_some())
            .map_or(0, |cube| cube.archetypes);
        archetypes()
            .iter()
            .enumerate()
            .filter_map(move |(i, (_, data))| (mask & (1 << i) != 0).then_some(data))
    }

    pub(crate) fn resize_sulfur_cube(&mut self, size: u8) {
        if let Some(cube) = &mut self.sulfur_cube {
            cube.size = size;
            self.health = self.max_health();
        }
    }

    pub(crate) fn sulfur_can_seek(&self) -> bool {
        !self.no_ai
            && self.health > 0.
            && !self.baby()
            && self.mouth.is_none()
            && self
                .sulfur_cube
                .is_some_and(|cube| cube.pickup_timer == 0 && cube.size == 2)
    }

    pub(crate) fn sulfur_primed(&self) -> bool {
        self.sulfur_cube.is_some_and(|cube| cube.fuse >= 0)
    }

    pub(crate) fn prime_sulfur_cube(&mut self, imminent: bool) -> bool {
        let Some(explosion) = self
            .sulfur_archetypes()
            .filter_map(|data| data.explosion)
            .next_back()
        else {
            return false;
        };
        let cube = self.sulfur_cube.as_mut().unwrap();
        if cube.fuse >= 0 || self.health <= 0. || !cube.tnt_explodes {
            return false;
        }
        let fuse = explosion.fuse.get() as i32;
        cube.fuse = if imminent {
            let mut rng = self.brain.rng();
            let short = rng.next_bounded(fuse / 4) + fuse / 8;
            self.brain.random = rng.state().seed;
            short
        } else {
            fuse
        };
        cube.just_primed = true;
        true
    }

    pub(crate) fn advance_sulfur_fuse(&mut self) -> bool {
        let explosive = self
            .sulfur_archetypes()
            .any(|data| data.explosion.is_some());
        let Some(cube) = &mut self.sulfur_cube else {
            return false;
        };
        if !explosive {
            cube.fuse = -1;
        } else if cube.fuse > 0 {
            cube.fuse -= 1;
        }
        cube.fuse == 0
    }

    pub(crate) fn sulfur_hit_impulse(&mut self, [x, z]: [f64; 2], damage: f32) {
        let length = x.hypot(z);
        if !length.is_finite() || length < 1e-5 {
            return;
        }
        let modifier = self.sulfur_archetypes().next_back().map_or(
            SulfurCubeArchetype::<f32>::DEFAULT_KNOCKBACK_MODIFIERS,
            |data| data.knockback_modifiers,
        );
        let scale = f64::from(damage.max(0.).sqrt()) * self.knockback_scale();
        let horizontal = (f64::from(modifier.horizontal_power * 0.4) * scale).clamp(0., 128.);
        let vertical = (f64::from(modifier.vertical_power) * scale).clamp(0., 128.);
        self.pose.motion[0] += x / length * horizontal;
        self.pose.motion[1] += vertical * 1.2;
        self.pose.motion[2] += z / length * horizontal;
        self.sulfur_cube.as_mut().unwrap().hit_sound = true;
    }

    pub(crate) fn sulfur_push(
        &mut self,
        pos: [f64; 3],
        height: f64,
        speed: f64,
        vehicle: bool,
    ) -> Option<&'static str> {
        if !self.filled_sulfur_cube() || !speed.is_finite() {
            return None;
        }
        let [x, y, z] = self.pose.pos;
        let [dx, dz] = [x - pos[0], z - pos[2]];
        let distance = dx.hypot(dz);
        if distance >= f64::from(1.3f32)
            || pos[1] > y + self.dimensions()[1]
            || pos[1] + height <= y
        {
            return None;
        }
        let horizontal = if distance < 1e-5 {
            [0., 0.]
        } else {
            [dx / distance, dz / distance]
        };
        let scale = (speed * 2. * f64::from(if vehicle { 0.16f32 } else { 0.3f32 })).clamp(0., 0.5);
        let strength = self.knockback_scale() * scale;
        let push = [
            horizontal[0] * strength,
            if self.pose.grounded {
                strength * f64::from(0.3f32)
            } else {
                0.
            },
            horizontal[1] * strength,
        ];
        for (motion, impulse) in self.pose.motion.iter_mut().zip(push) {
            *motion += impulse;
        }
        let defaults = &SulfurCubeArchetype::<f32>::DEFAULT_SOUND_SETTINGS;
        let (sound, threshold, cooldown) = self.sulfur_archetypes().next_back().map_or(
            (
                defaults.push_sound,
                defaults.push_sound_impulse_threshold,
                defaults.push_sound_cooldown,
            ),
            |data| {
                let settings = &data.sound_settings;
                (
                    settings.push_sound.as_str(),
                    settings.push_sound_impulse_threshold,
                    settings.push_sound_cooldown,
                )
            },
        );
        let cube = self.sulfur_cube.as_mut().unwrap();
        if cube.push_sound_cooldown == 0
            && push.iter().map(|v| v * v).sum::<f64>() > f64::from(threshold * threshold)
        {
            cube.push_sound_cooldown = (cooldown * 20.) as u8;
            Some(sound)
        } else {
            None
        }
    }

    pub(crate) fn sulfur_split_count(&self) -> i32 {
        if self
            .sulfur_cube
            .is_some_and(|cube| cube.size == 2 && cube.fuse < 0)
        {
            2
        } else {
            0
        }
    }
}
