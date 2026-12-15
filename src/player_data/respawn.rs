//! ServerPlayer.RespawnConfig flattens LevelData.RespawnData and GlobalPos
//! into one player field. This is independent of the world's default spawn.
use super::{PlayerData, Tag, child, child_mut, invalid, string};
use std::io;

#[derive(Clone, Debug, PartialEq)]
pub struct RespawnConfig {
    pub dimension: String,
    pub pos: [i32; 3],
    /// Yaw and pitch in degrees. RespawnData.of wraps and clamps these
    /// when selecting a spawn. The saved-data codec validates the ranges.
    pub rotation: [f32; 2],
    pub forced: bool,
}

impl RespawnConfig {
    fn validate(&self) -> io::Result<()> {
        let [yaw, pitch] = self.rotation;
        if !(-180.0..=180.0).contains(&yaw) || !(-90.0..=90.0).contains(&pitch) {
            return Err(invalid("invalid personal respawn rotation"));
        }
        Ok(())
    }
}

fn dimension(id: &str) -> io::Result<String> {
    let id = if let Some(path) = id.strip_prefix(':') {
        format!("minecraft:{path}")
    } else if !id.contains(':') {
        format!("minecraft:{id}")
    } else {
        id.to_owned()
    };
    crate::level::dimension_path(".", &id)?;
    Ok(id)
}

// NbtOps accepts any NumericTag for the float and boolean codecs.
fn number(value: &Tag) -> io::Result<f64> {
    Ok(match *value {
        Tag::Byte(n) => n.into(),
        Tag::Short(n) => n.into(),
        Tag::Int(n) => n.into(),
        Tag::Long(n) => n as f64,
        Tag::Float(bits) => f32::from_bits(bits).into(),
        Tag::Double(bits) => f64::from_bits(bits),
        _ => return Err(invalid("expected numeric player field")),
    })
}

// BlockPos.CODEC uses a fixed-size INT_STREAM. NbtOps writes an int array
// and also accepts a numeric list using Number.intValue for each element.
fn position(value: Option<&Tag>) -> io::Result<[i32; 3]> {
    let coordinate = |tag: &Tag| match tag {
        Tag::Long(n) => Ok(*n as i32),
        _ => number(tag).map(|n| n as i32),
    };
    Ok(match value {
        Some(Tag::IntArray(v)) if v.len() == 3 => [v[0], v[1], v[2]],
        Some(Tag::List(v)) if v.len() == 3 => {
            [coordinate(&v[0])?, coordinate(&v[1])?, coordinate(&v[2])?]
        }
        Some(Tag::ByteArray(v)) if v.len() == 3 => [v[0], v[1], v[2]].map(|n| i32::from(n as i8)),
        Some(Tag::LongArray(v)) if v.len() == 3 => [v[0], v[1], v[2]].map(|n| n as i32),
        _ => return Err(invalid("expected three player block coordinates")),
    })
}

impl PlayerData {
    pub(crate) fn raid_omen_position(&self) -> io::Result<Option<[i32; 3]>> {
        self.root
            .get("raid_omen_position")
            .map(|saved| position(Some(saved)))
            .transpose()
    }

    pub(crate) fn set_raid_omen_position(&mut self, pos: Option<[i32; 3]>) -> io::Result<()> {
        if self.raid_omen_position()? != pos {
            if let Some(pos) = pos {
                self.root
                    .insert("raid_omen_position", Tag::IntArray(pos.to_vec()));
            } else {
                self.root.remove("raid_omen_position");
            }
        }
        Ok(())
    }

    // A deep-sleep veto sets Player.sleepCounter to Integer.MIN_VALUE.
    // Java writes the low signed short and sign-extends it on reload.
    pub(crate) fn sleep_ticks(&self) -> io::Result<i32> {
        if let Some(saved) = self.root.get("sleeping_pos") {
            position(Some(saved))?;
        }
        if let Some(&Tag::Short(timer)) = self.root.get("SleepTimer") {
            return Ok(i32::from(timer));
        }
        match super::integer(&self.root, "SleepTimer", 0)? {
            value @ 0..=109 => Ok(value),
            _ => Err(invalid("unsupported player sleep counter")),
        }
    }

    pub(crate) fn set_sleep(&mut self, ticks: i32, head: Option<[i32; 3]>) -> io::Result<()> {
        let previous = self.sleep_ticks()?;
        if (ticks > 109 && ticks != previous) || (head.is_some() && ticks > 100) {
            return Err(invalid("invalid player sleep counter"));
        }
        self.root.insert("SleepTimer", Tag::Short(ticks as i16));
        if let Some(head) = head {
            self.root
                .insert("sleeping_pos", Tag::IntArray(head.to_vec()));
        } else {
            self.root.remove("sleeping_pos");
        }
        Ok(())
    }

    pub fn respawn_config(&self) -> io::Result<Option<RespawnConfig>> {
        let Some(fields) = child(&self.root, "respawn")? else {
            return Ok(None);
        };
        let id = string(fields, "dimension")?
            .ok_or_else(|| invalid("missing personal respawn dimension"))?;
        let angle = |key| {
            let tag = fields
                .get(key)
                .ok_or_else(|| invalid("missing personal respawn angle"))?;
            number(tag).map(|n| n as f32)
        };
        let config = RespawnConfig {
            dimension: dimension(&id)?,
            pos: position(fields.get("pos"))?,
            rotation: [angle("yaw")?, angle("pitch")?],
            forced: fields.get("forced").map(number).transpose()?.unwrap_or(0.0) != 0.0,
        };
        config.validate()?;
        Ok(Some(config))
    }

