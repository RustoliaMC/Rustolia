// SPDX-License-Identifier: GPL-3.0-only
use crate::{Uuid, pdc::NamespacedKey, text::Component, world::Location};
#[derive(Clone, Debug)]
pub struct Entity {
    pub id: i32,
    pub uuid: Uuid,
    pub kind: NamespacedKey,
    pub location: Location,
    pub velocity: [f64; 3],
    pub custom_name: Option<Component>,
}
