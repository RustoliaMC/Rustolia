//! Ordinary and hanging signs with literal player editing and NBT-backed
//! plugin text.
use super::{ChunkData, Compound, PUBLIC_BUKKIT_VALUES, Tag, tile_data};
use crate::chat::ComponentSerialization;
use crate::player_data::DYE_COLORS;
use crate::protocol::invalid;
use std::io;
use std::sync::Arc;

pub const SIGN: &str = "minecraft:sign";
pub const HANGING_SIGN: &str = "minecraft:hanging_sign";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sign {
    pub front: SignText,
    pub back: SignText,
    pub waxed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignText {
    pub lines: [String; 4],
    pub filtered: Option<[String; 4]>,
    pub color: String,
    pub glowing: bool,
    rich: Option<Box<RichLines>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RichLines {
    raw: [Option<Tag>; 4],
    filtered: [Option<Tag>; 4],
}

impl Default for SignText {
    fn default() -> Self {
        Self {
            lines: Default::default(),
            filtered: None,
            color: "black".into(),
            glowing: false,
            rich: None,
        }
    }
}

fn flag(value: Option<&Tag>) -> io::Result<bool> {
    match value {
        None | Some(Tag::Byte(0)) => Ok(false),
        Some(Tag::Byte(1)) => Ok(true),
        _ => Err(invalid("invalid sign flag")),
    }
}

fn read_lines(tag: &Tag) -> io::Result<([String; 4], [Option<Tag>; 4])> {
    let Tag::List(entries) = tag else {
        return Err(invalid("expected sign messages"));
    };
    let mut lines: [String; 4] = Default::default();
    let mut rich: [Option<Tag>; 4] = Default::default();
    if entries.len() != lines.len() {
        return Err(invalid("expected four sign messages"));
    }
    for (index, entry) in entries.iter().enumerate() {
        if let Tag::String(text) = entry {
            lines[index] =
                String::from_utf16(text.as_utf16()).map_err(|_| invalid("invalid sign text"))?;
            if !lines[index].trim_start().starts_with(['{', '[']) {
                continue;
            }
        } else {
            ComponentSerialization::from_nbt(entry)
                .map_err(|_| invalid("invalid rich sign component"))?;
        }
        rich[index] = Some(entry.clone());
    }
    Ok((lines, rich))
}

fn messages(lines: &[String; 4], rich: Option<&[Option<Tag>; 4]>) -> io::Result<Tag> {
    let mut messages = Vec::with_capacity(4);
    for (index, text) in lines.iter().enumerate() {
        if let Some(tag) = rich.and_then(|lines| lines[index].as_ref()) {
            messages.push(tag.clone());
            continue;
        }
        // A failed modified UTF-8 write must never silently erase a line.
        let limit = u16::MAX as usize;
        if text.len() > limit
            || text
                .encode_utf16()
                .map(|unit| match unit {
                    1..=127 => 1,
                    0 | 128..=2047 => 2,
                    _ => 3,
                })
                .sum::<usize>()
                > limit
        {
            return Err(invalid("sign message exceeds NBT string limit"));
        }
        let literal = Tag::String(text.as_str().into());
        // Preserve the literal meaning of a player edit that resembles
        // legacy JSON, including JSON carrying a click event.
        let entry = if text.trim_start().starts_with(['{', '[']) {
            Tag::Compound([("text", literal)].into_iter().collect())
        } else {
            literal
        };
        messages.push(entry);
    }
    Ok(Tag::List(messages))
}

impl SignText {
    pub fn has_message(&self) -> bool {
        self.lines.iter().any(|line| !line.is_empty())
            || self
                .rich
                .as_ref()
                .is_some_and(|rich| rich.raw.iter().any(Option::is_some))
    }

    fn allowed(ch: char) -> bool {
        ch >= ' ' && ch != '§' && ch != '\u{7f}'
    }

    pub(crate) fn filtered_line(raw: &str) -> String {
        raw.chars().filter(|&ch| Self::allowed(ch)).collect()
    }

    /// For an unfiltered player, Paper keeps the raw line and a separate
    /// StringUtil.filterText version. A changed SignChangeEvent line replaces both.
    pub fn set_lines(&mut self, mut raw: [String; 4], edited: [String; 4]) {
        for (line, replacement) in raw.iter_mut().zip(&edited) {
            if line == replacement {
                line.retain(Self::allowed);
            } else {
                line.clone_from(replacement);
            }
        }
        self.filtered = (raw != edited).then_some(raw);
        self.lines = edited;
        self.rich = None;
    }

    pub(crate) fn set_component_lines(&mut self, raw: [String; 4], edited: [Option<Tag>; 4]) {
        self.set_lines(raw.clone(), raw);
        let mut edited = edited.map(|tag| {
            let tag = tag?;
            let component = ComponentSerialization::from_nbt(&tag).ok()?;
            let rich = (!matches!(tag, Tag::String(_))).then_some(tag);
            Some((component.get_string(), rich))
        });
        for (index, edit) in edited.iter_mut().enumerate() {
            if let Some((text, _)) = edit {
                self.lines[index].clone_from(text);
                if let Some(filtered) = &mut self.filtered {
                    filtered[index].clone_from(text);
                }
            }
        }
        if self.filtered.as_ref() == Some(&self.lines) {
            self.filtered = None;
        }
        let raw = edited.map(|edit| edit.and_then(|(_, tag)| tag));
        if raw.iter().any(Option::is_some) {
            self.rich = Some(Box::new(RichLines {
                filtered: raw.clone(),
                raw,
            }));
        }
    }

    fn read(tag: Option<&Tag>) -> io::Result<Self> {
        let Some(tag) = tag else {
            return Ok(Self::default());
        };
        let Tag::Compound(data) = tag else {
            return Err(invalid("invalid sign side"));
        };
        if data.iter().any(|(key, _)| {
            !(*key == "messages"
                || *key == "filtered_messages"
                || *key == "color"
                || *key == "has_glowing_text")
        }) {
            return Err(invalid("unsupported sign side data"));
        }
        let (lines, raw) = read_lines(
            data.get("messages")
                .ok_or_else(|| invalid("missing sign messages"))?,
        )?;
        let (filtered, filtered_rich) =
            match data.get("filtered_messages").map(read_lines).transpose()? {
                Some((other, preserved)) if other != lines || preserved != raw => {
                    (Some(other), preserved)
                }
                _ => (None, Default::default()),
            };
        let rich = raw
            .iter()
            .chain(&filtered_rich)
            .any(Option::is_some)
            .then(|| {
                Box::new(RichLines {
                    raw,
                    filtered: filtered_rich,
                })
            });
        let color = match data.get("color") {
            None => "black",
            Some(Tag::String(name)) => DYE_COLORS
                .into_iter()
                .find(|&dye| *name == dye)
                .ok_or_else(|| invalid("unknown sign dye"))?,
            _ => return Err(invalid("invalid sign color")),
        };
        Ok(Self {
            lines,
            filtered,
            color: color.into(),
            glowing: flag(data.get("has_glowing_text"))?,
            rich,
        })
    }

    fn encode(&self) -> io::Result<Tag> {
        if !DYE_COLORS.contains(&self.color.as_str()) {
            return Err(invalid("unknown sign dye"));
        }
        let mut fields = Compound::new();
        fields.insert("has_glowing_text", Tag::Byte(self.glowing.into()));
        fields.insert("color", Tag::String(self.color.as_str().into()));
        let raw = messages(&self.lines, self.rich.as_ref().map(|rich| &rich.raw))?;
        let filtered = self
            .filtered
            .as_ref()
            .map(|lines| messages(lines, self.rich.as_ref().map(|rich| &rich.filtered)))
            .transpose()?
            .filter(|filtered| *filtered != raw);
        fields.insert("messages", raw);
        if let Some(filtered) = filtered {
            fields.insert("filtered_messages", filtered);
        }
        Ok(Tag::Compound(fields))
    }
}

impl Sign {
    /// Standing and ordinary wall signs only.
    pub fn is_sign(id: &str) -> bool {
        Self::entity_id(id) == Some(SIGN)
    }

    pub fn is_hanging(id: &str) -> bool {
        Self::entity_id(id) == Some(HANGING_SIGN)
    }

    /// BlockEntityTypes.SIGN and HANGING_SIGN each cover two blocks per wood.
    pub fn entity_id(id: &str) -> Option<&'static str> {
        let path = id.strip_prefix("minecraft:")?.strip_suffix("_sign")?;
        let (base, kind) = match path.strip_suffix("_hanging") {
            Some(base) => (base, HANGING_SIGN),
            None => (path, SIGN),
        };
        match base.strip_suffix("_wall").unwrap_or(base) {
            "oak" | "spruce" | "birch" | "acacia" | "cherry" | "jungle" | "dark_oak"
            | "pale_oak" | "crimson" | "warped" | "mangrove" | "bamboo" | "poplar" => Some(kind),
            _ => None,
        }
    }

    pub fn side(&self, front: bool) -> &SignText {
        if front { &self.front } else { &self.back }
    }

    pub fn side_mut(&mut self, front: bool) -> &mut SignText {
        if front {
            &mut self.front
        } else {
            &mut self.back
        }
    }

    /// Read an unpacked standing or wall sign.
    pub fn from_nbt(fields: &Compound) -> io::Result<Self> {
        Self::from_nbt_for(fields, SIGN)
    }

    /// The caller supplies the entity type derived from the block palette.
    pub fn from_nbt_for(fields: &Compound, kind: &str) -> io::Result<Self> {
        Self::validate_record(fields, kind)?;
        Ok(Self {
            front: SignText::read(fields.get("front_text"))?,
            back: SignText::read(fields.get("back_text"))?,
            waxed: flag(fields.get("is_waxed"))?,
        })
    }

    fn validate_record(fields: &Compound, kind: &str) -> io::Result<()> {
        if !matches!(kind, SIGN | HANGING_SIGN)
            || !matches!(fields.get("id"), Some(Tag::String(id)) if *id == kind)
            || ["x", "y", "z"]
                .iter()
                .any(|key| !matches!(fields.get(key), Some(Tag::Int(_))))
            || fields.iter().any(|(key, value)| {
                if *key == "components" {
                    !matches!(value, Tag::Compound(data) if data.is_empty())
                } else if *key == PUBLIC_BUKKIT_VALUES {
                    !matches!(value, Tag::Compound(_))
                } else if *key == "allow_op_features" {
                    flag(Some(value)).is_err()
                } else if *key == "keepPacked" {
                    !matches!(value, Tag::Byte(0))
                } else {
                    !(*key == "id"
                        || *key == "x"
                        || *key == "y"
                        || *key == "z"
                        || *key == "front_text"
                        || *key == "back_text"
                        || *key == "is_waxed")
                }
            })
        {
            return Err(invalid("unsupported sign block entity"));
        }
        Ok(())
    }

    pub(crate) fn command_messages<'a>(
        fields: &'a Compound,
        kind: &str,
        front: bool,
        filtered: bool,
    ) -> io::Result<(bool, &'a [Tag])> {
        Self::validate_record(fields, kind)?;
        let trusted = flag(fields.get("allow_op_features"))?;
        let key = if front { "front_text" } else { "back_text" };
        let Some(Tag::Compound(side)) = fields.get(key) else {
            return Ok((trusted, &[]));
        };
        SignText::read(fields.get(key))?;
        let messages = if filtered {
            side.get("filtered_messages")
                .or_else(|| side.get("messages"))
        } else {
            side.get("messages")
        };
        let Some(Tag::List(messages)) = messages else {
            return Err(invalid("missing sign messages"));
        };
        Ok((trusted, messages))
    }

    pub(crate) fn client_tag(fields: &Compound, kind: &str) -> io::Result<Compound> {
        Self::from_nbt_for(fields, kind)?.update_tag()
    }

    pub(crate) fn plugin_tag(fields: &Compound) -> io::Result<Compound> {
        Self {
            front: SignText::read(fields.get("front_text"))?,
            back: SignText::read(fields.get("back_text"))?,
            waxed: flag(fields.get("is_waxed"))?,
        }
        .update_tag()
    }

    /// The sign fields shared by persistence and block-entity updates.
    pub fn update_tag(&self) -> io::Result<Compound> {
        Ok([
            ("front_text", self.front.encode()?),
            ("is_waxed", Tag::Byte(self.waxed.into())),
            ("back_text", self.back.encode()?),
        ]
        .into_iter()
        .collect())
    }

    pub fn to_nbt(&self, pos: [i32; 3]) -> io::Result<Compound> {
        self.to_nbt_for(pos, SIGN)
    }

    pub fn to_nbt_for(&self, [x, y, z]: [i32; 3], kind: &str) -> io::Result<Compound> {
        if !matches!(kind, SIGN | HANGING_SIGN) {
            return Err(invalid("unknown sign entity type"));
        }
        Ok([
            ("z", Tag::Int(z)),
            ("id", Tag::String(kind.into())),
            ("y", Tag::Int(y)),
            ("x", Tag::Int(x)),
            ("front_text", self.front.encode()?),
            ("keepPacked", Tag::Byte(0)),
            ("is_waxed", Tag::Byte(self.waxed.into())),
            ("components", Tag::Compound(Compound::new())),
            ("back_text", self.back.encode()?),
        ]
        .into_iter()
        .collect())
    }
}

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "missing sign block entity")
}

