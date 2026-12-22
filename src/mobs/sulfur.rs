//! State and content-dependent behavior for sulfur cubes.
use super::Mob;
use crate::entity_core::sulfur_cube::{SulfurCubeArchetype, SulfurCubeArchetypes};
use crate::random::RandomSource;
use std::sync::OnceLock;

pub(crate) fn archetypes() -> &'static [(SulfurCubeArchetypes, SulfurCubeArchetype)] {
    static BUILTINS: OnceLock<Vec<(SulfurCubeArchetypes, SulfurCubeArchetype)>> = OnceLock::new();
    BUILTINS.get_or_init(|| SulfurCubeArchetypes::bootstrap().collect())
}

#[derive(Clone, Copy)]
pub(crate) struct SulfurHitSource {
    pub feet: [f64; 3],
    pub eye: [f64; 3],
    pub look: [f64; 3],
    pub effect_power: Option<f64>,
}

impl SulfurHitSource {
    pub(crate) fn new(feet: [f64; 3], eye: [f64; 3], [yaw, pitch]: [f32; 2]) -> Self {
        let [yaw, pitch] = [f64::from(yaw).to_radians(), f64::from(pitch).to_radians()];
        let look = [
            -yaw.sin() * pitch.cos(),
            -pitch.sin(),
            yaw.cos() * pitch.cos(),
        ];
        Self {
            feet,
            eye,
            look,
            effect_power: None,
        }
    }
}

fn norm(vector: [f64; 3]) -> [f64; 3] {
    let length = vector.into_iter().map(|n| n * n).sum::<f64>().sqrt();
    if length < 1e-5 {
        [0.; 3]
    } else {
        vector.map(|n| n / length)
    }
}

#[test]
fn sulfur_hit_angles_rotate_direction_and_transfer_power() -> std::io::Result<()> {
    use crate::auxiliary::EntityPose;
    use crate::mobs::Kind;

    let mut cube = Mob::new(1, Kind::SulfurCube, EntityPose::default(), false)?;
    cube.resize_sulfur_cube(2);
    let center = cube.dimensions()[1] / 2.;
    let source = SulfurHitSource {
        feet: [-2., 0., 0.],
        eye: [-2., center, 0.],
        look: [1., 0., 0.],
        effect_power: None,
    };
    let close = |actual: f64, expected: f64| {
        assert!((actual - expected).abs() < 0.0001, "{actual} != {expected}");
    };
    let aligned = cube.sulfur_hit_vector([2., 0.], 4., Some(source));
    close(aligned[0], 0.264);
    close(aligned[1], 0.144);
    close(aligned[2], 0.);

    let glancing = SulfurHitSource {
        look: [0., 0., 1.],
        ..source
    };
    let rotated = cube.sulfur_hit_vector([2., 0.], 4., Some(glancing));
    let angle = -0.8 * std::f64::consts::PI;
    close(rotated[0], aligned[0] * angle.cos());
    close(rotated[1], aligned[1]);
    close(rotated[2], aligned[0] * angle.sin());

    let low = SulfurHitSource {
        look: [1., -1., 0.],
        ..source
    };
    let rising = cube.sulfur_hit_vector([2., 0.], 4., Some(low));
    close(rising[0], aligned[0] / 3.);
    close(rising[1], aligned[1]);

    let elevated = SulfurHitSource {
        feet: [-2., 2., 0.],
        ..source
    };
    let rotated_power = cube.sulfur_hit_vector([2., 0.], 4., Some(elevated));
    assert!(rotated_power[1] < 0., "elevated attacks can push downward");
    let effect = SulfurHitSource {
        effect_power: Some(2.),
        ..source
    };
    let reduced = cube.sulfur_hit_vector([2., 0.], 4., Some(effect));
    assert_eq!(reduced, aligned.map(|component| component * 0.5));
    Ok(())
}

