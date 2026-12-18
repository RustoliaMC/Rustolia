//! Particle positions and velocities with caller-supplied world and RNG access.

use super::math::{Axis, BlockPos};

pub type Vec3 = [f64; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleSample {
    pub position: Vec3,
    pub velocity: Vec3,
}

pub trait ParticleRandom {
    fn next_double(&mut self) -> f64;
    fn next_gaussian(&mut self) -> f64;
}

fn center(pos: BlockPos) -> Vec3 {
    pos.map(|coordinate| f64::from(coordinate) + 0.5)
}
fn signed(random: &mut impl ParticleRandom) -> f64 {
    -1.0 + random.next_double() * 2.0
}

pub fn particle_on_face(
    pos: BlockPos,
    axis: Axis,
    direction: i32,
    speed: Vec3,
    step_factor: f64,
    random: &mut impl ParticleRandom,
) -> ParticleSample {
    let axis = axis as usize;
    let center = center(pos);
    let position = std::array::from_fn(|i| {
        center[i]
            + if i == axis {
                f64::from(direction) * step_factor
            } else {
                -0.5 + random.next_double()
            }
    });
    let velocity = std::array::from_fn(|i| if i == axis { 0.0 } else { speed[i] });
    ParticleSample { position, velocity }
}

pub fn particles_on_block_face<R: ParticleRandom>(
    pos: BlockPos,
    face: (Axis, i32),
    count: i32,
    step_factor: f64,
    random: &mut R,
    mut speed: impl FnMut(&mut R) -> Vec3,
    mut emit: impl FnMut(ParticleSample),
) {
    for _ in 0..count {
        let speed = speed(random);
        emit(particle_on_face(
            pos,
            face.0,
            face.1,
            speed,
            step_factor,
            random,
        ));
    }
}

pub fn particles_on_block_faces<R: ParticleRandom>(
    pos: BlockPos,
    random: &mut R,
    mut count: impl FnMut(&mut R) -> i32,
    mut emit: impl FnMut(ParticleSample),
) {
    for face in [
        (Axis::Y, -1),
        (Axis::Y, 1),
        (Axis::Z, -1),
        (Axis::Z, 1),
        (Axis::X, -1),
        (Axis::X, 1),
    ] {
        let count = count(random);
        particles_on_block_face(
            pos,
            face,
            count,
            0.55,
            random,
            |rng| std::array::from_fn(|_| -0.5 + rng.next_double()),
            &mut emit,
        );
    }
}

pub fn particles_along_axis(
    pos: BlockPos,
    axis: Axis,
    count: i32,
    radius: f64,
    random: &mut impl ParticleRandom,
    mut emit: impl FnMut(ParticleSample),
) {
    let center = center(pos);
    let axis = axis as usize;
    for _ in 0..count {
        let position = std::array::from_fn(|i| {
            center[i] + signed(random) * if i == axis { 0.5 } else { radius }
        });
        let mut velocity = [0.0; 3];
        velocity[axis] = signed(random);
        emit(ParticleSample { position, velocity });
    }
}

pub fn particle_below(pos: BlockPos, random: &mut impl ParticleRandom) -> ParticleSample {
    let [x, y, z] = pos.map(f64::from);
    ParticleSample {
        position: [x + random.next_double(), y - 0.05, z + random.next_double()],
        velocity: [0.0; 3],
    }
}

pub fn particles(
    pos: BlockPos,
    count: i32,
    spread: [f64; 2],
    random: &mut impl ParticleRandom,
    mut allowed_below: impl FnMut(BlockPos) -> bool,
    mut emit: impl FnMut(ParticleSample),
) {
    let [x, y, z] = pos.map(f64::from);
    let [width, height] = spread;
    for _ in 0..count {
        let velocity = std::array::from_fn(|_| random.next_gaussian() * 0.02);
        let position = [
            x + (0.5 - width) + random.next_double() * width * 2.0,
            y + random.next_double() * height,
            z + (0.5 - width) + random.next_double() * width * 2.0,
        ];
        let below = Axis::Y.offset(position.map(|coordinate| coordinate.floor() as i32), -1);
        if allowed_below(below) {
            emit(ParticleSample { position, velocity });
        }
    }
}

pub fn particles_in_block(
    pos: BlockPos,
    count: i32,
    shape_max_y: Option<f64>,
    random: &mut impl ParticleRandom,
    emit: impl FnMut(ParticleSample),
) {
    particles(
        pos,
        count,
        [0.5, shape_max_y.unwrap_or(1.0)],
        random,
        |_| true,
        emit,
    );
}

pub fn smash_attack_particles(
    pos: BlockPos,
    count: i32,
    random: &mut impl ParticleRandom,
    mut emit: impl FnMut(ParticleSample),
) {
    let [x, y, z] = center(pos);
    for (divisor, radius, speed) in [(3.0, 0.0, 0.2f32), (1.5, 3.5, 0.05f32)] {
        let total = (count as f32 / divisor).ceil() as i32;
        for index in 0..total {
            let index = f64::from(index);
            let position = [
                x + radius * index.cos() + random.next_gaussian() / 2.0,
                y + 0.5,
                z + radius * index.sin() + random.next_gaussian() / 2.0,
            ];
            let velocity = std::array::from_fn(|_| random.next_gaussian() * f64::from(speed));
            emit(ParticleSample { position, velocity });
        }
    }
}