    /// Keep unknown keys and the original numeric types on a no-op. Never
    /// overwrite a malformed compound or publish a partially validated edit.
    pub fn set_respawn_config(&mut self, config: Option<&RespawnConfig>) -> io::Result<()> {
        let current = self.respawn_config()?;
        let Some(config) = config else {
            self.root.remove("respawn");
            return Ok(());
        };
        config.validate()?;
        let id = dimension(&config.dimension)?;
        if current.as_ref().is_some_and(|old| {
            old.dimension == id
                && old.pos == config.pos
                && old.rotation == config.rotation
                && old.forced == config.forced
        }) {
            return Ok(());
        }
        let fields = child_mut(&mut self.root, "respawn");
        fields.insert("dimension", Tag::String(id.into()));
        fields.insert("pos", Tag::IntArray(config.pos.to_vec()));
        fields.insert("yaw", Tag::Float(config.rotation[0].to_bits()));
        fields.insert("pitch", Tag::Float(config.rotation[1].to_bits()));
        if config.forced {
            fields.insert("forced", Tag::Byte(1));
        } else {
            fields.remove("forced");
        }
        Ok(())
    }
}

#[test]
fn raid_omen_position_round_trips_independently_of_effects() -> io::Result<()> {
    let mut data = PlayerData::new_creative("Ada", [1; 16], Default::default())?;
    let origin = [-15, 65, -47];
    assert_eq!(data.raid_omen_position()?, None);
    data.set_raid_omen_position(Some(origin))?;
    assert_eq!(
        data.root.get("raid_omen_position"),
        Some(&Tag::IntArray(origin.to_vec()))
    );
    let mut restored = PlayerData::from_nbt(data.into_nbt(), [1; 16])?;
    restored.set_active_effects(&Default::default())?;
    assert_eq!(restored.raid_omen_position()?, Some(origin));
    restored.set_raid_omen_position(None)?;
    assert_eq!(restored.root.get("raid_omen_position"), None);
    restored
        .root
        .insert("raid_omen_position", Tag::IntArray(vec![3, 4]));
    let before = restored.root.clone();
    assert!(restored.set_raid_omen_position(None).is_err());
    assert_eq!(restored.root, before);
    Ok(())
}

#[cfg(test)]
#[test]
fn personal_respawn_preserves_extensions_and_validates_before_editing() -> io::Result<()> {
    let mut player = PlayerData::new_creative("Ada", [1; 16], Default::default())?;
    assert_eq!(player.respawn_config()?, None);
    let mut config = RespawnConfig {
        dimension: "minecraft:overworld".into(),
        pos: [-33, 66, 9],
        rotation: [180., -90.],
        forced: false,
    };
    player.set_respawn_config(Some(&config))?;
    let fields = child_mut(&mut player.root, "respawn");
    assert_eq!(fields.get("forced"), None);
    fields.insert("dimension", Tag::String("overworld".into()));
    fields.insert("pitch", Tag::Double((-90_f64).to_bits()));
    fields.insert("extra", Tag::Int(7));
    let before = player.root.clone();
    assert_eq!(player.respawn_config()?.as_ref(), Some(&config));
    player.set_respawn_config(Some(&config))?;
    assert_eq!(player.root, before);
    for rotation in [[181., 0.], [0., -91.], [f32::NAN, 0.]] {
        config.rotation = rotation;
        assert!(player.set_respawn_config(Some(&config)).is_err());
        assert_eq!(player.root, before);
    }
    config.rotation = [0., 0.];
    config.forced = true;
    player.set_respawn_config(Some(&config))?;
    let fields = child(&player.root, "respawn")?.unwrap();
    assert_eq!(fields.get("extra"), Some(&Tag::Int(7)));
    assert_eq!(fields.get("forced"), Some(&Tag::Byte(1)));
    let mut damaged = player.clone();
    child_mut(&mut damaged.root, "respawn").remove("yaw");
    let before = damaged.root.clone();
    assert!(damaged.set_respawn_config(None).is_err());
    assert_eq!(damaged.root, before);
    player.set_respawn_config(None)?;
    assert_eq!(player.root.get("respawn"), None);
    Ok(())
}

#[cfg(test)]
#[test]
fn player_sleep_checkpoint_keeps_the_head_until_wake() -> io::Result<()> {
    let mut player = PlayerData::new_creative("Ada", [1; 16], Default::default())?;
    let head = [-1, 64, 48];
    assert_eq!(player.sleep_ticks()?, 0);
    player.set_sleep(76, Some(head))?;
    let mut saved = PlayerData::from_nbt(player.into_nbt(), [1; 16])?;
    assert_eq!(saved.root.get("SleepTimer"), Some(&Tag::Short(76)));
    assert_eq!(
        saved.root.get("sleeping_pos"),
        Some(&Tag::IntArray(head.to_vec()))
    );
    assert_eq!(saved.sleep_ticks()?, 76);
    for offset in [0, 120, 32_768, 65_535] {
        saved.set_sleep(i32::MIN + offset, Some(head))?;
        assert_eq!(saved.sleep_ticks()?, i32::from(offset as i16));
    }
    saved.set_sleep(109, None)?;
    assert_eq!(saved.sleep_ticks()?, 109);
    assert_eq!(saved.root.get("sleeping_pos"), None);
    saved.set_sleep(0, None)?;
    assert_eq!(saved.root.get("SleepTimer"), Some(&Tag::Short(0)));
    saved.root.insert("sleeping_pos", Tag::IntArray(vec![1, 2]));
    let old = saved.root.clone();
    assert!(saved.set_sleep(60, Some(head)).is_err());
    assert_eq!(saved.root, old);
    Ok(())
}