fn rotate([x, y]: [f32; 2], angle: f32) -> [f32; 2] {
    let (sin, cos) = crate::physics::sin_cos_radians(angle);
    [x * cos - y * sin, y * cos + x * sin]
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

    fn sulfur_hit_vector(
        &self,
        [mut x, mut z]: [f64; 2],
        damage: f32,
        source: Option<SulfurHitSource>,
    ) -> [f64; 3] {
        let modifier = self.sulfur_archetypes().next_back().map_or(
            SulfurCubeArchetype::<f32>::DEFAULT_KNOCKBACK_MODIFIERS,
            |data| data.knockback_modifiers,
        );
        let mut power = [modifier.horizontal_power, modifier.vertical_power];
        let mut multiplier = damage.max(0.).sqrt();
        if let Some(source) = source {
            if let Some(effect_power) = source.effect_power {
                multiplier *= effect_power as f32 * 0.25;
            }
            let [target_x, target_y, target_z] = self.pose.pos;
            let [eye_x, eye_y, eye_z] = source.eye;
            let height = self.dimensions()[1] as f32;
            let half_height = f64::from(0.5 * height);
            let aim = norm(source.look);
            let to_center = norm([
                target_x - eye_x,
                target_y + half_height - eye_y,
                target_z - eye_z,
            ]);
            let cross = aim[0] * to_center[2] - aim[2] * to_center[0];
            let dot = aim[0] * to_center[0] + aim[2] * to_center[2];
            [x, z] = rotate([x as f32, z as f32], cross.atan2(dot) as f32 * 1.6).map(f64::from);
            let top = norm([
                target_x - eye_x,
                target_y + half_height + half_height - eye_y,
                target_z - eye_z,
            ])[1];
            let bottom = norm([target_x - eye_x, target_y - eye_y, target_z - eye_z])[1];
            let factor = if bottom == top {
                0.
            } else {
                (-1. + 2. * ((aim[1] - top) / (bottom - top)).clamp(0., 1.)) as f32
            };
            let transfer = factor * 0.5;
            let [dx, dy, dz] = std::array::from_fn(|axis| self.pose.pos[axis] - source.feet[axis]);
            let elevation = (-dy).atan2((dx * dx + dz * dz).sqrt()) as f32;
            power = rotate(
                [power[0] * (1. - transfer), power[1] * (1. + transfer)],
                -elevation * 0.8,
            );
            let ratio = power
                .into_iter()
                .zip([modifier.horizontal_power, modifier.vertical_power])
                .filter(|(_, original)| *original > 0.)
                .map(|(value, original)| value.abs() / original)
                .fold(1., f32::max);
            power = power.map(|component| component * ratio.recip());
        }
        let resistance = self.knockback_scale() as f32;
        let horizontal = f64::from((power[0] * multiplier * resistance * 0.4).clamp(-128., 128.));
        let vertical = f64::from((power[1] * multiplier * resistance).clamp(-128., 128.));
        let [dx, _, dz] = norm([x, 0., z]);
        [dx * horizontal, vertical * 1.2, dz * horizontal]
    }

    pub(crate) fn sulfur_hit_impulse(
        &mut self,
        direction: [f64; 2],
        damage: f32,
        source: Option<SulfurHitSource>,
    ) {
        if direction[0].hypot(direction[1]) < 1e-5 {
            return;
        }
        let impulse = self.sulfur_hit_vector(direction, damage, source);
        if !impulse.into_iter().all(f64::is_finite) {
            return;
        }
        for (velocity, push) in self.pose.motion.iter_mut().zip(impulse) {
            *velocity += push;
        }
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

    /// The removal queue also uses this legacy entry point for cubes
    /// outside the natural size set. Preview on a copy of the mob RNG.
    pub(crate) fn sulfur_split_count(&self) -> i32 {
        self.cube_split_count(&mut self.brain.rng())
    }

    pub(crate) fn cube_split_count(&self, random: &mut impl RandomSource) -> i32 {
        if let Some(size) = self.kind.cube_size() {
            return if size > 1 && self.health <= 0. {
                2 + random.next_bounded(3)
            } else {
                0
            };
        }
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
