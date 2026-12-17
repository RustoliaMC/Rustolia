use super::*;

impl Mob {
    pub(super) fn save_nautilus(&self, tag: &mut Compound) {
        let state = &self.nautilus;
        if let Some(owner) = self.horse.owner {
            tag.insert("Owner", player_tag(owner));
        }
        tag.insert("Sitting", Tag::Byte(0));
        if self.kind == Kind::ZombieNautilus {
            tag.insert(
                "variant",
                Tag::String(
                    if state.variant == 1 {
                        "minecraft:warm"
                    } else {
                        "minecraft:temperate"
                    }
                    .into(),
                ),
            );
        }
        if let Some((pos, radius)) = state.home {
            tag.insert("home_pos", Tag::IntArray(pos.to_vec()));
            tag.insert("home_radius", Tag::Int(radius));
        }
        let mut memories = Compound::new();
        for (key, value) in [
            ("minecraft:attack_target_cooldown", state.hunt),
            ("minecraft:charge_cooldown_ticks", state.cooldown),
        ] {
            if value > 0 {
                memories.insert(
                    key,
                    Tag::Compound([("value", Tag::Int(value))].into_iter().collect()),
                );
            }
        }
        if let Some((id, ttl)) = state.anger {
            memories.insert(
                "minecraft:angry_at",
                Tag::Compound(
                    [("value", player_tag(id)), ("ttl", Tag::Long(ttl))]
                        .into_iter()
                        .collect(),
                ),
            );
        }
        tag.insert(
            "Brain",
            Tag::Compound(
                [("memories", Tag::Compound(memories))]
                    .into_iter()
                    .collect(),
            ),
        );
        self.save_mount_equipment(tag);
    }

    pub(super) fn load_nautilus(&mut self, tag: &Compound) -> io::Result<()> {
        if self.kind == Kind::ZombieNautilus && self.age < 0 {
            return Err(invalid("zombie nautilus cannot be a baby"));
        }
        if let Some(Tag::IntArray(parts)) = tag.get("Owner") {
            self.horse.owner = Some(player_uuid(parts, self.uuid)?);
            self.horse.tamed = true;
        }
        if matches!(tag.get("variant"), Some(Tag::String(id)) if *id == "minecraft:warm") {
            self.nautilus.variant = 1;
        }
        if let (Some(Tag::IntArray(pos)), Some(&Tag::Int(radius @ (16 | 32)))) =
            (tag.get("home_pos"), tag.get("home_radius"))
        {
            let pos: [i32; 3] = pos
                .as_slice()
                .try_into()
                .map_err(|_| invalid("invalid nautilus home"))?;
            self.nautilus.home = Some((pos, radius));
        }
        if let Some(Tag::Compound(brain)) = tag.get("Brain")
            && let Some(Tag::Compound(memories)) = brain.get("memories")
        {
            let count = |key: &str| match memories.get(key) {
                Some(Tag::Compound(fields)) => match fields.get("value") {
                    Some(&Tag::Int(ticks @ 1..)) => ticks,
                    _ => 0,
                },
                _ => 0,
            };
            self.nautilus.hunt = count("minecraft:attack_target_cooldown");
            self.nautilus.cooldown = count("minecraft:charge_cooldown_ticks");
            if let Some(Tag::Compound(anger)) = memories.get("minecraft:angry_at")
                && let (Some(Tag::IntArray(parts)), Some(&Tag::Long(ttl @ 1..=400))) =
                    (anger.get("value"), anger.get("ttl"))
            {
                self.nautilus.anger = Some((player_uuid(parts, self.uuid)?, ttl));
            }
        }
        self.load_mount_equipment(tag)?;
        let mut canonical = Compound::new();
        self.save_nautilus(&mut canonical);
        for key in [
            "Owner",
            "Sitting",
            "variant",
            "home_pos",
            "home_radius",
            "Brain",
            "equipment",
            "drop_chances",
        ] {
            let valid = match (tag.get(key), canonical.get(key)) {
                (Some(original), Some(saved)) if key == "Brain" => matches_brain(
                    original,
                    saved,
                    &[
                        "minecraft:attack_target_cooldown",
                        "minecraft:charge_cooldown_ticks",
                        "minecraft:angry_at",
                    ],
                ),
                (original, saved) => original == saved,
            };
            if !valid {
                return Err(invalid("noncanonical nautilus state"));
            }
        }
        Ok(())
    }
}
