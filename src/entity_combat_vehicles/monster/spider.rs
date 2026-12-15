//! Cave spider specialization of the common spider behavior.

use super::{Difficulty, Enemy, Vec3};

pub struct CaveSpider;

impl Enemy for CaveSpider {}

impl CaveSpider {
    pub const MAX_HEALTH: f64 = 12.;

    pub fn hurt_target(
        parent_hit: bool,
        living_target: bool,
        difficulty: Difficulty,
        apply_poison: impl FnOnce(u16),
    ) -> bool {
        if parent_hit && living_target {
            match difficulty {
                Difficulty::Normal => apply_poison(140),
                Difficulty::Hard => apply_poison(300),
                _ => {}
            }
        }
        parent_hit
    }

    pub fn finalize_spawn<T>(group: Option<T>) -> Option<T> {
        group
    }

    pub fn vehicle_attachment_point(
        vehicle_width: f32,
        spider_width: f32,
        scale: f32,
        parent_attachment: impl FnOnce() -> Vec3,
    ) -> Vec3 {
        if vehicle_width <= spider_width {
            Vec3::new(0., 0.21875 * f64::from(scale), 0.)
        } else {
            parent_attachment()
        }
    }
}