struct SignSlot {
    kind: &'static str,
    entry: Option<(usize, Sign)>,
}

impl ChunkData {
    /// A copied editor requires both complete sides and an exact
    /// entity family. Missing fields must never turn into writable defaults.
    pub(crate) fn copied_sign(
        &self,
        pos: [i32; 3],
        registry: &crate::registry::RegistrySnapshot,
    ) -> Option<Sign> {
        let (state, root) = self.copied_record(pos, registry)?;
        let kind = Sign::entity_id(&state.name().to_string_lossy())?;
        if matches!(state.clone().into_tag(), Tag::Compound(fields)
            if fields.len() != 2 || fields.get("id").is_none())
        {
            return None;
        }
        let sign = Sign::from_nbt_for(root, kind).ok()?;
        let known = sign.to_nbt_for(pos, kind).ok()?;
        super::furnace::complete_record(root, &known).then_some(sign)
    }

    /// The owner already checked copied_sign on this exact snapshot. Only
    /// replace the submitted side's messages, retaining dye, glow, the
    /// other side, and the stored click-action trust flag.
    pub(crate) fn set_copied_sign_lines(
        &mut self,
        pos: [i32; 3],
        front: bool,
        side: &SignText,
    ) -> io::Result<()> {
        let (index, old) = self.find_sign(pos)?.entry.ok_or_else(missing)?;
        if old.waxed {
            return Err(invalid("waxed copied sign"));
        }
        let text = messages(&side.lines, None)?;
        let filtered = side
            .filtered
            .as_ref()
            .map(|lines| messages(lines, None))
            .transpose()?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            return Err(missing());
        };
        let Tag::Compound(root) = &mut entries[index] else {
            return Err(missing());
        };
        let key = if front { "front_text" } else { "back_text" };
        let Some(Tag::Compound(fields)) = root.get_mut(key) else {
            return Err(missing());
        };
        fields.insert("messages", text);
        if let Some(filtered) = filtered {
            fields.insert("filtered_messages", filtered);
        } else {
            fields.remove("filtered_messages");
        }
        self.advance_sign_revision();
        Ok(())
    }

    pub(crate) fn sign_client_tag(&self, pos: [i32; 3], kind: &str) -> io::Result<Compound> {
        let fields = self.tile_record(pos, kind)?;
        Sign::client_tag(fields, kind)
    }

    pub(crate) fn remove_plugin_sign(&mut self, pos: [i32; 3], kind: &str) -> io::Result<()> {
        let (index, fields) = self.find_block_entity_id(pos, kind)?.ok_or_else(missing)?;
        Sign::client_tag(fields, kind)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            return Err(missing());
        };
        entries.remove(index);
        Ok(())
    }

    fn find_sign(&self, pos @ [x, y, z]: [i32; 3]) -> io::Result<SignSlot> {
        let kind = self
            .block(x, y, z)
            .and_then(|state| Sign::entity_id(&state.name().to_string_lossy()))
            .ok_or_else(|| invalid("expected a sign block"))?;
        let entry = self
            .find_block_entity_id(pos, kind)?
            .map(|(index, data)| Sign::from_nbt_for(data, kind).map(|sign| (index, sign)))
            .transpose()?;
        Ok(SignSlot { kind, entry })
    }

    pub fn sign(&self, x: i32, y: i32, z: i32) -> io::Result<Sign> {
        Ok(self.find_sign([x, y, z])?.entry.ok_or_else(missing)?.1)
    }

    pub fn set_sign(&mut self, x: i32, y: i32, z: i32, sign: &Sign) -> io::Result<()> {
        let pos = [x, y, z];
        let SignSlot {
            kind,
            entry: previous,
        } = self.find_sign(pos)?;
        if previous.as_ref().is_some_and(|(_, old)| old == sign) {
            return Ok(());
        }
        let mut next = sign.to_nbt_for(pos, kind)?;
        if previous.is_some() {
            let root = self.tile_record(pos, kind)?;
            for key in [PUBLIC_BUKKIT_VALUES, "allow_op_features"] {
                if let Some(value) = root.get(key) {
                    next.insert(key, value.clone());
                }
            }
        }
        let next = Tag::Compound(next);
        if self.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(Vec::new()));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        if let Some((index, _)) = previous {
            entries[index] = next;
        } else {
            entries.push(next);
        }
        Ok(())
    }

    pub fn remove_sign(&mut self, x: i32, y: i32, z: i32) -> io::Result<Sign> {
        let pos = [x, y, z];
        let SignSlot { kind, entry } = self.find_sign(pos)?;
        let (index, value) = entry.ok_or_else(missing)?;
        if !tile_data(self.tile_record(pos, kind)?)?.is_empty() {
            return Err(invalid("removing sign would discard persistent data"));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        Ok(value)
    }

    /// Text-only owner edits need a fresh client snapshot. Placement and
    /// removal already advance the revision when set_block changes the palette.
    pub(crate) fn advance_sign_revision(&mut self) {
        self.block_revision = self.block_revision.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::BlockState;
    use crate::region::ChunkPos;

    #[test]
    fn sign_edits_filter_only_unchanged_event_lines() {
        let raw = ["a\n§b\u{7f}🌲", "c\td", "ef", ""].map(String::from);
        let mut edited = raw.clone();
        edited[1] = "event§".into();
        let mut sign = Sign::default();
        sign.back.set_lines(raw, edited.clone());
        assert_eq!(sign.back.lines, edited);
        let filtered = sign.back.filtered.as_ref().unwrap();
        assert_eq!(filtered[0], "ab🌲");
        assert_eq!(filtered[1], "event§");
        let clean = edited.map(|s| SignText::filtered_line(&s));
        sign.back.set_lines(clean.clone(), clean);
        assert!(sign.back.filtered.is_none());
        sign.back.lines[0] = "🌲".repeat(10_923);
        assert!(sign.update_tag().is_err());
    }

    #[test]
    fn hanging_sign_entity_id_follows_the_palette_and_mismatches_are_opaque() {
        let pos = [-2, 64, 1];
        let mut chunk =
            ChunkData::new_flat(ChunkPos::new(-1, 0), 4, 1, &[], "minecraft:plains").unwrap();
        let mut sign = Sign::default();
        sign.back.lines[0] = "Welcome".into();
        sign.front.glowing = true;
        for (block, kind) in [
            ("minecraft:oak_sign", SIGN),
            ("minecraft:pale_oak_wall_sign", SIGN),
            ("minecraft:dark_oak_hanging_sign", HANGING_SIGN),
            ("minecraft:oak_wall_hanging_sign", HANGING_SIGN),
            ("minecraft:poplar_wall_hanging_sign", HANGING_SIGN),
        ] {
            assert_eq!(Sign::is_sign(block), kind == SIGN);
            assert_eq!(Sign::is_hanging(block), kind == HANGING_SIGN);
            chunk.set_block(-2, 64, 1, BlockState::new(block)).unwrap();
            chunk.set_sign(-2, 64, 1, &sign).unwrap();
            let stored = sign.to_nbt_for(pos, kind).unwrap();
            assert_eq!(
                chunk.block_entities().unwrap(),
                [Tag::Compound(stored.clone())]
            );
            assert_eq!(Sign::from_nbt(&stored).is_ok(), kind == SIGN);
            assert_eq!(chunk.sign(-2, 64, 1).unwrap(), sign);

            let other = if kind == SIGN {
                "minecraft:oak_hanging_sign"
            } else {
                "minecraft:oak_sign"
            };
            chunk.set_block(-2, 64, 1, BlockState::new(other)).unwrap();
            assert!(chunk.sign(-2, 64, 1).is_err());
            assert!(chunk.set_sign(-2, 64, 1, &Sign::default()).is_err());
            assert!(chunk.remove_sign(-2, 64, 1).is_err());
            assert_eq!(chunk.block_entities().unwrap(), [Tag::Compound(stored)]);
            chunk.set_block(-2, 64, 1, BlockState::new(block)).unwrap();
            assert_eq!(chunk.remove_sign(-2, 64, 1).unwrap(), sign);
        }
        assert!(sign.to_nbt_for(pos, "minecraft:barrel").is_err());
    }

    #[test]
    fn sign_storage_preserves_opaque_entities_and_prior_snapshots() {
        let pos = [-2, 64, 1];
        let mut chunk =
            ChunkData::new_flat(ChunkPos::new(-1, 0), 4, 1, &[], "minecraft:plains").unwrap();
        let mut sign = Sign::default();
        for block in [
            "minecraft:sign",
            "minecraft:oak_hanging_wall_sign",
            "other:oak_sign",
        ] {
            chunk.set_block(-2, 64, 1, BlockState::new(block)).unwrap();
            assert!(chunk.set_sign(-2, 64, 1, &sign).is_err());
        }
        chunk
            .set_block(-2, 64, 1, BlockState::new("minecraft:poplar_wall_sign"))
            .unwrap();
        chunk.set_sign(-2, 64, 1, &sign).unwrap();
        let previous = chunk.clone();
        sign.front.lines[0] = "updated".into();
        chunk.set_sign(-2, 64, 1, &sign).unwrap();
        assert_eq!(chunk.block_revision(), previous.block_revision());
        chunk.advance_sign_revision();
        assert_eq!(chunk.block_revision(), previous.block_revision() + 1);
        assert_eq!(previous.sign(-2, 64, 1).unwrap(), Sign::default());
        assert_eq!(chunk.remove_sign(-2, 64, 1).unwrap(), sign);

        let plain = sign.to_nbt(pos).unwrap();
        let mut rich = plain.clone();
        let Some(Tag::Compound(side)) = rich.get_mut("front_text") else {
            unreachable!()
        };
        let Some(Tag::List(lines)) = side.get_mut("messages") else {
            unreachable!()
        };
        lines[0] = Tag::Compound(
            [("click_event", Tag::Compound(Compound::new()))]
                .into_iter()
                .collect(),
        );
        let mut custom = plain.clone();
        custom.insert("PublicBukkitValues", Tag::Compound(Compound::new()));
        let mut op = plain;
        op.insert("allow_op_features", Tag::Byte(1));
        Arc::make_mut(&mut chunk.fields)
            .insert("block_entities", Tag::List(vec![Tag::Compound(custom)]));
        assert_eq!(chunk.sign(-2, 64, 1).unwrap(), sign);
        Arc::make_mut(&mut chunk.fields)
            .insert("block_entities", Tag::List(vec![Tag::Compound(op)]));
        assert_eq!(chunk.sign(-2, 64, 1).unwrap(), sign);
        chunk.set_sign(-2, 64, 1, &Sign::default()).unwrap();
        assert_eq!(
            chunk
                .tile_record(pos, SIGN)
                .unwrap()
                .get("allow_op_features"),
            Some(&Tag::Byte(1))
        );
        Arc::make_mut(&mut chunk.fields)
            .insert("block_entities", Tag::List(vec![Tag::Compound(rich)]));
        let before = chunk.fields.clone();
        assert!(chunk.sign(-2, 64, 1).is_err());
        assert!(chunk.set_sign(-2, 64, 1, &sign).is_err());
        assert!(chunk.remove_sign(-2, 64, 1).is_err());
        assert_eq!(chunk.fields, before);
    }
}

#[test]
fn rich_sign_faces_round_trip_and_plain_edit_only_replaces_its_side() -> io::Result<()> {
    let pos = [2, 64, 7];
    for kind in [SIGN, HANGING_SIGN] {
        let mut record = Sign::default().to_nbt_for(pos, kind)?;
        let Tag::Compound(back) = record.get_mut("back_text").unwrap() else {
            unreachable!()
        };
        let component = Tag::Compound(crate::nbt::snbt::compound(
            r##"{translate:"chat.type.text",with:["Ada",{text:"hello",color:"#45a9a4"}],bold:1b}"##,
        ).unwrap());
        let legacy = Tag::String(r#"{"text":"imported","italic":true}"#.into());
        back.insert(
            "messages",
            Tag::List(vec![
                component.clone(),
                legacy,
                Tag::String("".into()),
                Tag::String("".into()),
            ]),
        );
        back.insert(
            "filtered_messages",
            Tag::List(vec![
                component,
                Tag::String("filtered".into()),
                Tag::String("".into()),
                Tag::String("".into()),
            ]),
        );
        let back = Tag::Compound(back.clone());
        let encoded = crate::nbt::write_file(&record).map_err(io::Error::other)?;
        let loaded =
            crate::nbt::read_file(&encoded, Default::default()).map_err(io::Error::other)?;
        let mut sign = Sign::from_nbt_for(&loaded, kind)?;
        assert_eq!(sign.to_nbt_for(pos, kind)?, record);
        let changed = ["Player edit", "", "", ""].map(str::to_owned);
        sign.front.set_lines(changed.clone(), changed.clone());
        assert_eq!(sign.front.lines, changed);
        assert_eq!(sign.to_nbt_for(pos, kind)?.get("back_text"), Some(&back));
        let client = Sign::client_tag(&sign.to_nbt_for(pos, kind)?, kind)?;
        assert_eq!(client.get("back_text"), Some(&back));
    }
    Ok(())
}

#[test]
fn component_sign_edit_preserves_filtered_text_and_both_versions_of_the_replacement() {
    let mut text = SignText::default();
    let component = ComponentSerialization::from_json(&serde_json::json!({
        "translate": "block.minecraft.oak_sign",
        "color": "dark_green",
        "extra": [{"text":"!", "bold":true}]
    }))
    .unwrap();
    let tag = ComponentSerialization::to_nbt(&component).unwrap();
    text.set_component_lines(
        ["original".into(), "a§b".into(), "".into(), "".into()],
        [Some(tag.clone()), None, None, None],
    );
    let encoded = text.encode().unwrap();
    let Tag::Compound(encoded) = encoded else {
        panic!("expected a sign side")
    };
    for (key, unchanged) in [("messages", "a§b"), ("filtered_messages", "ab")] {
        let Tag::List(lines) = encoded.get(key).unwrap() else {
            panic!("expected messages")
        };
        assert_eq!(lines[0], tag);
        assert_eq!(lines[1], Tag::String(unchanged.into()));
    }
}
