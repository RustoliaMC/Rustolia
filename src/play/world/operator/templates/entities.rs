use super::*;

#[derive(Clone)]
pub(super) struct TemplateEntity {
    pos: [f64; 3],
    nbt: Compound,
}

pub(super) fn read(tag: Option<&Tag>) -> Vec<TemplateEntity> {
    let Some(Tag::List(entries)) = tag else {
        return Vec::new();
    };
    entries.iter().filter_map(TemplateEntity::read).collect()
}

fn doubles(pos: [f64; 3]) -> Tag {
    Tag::List(pos.map(|value| Tag::Double(value.to_bits())).into())
}

impl TemplateEntity {
    fn read(tag: &Tag) -> Option<Self> {
        let Tag::Compound(fields) = tag else {
            return None;
        };
        let Tag::List(pos) = fields.get("pos")? else {
            return None;
        };
        let &[Tag::Double(x), Tag::Double(y), Tag::Double(z)] = pos.as_slice() else {
            return None;
        };
        let pos = [x, y, z].map(f64::from_bits);
        read_vector(fields.get("blockPos")).ok()?;
        let Tag::Compound(nbt) = fields.get("nbt")? else {
            return None;
        };
        pos.into_iter().all(f64::is_finite).then(|| Self {
            pos,
            nbt: nbt.clone(),
        })
    }

    pub(super) fn capture(pos: [f64; 3], origin: Pos, mut nbt: Compound) -> Tag {
        let pos = std::array::from_fn(|axis| pos[axis] - f64::from(origin[axis]));
        nbt.remove("UUID");
        Tag::Compound(
            [
                ("pos", doubles(pos)),
                ("blockPos", vector(pos.map(|value| value.floor() as i32))),
                ("nbt", Tag::Compound(nbt)),
            ]
            .into_iter()
            .collect(),
        )
    }

    pub(super) fn place(
        mut self,
        area: &EditableArea<'_>,
        sim: &mobs::Simulation,
        origin: Pos,
        mirror: Mirror,
        rotation: Rotation,
    ) {
        let local = transform(self.pos, mirror, rotation);
        let pos = std::array::from_fn(|axis| f64::from(origin[axis]) + local[axis]);
        if area.key(pos.map(|value| value.floor() as i32)).is_err() {
            return;
        }
        let (yaw, pitch) = match self.nbt.get("Rotation") {
            Some(Tag::List(values)) => match values.as_slice() {
                &[Tag::Float(yaw), Tag::Float(pitch)] => {
                    (f32::from_bits(yaw), f32::from_bits(pitch))
                }
                _ => return,
            },
            None => (0., 0.),
            _ => return,
        };
        let yaw = transform_yaw(yaw, mirror, rotation);
        self.nbt.insert(
            "Rotation",
            Tag::List([yaw, pitch].map(|value| Tag::Float(value.to_bits())).into()),
        );
        sim.place_template_entity(pos, self.nbt);
    }
}

fn transform([mut x, y, mut z]: [f64; 3], mirror: Mirror, rotation: Rotation) -> [f64; 3] {
    match mirror {
        Mirror::None => (),
        Mirror::LeftRight => z = 1. - z,
        Mirror::FrontBack => x = 1. - x,
    }
    match rotation {
        Rotation::None => [x, y, z],
        Rotation::Clockwise90 => [1. - z, y, x],
        Rotation::Clockwise180 => [1. - x, y, 1. - z],
        Rotation::Counterclockwise90 => [z, y, 1. - x],
    }
}

fn transform_yaw(yaw: f32, mirror: Mirror, rotation: Rotation) -> f32 {
    let mut wrapped = yaw % 360.;
    if wrapped >= 180. {
        wrapped -= 360.;
    } else if wrapped < -180. {
        wrapped += 360.;
    }
    let mirrored = match mirror {
        Mirror::None => wrapped,
        Mirror::FrontBack => -wrapped,
        Mirror::LeftRight => 180. - wrapped,
    };
    (wrapped + 90. * rotation.id() as f32) + (mirrored - yaw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operator_template_entity_layout_and_transforms() {
        let original = [11.25, 65.5, -2.75];
        let nbt = [
            ("id", Tag::String("minecraft:pig".into())),
            ("UUID", Tag::IntArray(vec![1, 2, 3, 4])),
            ("Pos", doubles(original)),
        ]
        .into_iter()
        .collect();
        let saved = TemplateEntity::capture(original, [10, 65, -3], nbt);
        let Tag::Compound(fields) = &saved else {
            panic!()
        };
        assert_eq!(fields.get("blockPos"), Some(&vector([1, 0, 0])));
        let entity = TemplateEntity::read(&saved).unwrap();
        assert_eq!(entity.pos, [1.25, 0.5, 0.25]);
        assert_eq!(entity.nbt.get("UUID"), None);
        assert_eq!(entity.nbt.get("Pos"), Some(&doubles(original)));
        assert_eq!(
            transform(entity.pos, Mirror::FrontBack, Rotation::Clockwise90),
            [0.75, 0.5, -0.25]
        );
        assert_eq!(
            transform_yaw(30., Mirror::FrontBack, Rotation::Clockwise90),
            60.
        );
        assert_eq!(
            transform_yaw(30., Mirror::LeftRight, Rotation::Counterclockwise90),
            420.
        );
    }
}
