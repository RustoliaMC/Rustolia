//! Displays are non-colliding decorations with an independent Anvil record.
//! Interaction and marker entities share the same lossless record storage.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::core_math::transform::{TransformComponents, Transformation};
use crate::entity_core::display::{
    BillboardConstraints, Brightness, ItemDisplayContext, TextAlign, TextFlags,
};
use crate::nbt::{Compound, Tag};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum DisplayKind {
    Block,
    Item,
    Text,
    Interaction,
    Marker,
}

impl DisplayKind {
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        match id {
            "minecraft:block_display" => Some(Self::Block),
            "minecraft:item_display" => Some(Self::Item),
            "minecraft:text_display" => Some(Self::Text),
            "minecraft:interaction" => Some(Self::Interaction),
            "minecraft:marker" => Some(Self::Marker),
            _ => None,
        }
    }

    pub(in crate::play) fn id(self) -> &'static str {
        match self {
            Self::Block => "minecraft:block_display",
            Self::Item => "minecraft:item_display",
            Self::Text => "minecraft:text_display",
            Self::Interaction => "minecraft:interaction",
            Self::Marker => "minecraft:marker",
        }
    }

    /// A marker lives only on the server and is never sent to a client.
    pub(in crate::play) fn tracked(self) -> bool {
        self != Self::Marker
    }
}

#[derive(Clone, Debug)]
pub(in crate::play) struct Display {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: EntityPose,
    pub kind: DisplayKind,
    pub metadata: Arc<[u8]>,
    pub item: Option<Arc<crate::player_data::Item>>,
    pub item_transform: u8,
    pub passengers: Vec<i32>,
    pub vehicle: Option<i32>,
    fields: Arc<Compound>,
}

pub(super) fn integer(fields: &Compound, key: &str, default: i32) -> io::Result<i32> {
    let Some(value) = fields.get(key) else {
        return Ok(default);
    };
    let n = summon::number(value)?;
    if n.fract() != 0. || !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&n) {
        return Err(invalid("invalid integer entity field"));
    }
    Ok(n as i32)
}

fn name<'a>(
    fields: &'a Compound,
    key: &str,
    default: &'a str,
) -> io::Result<std::borrow::Cow<'a, str>> {
    match fields.get(key) {
        None => Ok(default.into()),
        Some(Tag::String(s)) => Ok(s.to_string_lossy().into()),
        _ => Err(invalid("expected string display field")),
    }
}

pub(super) fn block_state(
    tag: &Tag,
    registry: &RegistrySnapshot,
) -> io::Result<(crate::chunk::BlockState, u32)> {
    let (id, properties) = match tag {
        Tag::String(id) => (id, None),
        Tag::Compound(fields) => {
            let Some(Tag::String(id)) = fields.get("id").or_else(|| fields.get("Name")) else {
                return Err(invalid("missing display block ID"));
            };
            let properties = match fields
                .get("properties")
                .or_else(|| fields.get("Properties"))
            {
                None => None,
                Some(Tag::Compound(properties)) => Some(properties),
                _ => return Err(invalid("invalid display block properties")),
            };
            (id, properties)
        }
        _ => return Err(invalid("invalid display block state")),
    };
    let mut id = id.to_string_lossy();
    if !id.contains(':') {
        id = format!("minecraft:{id}");
    }
    let default = registry
        .default_block_state(&id)
        .ok_or_else(|| invalid("unknown display block"))?;
    let mut state = crate::chunk::BlockState::new(id);
    if let Some(properties) = properties {
        if let Some(entry) = registry.block_state(default) {
            for (key, value) in &entry.properties {
                state = state.with_property(key.as_str(), value.as_str());
            }
        }
        for (key, value) in properties.iter() {
            let Tag::String(value) = value else {
                return Err(invalid("invalid display block property"));
            };
            state = state.with_property(key.clone(), value.clone());
        }
    }
    // Chunk reads may recover a malformed property by substituting the
    // default state. Entity commands must validate the complete palette.
    let id = if let Some(properties) = state.properties() {
        let pairs = properties
            .iter()
            .map(|(key, value)| {
                let Tag::String(value) = value else {
                    return Err(invalid("invalid block property"));
                };
                Ok((key.to_string_lossy(), value.to_string_lossy()))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let pairs = pairs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect::<Vec<_>>();
        registry
            .block_state_id(&state.name().to_string_lossy(), &pairs)
            .ok_or_else(|| invalid("unknown block state"))?
    } else {
        default
    };
    if id == default {
        state = crate::chunk::BlockState::new(state.name().clone());
    }
    Ok((state, id))
}

fn float(tag: &Tag) -> io::Result<f32> {
    let value = summon::number(tag)? as f32;
    if !value.is_finite() {
        return Err(invalid("display float out of range"));
    }
    Ok(value)
}

fn transform_json(tag: &Tag) -> io::Result<serde_json::Value> {
    match tag {
        Tag::Compound(fields) => {
            let entries = fields
                .iter()
                .map(|(key, value)| Ok((key.to_string_lossy(), transform_json(value)?)));
            Ok(serde_json::Value::Object(
                entries.collect::<io::Result<_>>()?,
            ))
        }
        Tag::List(values) => Ok(serde_json::Value::Array(
            values
                .iter()
                .map(transform_json)
                .collect::<io::Result<_>>()?,
        )),
        _ => Ok(serde_json::json!(float(tag)?)),
    }
}

fn transformation(fields: &Compound) -> io::Result<TransformComponents> {
    let Some(tag) = fields.get("transformation") else {
        return Ok(Default::default());
    };
    let value = Transformation::decode_extended(transform_json(tag)?).map_err(io::Error::other)?;
    let components = *value.components();
    if components
        .translation
        .into_iter()
        .chain(components.scale)
        .chain(components.left_rotation.0)
        .chain(components.right_rotation.0)
        .any(|n| !n.is_finite())
    {
        return Err(invalid("invalid display transformation"));
    }
    Ok(components)
}

pub(super) fn component(value: &Tag) -> io::Result<Vec<u8>> {
    crate::chat::ComponentSerialization::from_nbt(value).map_err(io::Error::other)?;
    crate::nbt::write_network(value).map_err(io::Error::other)
}

fn int_data(out: &mut Vec<u8>, id: u8, value: i32, default: i32) {
    if value != default {
        out.extend([id, 1]);
        crate::protocol::put_varint(out, value as u32 as usize);
    }
}

fn byte_data(out: &mut Vec<u8>, id: u8, value: u8, default: u8) {
    if value != default {
        out.extend([id, 0, value]);
    }
}

fn float_data<const N: usize>(
    out: &mut Vec<u8>,
    id: u8,
    serializer: u8,
    value: [f32; N],
    default: [f32; N],
) {
    if value.map(f32::to_bits) != default.map(f32::to_bits) {
        out.extend([id, serializer]);
        for n in value {
            out.extend(n.to_be_bytes());
        }
    }
}

impl Display {
    pub(super) fn load(id: i32, fields: Compound, registry: &RegistrySnapshot) -> io::Result<Self> {
        let record = EntityRecord::read(&fields)?;
        let kind =
            DisplayKind::from_id(&record.id).ok_or_else(|| invalid("unknown display type"))?;
        let num = |key, default| integer(&fields, key, default);
        let flag = |key| num(key, 0).map(|n| n != 0);
        let mut metadata = Vec::new();
        if kind.tracked() {
            let flags = u8::from(record.state.fire_ticks > 0)
                | u8::from(record.state.persistent_invisibility) << 5
                | u8::from(record.state.glowing) << 6;
            byte_data(&mut metadata, 0, flags, 0);
            if let Some(custom_name) = fields.get("CustomName") {
                metadata.extend([2, 6, 1]);
                metadata.extend(component(custom_name)?);
            }
            for (id, flag) in [
                (3, record.state.custom_name_visible),
                (4, record.state.silent),
                (5, record.state.no_gravity),
            ] {
                if flag {
                    metadata.extend([id, 8, 1]);
                }
            }
            int_data(&mut metadata, 7, record.state.ticks_frozen, 0);
        }
        if kind == DisplayKind::Interaction {
            // Interaction.DATA_WIDTH_ID, DATA_HEIGHT_ID and DATA_RESPONSE_ID.
            for (id, key) in [(8, "width"), (9, "height")] {
                let value = fields.get(key).map(float).transpose()?.unwrap_or(1.);
                if value < 0. {
                    return Err(invalid("negative interaction bounds"));
                }
                float_data(&mut metadata, id, 3, [value], [1.]);
            }
            for key in ["attack", "interaction"] {
                if let Some(tag) = fields.get(key) {
                    let Tag::Compound(click) = tag else {
                        return Err(invalid("invalid interaction record"));
                    };
                    if !matches!(click.get("player"), Some(Tag::IntArray(id)) if id.len()==4)
                        || !matches!(click.get("timestamp"), Some(Tag::Long(_)))
                    {
                        return Err(invalid("invalid interaction event"));
                    }
                }
            }
            if !matches!(num("response", 0)?, 0 | 1) {
                return Err(invalid("invalid interaction response"));
            }
            if flag("response")? {
                metadata.extend([10, 8, 1]);
            }
        }
        let shown = matches!(
            kind,
            DisplayKind::Block | DisplayKind::Item | DisplayKind::Text
        );
        if shown {
            Self::display_fields(&mut metadata, &fields)?;
        }
        let mut item = None;
        let mut item_transform = 0;
        match kind {
            DisplayKind::Interaction | DisplayKind::Marker => {}
            DisplayKind::Block => {
                if let Some(state) = fields.get("block_state") {
                    let (_, state) = block_state(state, registry)?;
                    if state != registry.default_block_state("minecraft:air").unwrap_or(0) {
                        metadata.extend([23, 14]);
                        crate::protocol::put_varint(&mut metadata, state as usize);
                    }
                }
            }
            DisplayKind::Item => {
                if let Some(tag) = fields.get("item") {
                    let Tag::Compound(raw) = tag else {
                        return Err(invalid("invalid display item"));
                    };
                    if !raw.is_empty() {
                        item = Some(Arc::new(summon::objects::item(raw.clone(), registry)?));
                    }
                }
                item_transform =
                    ItemDisplayContext::by_name(&name(&fields, "item_display", "none")?)
                        .ok_or_else(|| invalid("invalid item display transform"))?
                        .id();
            }
            DisplayKind::Text => {
                if let Some(text) = fields.get("text")
                    && !matches!(text, Tag::String(s) if *s == "")
                {
                    metadata.extend([23, 5]);
                    metadata.extend(component(text)?);
                }
                int_data(&mut metadata, 24, num("line_width", 200)?, 200);
                int_data(
                    &mut metadata,
                    25,
                    num("background", 0x40000000)?,
                    0x40000000,
                );
                byte_data(&mut metadata, 26, num("text_opacity", -1)? as u8, 255);
                let align = TextAlign::by_name(&name(&fields, "alignment", "center")?)
                    .ok_or_else(|| invalid("invalid text display alignment"))?;
                let flags = TextFlags::new(
                    flag("shadow")?,
                    flag("see_through")?,
                    flag("default_background")?,
                    align,
                );
                byte_data(&mut metadata, 27, flags.0, 0);
            }
        }
        Ok(Self {
            id,
            uuid: record.uuid,
            pose: record.pose,
            kind,
            metadata: metadata.into(),
            item,
            item_transform,
            passengers: Vec::new(),
            vehicle: None,
            fields: Arc::new(fields),
        })
    }

    /// Fields shared by the block, item and text displays.
    fn display_fields(metadata: &mut Vec<u8>, fields: &Compound) -> io::Result<()> {
        int_data(metadata, 8, integer(fields, "start_interpolation", 0)?, 0);
        int_data(
            metadata,
            9,
            integer(fields, "interpolation_duration", 0)?,
            0,
        );
        int_data(
            metadata,
            10,
            integer(fields, "teleport_duration", 0)?.clamp(0, 59),
            0,
        );
        let transform = transformation(fields)?;
        float_data(metadata, 11, 39, transform.translation, [0.; 3]);
        float_data(metadata, 12, 39, transform.scale, [1.; 3]);
        let identity = [0., 0., 0., 1.];
        float_data(metadata, 13, 40, transform.left_rotation.0, identity);
        float_data(metadata, 14, 40, transform.right_rotation.0, identity);
        let billboard = BillboardConstraints::by_name(&name(fields, "billboard", "fixed")?)
            .ok_or_else(|| invalid("invalid display billboard"))?;
        byte_data(metadata, 15, billboard.id(), 0);
        if let Some(brightness) = fields.get("brightness") {
            let Tag::Compound(brightness) = brightness else {
                return Err(invalid("invalid display brightness"));
            };
            let level = |key| u8::try_from(integer(brightness, key, -1)?).map_err(io::Error::other);
            let value = Brightness::new(level("block")?, level("sky")?)
                .ok_or_else(|| invalid("invalid display brightness"))?;
            int_data(metadata, 16, value.pack(), -1);
        }
        for (id, key, default) in [
            (17, "view_range", 1.),
            (18, "shadow_radius", 0.),
            (19, "shadow_strength", 1.),
            (20, "width", 0.),
            (21, "height", 0.),
        ] {
            let value = fields.get(key).map(float).transpose()?.unwrap_or(default);
            float_data(metadata, id, 3, [value], [default]);
        }
        int_data(
            metadata,
            22,
            integer(fields, "glow_color_override", -1)?,
            -1,
        );
        Ok(())
    }

    pub(super) fn save(&self) -> Compound {
        (*self.fields).clone()
    }

    /// Interaction.interact and Interaction.skipAttackInteraction store the
    /// last clicking player and game time. The result is the `response` flag
    /// that decides whether the click is consumed and the hand swings.
    pub(super) fn record_click(
        &mut self,
        attack: bool,
        player: [u8; 16],
        time: i64,
    ) -> Option<bool> {
        if self.kind != DisplayKind::Interaction {
            return None;
        }
        let words: [i32; 4] = std::array::from_fn(|i| {
            i32::from_be_bytes([
                player[4 * i],
                player[4 * i + 1],
                player[4 * i + 2],
                player[4 * i + 3],
            ])
        });
        let mut click = Compound::new();
        click.insert("player", Tag::IntArray(words.to_vec()));
        click.insert("timestamp", Tag::Long(time));
        let fields = Arc::make_mut(&mut self.fields);
        fields.insert(
            if attack { "attack" } else { "interaction" },
            Tag::Compound(click),
        );
        Some(integer(fields, "response", 0).is_ok_and(|n| n != 0))
    }
}

impl World {
    pub(in crate::play) fn displays(&self, view: TrackingView<'_>) -> Vec<Display> {
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        let displays = sim.displays.lock().unwrap();
        if displays.is_empty() {
            return Vec::new();
        }
        view.grid()
            .filter_map(|key| displays.get(&key))
            .flatten()
            .filter(|display| display.kind.tracked())
            .cloned()
            .collect()
    }
}

impl World {
    /// Records a player's click on an interaction entity. `None` means no
    /// such entity exists; `Some(response)` is whether the click is consumed.
    pub(in crate::play) fn click_interaction(
        &self,
        entity: i32,
        player: [u8; 16],
        attack: bool,
        time: i64,
    ) -> Option<bool> {
        if self.staged_copy() {
            return None;
        }
        let mobs = self.mobs.clone();
        let live = self.live.clone();
        let sim = mobs.get()?;
        if sim.displays.lock().unwrap().is_empty() {
            return None;
        }
        let actor = sim
            .players
            .trial_all_players()
            .into_iter()
            .find(|p| p.uuid == player)?;
        let center = ChunkPos::new(
            actor.pos[0].floor() as i32 >> 4,
            actor.pos[2].floor() as i32 >> 4,
        );
        self.call(center, move |chunks| {
            let sim = mobs.get()?;
            let actor = sim
                .players
                .trial_all_players()
                .into_iter()
                .find(|p| p.uuid == player && p.id == actor.id)?;
            if !live.owns(center)
                || ChunkPos::new(
                    actor.pos[0].floor() as i32 >> 4,
                    actor.pos[2].floor() as i32 >> 4,
                ) != center
            {
                return None;
            }
            let _publication = sim.rewards.read().unwrap();
            let mut displays = sim.displays.lock().unwrap();
            for key in grid(center) {
                if let Some(display) = displays
                    .get_mut(&key)
                    .and_then(|group| group.iter_mut().find(|d| d.id == entity))
                {
                    if !live.owns(key)
                        || chunks.get(&key).is_none_or(|c| {
                            !sim.gameplay_editable(c) || c.writing.strong_count() != 0
                        })
                    {
                        return None;
                    }
                    if !display.reachable(actor.eyes, if actor.creative { 8. } else { 6. }) {
                        return None;
                    }
                    return display.record_click(attack, player, time);
                }
            }
            None
        })
        .ok()
        .flatten()
    }
}

impl Display {
    pub(super) fn body(&self) -> crate::registry::CollisionBox {
        if self.kind != DisplayKind::Interaction {
            return crate::registry::CollisionBox {
                min: self.pose.pos,
                max: self.pose.pos,
            };
        }
        let size = |key| {
            self.fields
                .get(key)
                .and_then(|v| float(v).ok())
                .map_or(1., f64::from)
        };
        let r = size("width") / 2.;
        let [x, y, z] = self.pose.pos;
        crate::registry::CollisionBox {
            min: [x - r, y, z - r],
            max: [x + r, y + size("height"), z + r],
        }
    }

    fn reachable(&self, eye: [f64; 3], reach: f64) -> bool {
        self.kind == DisplayKind::Interaction && roster::combat::reachable(eye, &self.body(), reach)
    }

    fn packed(&self, all: &HashMap<i32, &Display>) -> Compound {
        let mut fields = self.save();
        let seats: Vec<_> = self
            .passengers
            .iter()
            .filter_map(|id| all.get(id))
            .map(|child| Tag::Compound(child.packed(all)))
            .collect();
        if !seats.is_empty() {
            fields.insert("Passengers", Tag::List(seats));
        }
        fields
    }
}

impl Simulation {
    pub(super) fn insert_display(&self, mut display: Display) {
        // Native checkpoints contain the complete tree under the root.
        // JavaTree has already allocated and linked its individual nodes.
        let mut pending = Vec::new();
        if display.fields.get("Passengers").is_some() {
            let mut root = display.clone();
            // Preserve the checkpoint verbatim if a legacy tree cannot
            // activate, including exhaustion of the runtime ID space.
            if root.unpack(self, &mut pending).is_ok() {
                display = root;
            } else {
                pending.clear();
            }
        }
        let mut groups = self.displays.lock().unwrap();
        let group = groups.entry(display.pose.chunk()).or_default();
        if let Some(vehicle) = display.vehicle
            && let Some(parent) = group.iter().find(|d| d.id == vehicle)
        {
            display.attach(parent.pose.pos);
        }
        group.push(display);
        group.extend(pending);
    }

    pub(super) fn display_records(&self) -> Vec<(i32, Compound)> {
        let displays = self.displays.lock().unwrap();
        let all: HashMap<_, _> = displays.values().flatten().map(|d| (d.id, d)).collect();
        let mut roots: Vec<_> = all.values().filter(|d| d.vehicle.is_none()).collect();
        roots.sort_unstable_by_key(|display| display.uuid);
        roots
            .into_iter()
            .map(|display| (display.id, display.packed(&all)))
            .collect()
    }
}

impl Display {
    fn attach(&mut self, pos: [f64; 3]) {
        self.pose.pos = pos;
        self.pose.motion = [0.; 3];
        let fields = Arc::make_mut(&mut self.fields);
        fields.insert(
            "Pos",
            Tag::List(pos.map(|v| Tag::Double(v.to_bits())).into()),
        );
        fields.insert("Motion", Tag::List(vec![Tag::Double(0); 3]));
    }

    fn unpack(&mut self, sim: &Simulation, out: &mut Vec<Display>) -> io::Result<()> {
        let Some(tag) = Arc::make_mut(&mut self.fields).remove("Passengers") else {
            return Ok(());
        };
        let Tag::List(seats) = tag else {
            return Err(invalid("invalid display riders"));
        };
        for tag in seats {
            let Tag::Compound(fields) = tag else {
                return Err(invalid("invalid display passenger"));
            };
            let mut child = Self::load(sim.allocate()?, fields, &sim.registry)?;
            child.vehicle = Some(self.id);
            child.attach(self.pose.pos);
            self.passengers.push(child.id);
            child.unpack(sim, out)?;
            out.push(child);
        }
        Ok(())
    }
}

impl Display {
    pub(in crate::play) fn packet(
        &self,
        registry: &crate::registry::RegistrySnapshot,
        strip_lore: bool,
    ) -> io::Result<Option<Vec<u8>>> {
        if !self.kind.tracked() {
            return Ok(None);
        }
        let mut data = crate::drops::wire::header(self.id);
        let start = data.len();
        data.extend_from_slice(&self.metadata);
        if let Some(item) = self.item.as_deref() {
            data.extend([23, 7]);
            crate::menu::write_stack_filtered(&mut data, registry, Some(item), strip_lore)?;
        }
        if self.item_transform != 0 {
            data.extend([24, 0, self.item_transform]);
        }
        if data.len() == start {
            return Ok(None);
        }
        data.push(255);
        Ok(Some(data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{Command, CommandSet};

    // Packet fields are listed in Protocol 777 order, including their
    // serializer IDs. Registry wire IDs are looked up from the same snapshot.
    const BLOCK: &str = r#"{start_interpolation:2,interpolation_duration:10,teleport_duration:4,transformation:{translation:[1f,2f,3f],scale:[2f,1f,1f],left_rotation:[0f,0f,1f,0f],right_rotation:[1f,0f,0f,0f]},billboard:"center",brightness:{block:3,sky:7},view_range:2f,shadow_radius:0.5f,shadow_strength:0.75f,width:3f,height:4f,glow_color_override:255,block_state:{id:"oak_log",properties:{axis:"x"}}}"#;
    const ITEM: &str = r#"{item:{id:"minecraft:stone",count:1},item_display:"gui"}"#;
    const TEXT: &str = r#"{text:"Hello",line_width:100,background:0,text_opacity:80b,shadow:1b,see_through:1b,default_background:1b,alignment:"right"}"#;
    const CASES: [(DisplayKind, &str); 3] = [
        (DisplayKind::Block, BLOCK),
        (DisplayKind::Item, ITEM),
        (DisplayKind::Text, TEXT),
    ];

    fn summon(
        kind: DisplayKind,
        snbt: &str,
        registry: &RegistrySnapshot,
    ) -> (crate::commands::SummonEntity, [f64; 3]) {
        let input = format!("/summon {} ~ ~ ~ {snbt}", kind.id());
        let Command::Summon { entity, pos } = CommandSet::all()
            .parse(&input, [-6.5, 64., 8.5], registry)
            .unwrap()
        else {
            panic!("expected summon")
        };
        (entity, pos)
    }

    #[test]
    fn interaction_and_marker_round_trip_and_tracking() -> io::Result<()> {
        let registry = crate::registry::terrain_registry(&[]);
        let uuid = [0, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1];
        for (kind, data) in [
            (
                DisplayKind::Interaction,
                "{width:2.5f,height:0.5f,response:1b,ExtraNbt:{test:1}}",
            ),
            (
                DisplayKind::Marker,
                r#"{data:{test:[I;1,2,3]},ExtraNbt:{test:2},Glowing:1b}"#,
            ),
        ] {
            let mut record = EntityRecord::create(kind.id(), uuid, EntityPose::default())?;
            let data = crate::nbt::snbt::compound(data).map_err(io::Error::other)?;
            for (key, value) in data.iter() {
                record.insert(key.clone(), value.clone());
            }
            let actor = Display::load(42, record.clone(), &registry)?;
            assert_eq!(actor.kind, kind);
            assert_eq!(actor.save(), record);
            assert_eq!(actor.kind.tracked(), kind == DisplayKind::Interaction);

            let packet = actor.packet(&registry, false)?;
            if kind == DisplayKind::Interaction {
                let mut expected = vec![42, 8, 3];
                expected.extend(2.5f32.to_be_bytes());
                expected.extend([9, 3]);
                expected.extend(0.5f32.to_be_bytes());
                expected.extend([10, 8, 1, 255]);
                assert_eq!(packet, Some(expected));
            } else {
                assert_eq!(packet, None);
            }
        }
        Ok(())
    }

    #[test]
    fn interaction_clicks_record_player_and_time() -> io::Result<()> {
        let registry = crate::registry::terrain_registry(&[]);
        let uuid = [0, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1];
        let player = [0, 0, 0, 7, 0, 0, 0, 8, 0, 0, 0, 9, 255, 255, 255, 255];
        let mut record =
            EntityRecord::create(DisplayKind::Interaction.id(), uuid, EntityPose::default())?;
        record.insert("response", Tag::Byte(1));
        let mut actor = Display::load(1, record, &registry)?;
        assert_eq!(actor.record_click(false, player, 100), Some(true));
        assert_eq!(actor.record_click(true, player, 205), Some(true));
        let saved = actor.save();
        for (key, time) in [("interaction", 100), ("attack", 205)] {
            let Some(Tag::Compound(click)) = saved.get(key) else {
                panic!("missing {key}")
            };
            assert_eq!(click.get("player"), Some(&Tag::IntArray(vec![7, 8, 9, -1])));
            assert_eq!(click.get("timestamp"), Some(&Tag::Long(time)));
        }
        let reloaded = Display::load(2, saved.clone(), &registry)?;
        assert_eq!(reloaded.save(), saved);

        let quiet =
            EntityRecord::create(DisplayKind::Interaction.id(), uuid, EntityPose::default())?;
        let mut quiet = Display::load(3, quiet, &registry)?;
        assert_eq!(quiet.record_click(false, player, 1), Some(false));
        let text = EntityRecord::create(DisplayKind::Text.id(), uuid, EntityPose::default())?;
        let mut text = Display::load(4, text, &registry)?;
        assert_eq!(text.record_click(false, player, 1), None);
        Ok(())
    }

    #[test]
    fn display_passengers_round_trip() -> io::Result<()> {
        let registry = crate::registry::terrain_registry(&[]);
        let uuid = [0, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1];
        for kind in [DisplayKind::Block, DisplayKind::Item, DisplayKind::Text] {
            let mut record = EntityRecord::create(kind.id(), uuid, EntityPose::default())?;
            let rider = crate::nbt::snbt::compound(
                r#"{id:"minecraft:text_display",UUID:[I;0,0,0,2],text:"rider"}"#,
            )
            .map_err(io::Error::other)?;
            record.insert("Passengers", Tag::List(vec![Tag::Compound(rider)]));
            let display = Display::load(5, record.clone(), &registry)?;
            assert_eq!(display.save(), record);
        }
        Ok(())
    }

    #[test]
    fn display_matrix_and_axis_angle_transforms() -> io::Result<()> {
        let fields = crate::nbt::snbt::compound(
            "{transformation:[1f,0f,0f,2f,0f,1f,0f,3f,0f,0f,1f,4f,0f,0f,0f,1f]}",
        )
        .map_err(io::Error::other)?;
        let matrix = transformation(&fields)?;
        assert_eq!(matrix.translation, [2., 3., 4.]);
        assert_eq!(matrix.scale, [1.; 3]);
        let fields = crate::nbt::snbt::compound(
            "{transformation:{translation:[0f,0f,0f],scale:[1f,1f,1f],left_rotation:[0f,0f,0f,1f],right_rotation:{axis:[0f,1f,0f],angle:0f}}}",
        ).map_err(io::Error::other)?;
        assert_eq!(transformation(&fields)?.right_rotation.0, [0., 0., 0., 1.]);
        Ok(())
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn display_summon_metadata_protocol_777_snapshot() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        for (kind, snbt) in CASES {
            let (entity, pos) = summon(kind, snbt, &registry);
            let pose = EntityPose {
                pos,
                ..Default::default()
            };
            let uuid = [0, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1];
            let mut record = EntityRecord::create(kind.id(), uuid, pose)?;
            for (key, value) in entity.data.unwrap().iter() {
                record.insert(key.clone(), value.clone());
            }
            let display = Display::load(42, record.clone(), &registry)?;
            assert_eq!(display.save(), record);
            let mut expected = vec![42];
            match kind {
                DisplayKind::Block => {
                    expected.extend([8, 1, 2, 9, 1, 10, 10, 1, 4]);
                    for (index, serializer, values) in [
                        (11, 39, &[1f32, 2., 3.][..]),
                        (12, 39, &[2., 1., 1.]),
                        (13, 40, &[0., 0., 1., 0.]),
                        (14, 40, &[1., 0., 0., 0.]),
                    ] {
                        expected.extend([index, serializer]);
                        for &value in values {
                            expected.extend(value.to_be_bytes());
                        }
                    }
                    expected.extend([15, 0, 3, 16, 1, 0xb0, 0x80, 0xc0, 0x03]);
                    for (index, value) in [(17, 2f32), (18, 0.5), (19, 0.75), (20, 3.), (21, 4.)] {
                        expected.extend([index, 3]);
                        expected.extend(value.to_be_bytes());
                    }
                    expected.extend([22, 1, 0xff, 1, 23, 14]);
                    let state = registry
                        .block_state_id("minecraft:oak_log", &[("axis", "x")])
                        .unwrap();
                    crate::protocol::put_varint(&mut expected, state as usize);
                }
                DisplayKind::Item => {
                    expected.extend([23, 7, 1]);
                    let state = registry.id("minecraft:item", "minecraft:stone").unwrap();
                    crate::protocol::put_varint(&mut expected, state as usize);
                    expected.extend([0, 0, 24, 0, 6]);
                }
                DisplayKind::Text => {
                    expected.extend([23, 5, 8, 0, 5]);
                    expected.extend(b"Hello");
                    expected.extend([24, 1, 100, 25, 1, 0, 26, 0, 80, 27, 0, 23]);
                }
                DisplayKind::Interaction | DisplayKind::Marker => unreachable!(),
            }
            expected.push(255);
            assert_eq!(
                display.packet(&registry, false)?.unwrap(),
                expected,
                "{kind:?}"
            );
        }
        Ok(())
    }

    #[test]
    #[cfg(target_os = "linux")]
    #[ignore = "requires the Canvas registry snapshot"]
    fn display_and_special_minecart_summon_survive_anvil_restart() -> io::Result<()> {
        use crate::auxiliary::EntityChunk;
        use crate::level::MountedJava;
        use crate::play::{PearlSave, Roster};
        use crate::storage::RegionFile;

        let root = tempfile::tempdir()?;
        let root = root.path();
        std::fs::rename(
            crate::play::world::tests::java_world(root),
            root.join("region"),
        )?;
        let settings = PlaySettings::default();
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let roster = Roster::default();
        let key = ChunkPos::new(-1, 0);
        let open = || {
            let (mut world, executor) = World::open_java(MountedJava::primary(root)?, &settings)?;
            world.registry = Some(registry.clone());
            world.time = Some(crate::play::time::Time::start(
                root, &registry, &world, None,
            )?);
            world.install_ground(
                root,
                registry.clone(),
                settings.drop_settings,
                settings.orb_settings,
            )?;
            let (view, _) = world.watch(key)?;
            let control = world.live.control(key).unwrap();
            control.post(crate::tick::Action::Pause).unwrap();
            world.call(key, |_| ())?;
            world.call(key, |_| ())?;
            assert!(control.is_frozen());
            world.install_mobs(root, registry.clone(), roster.entities(), &settings, false)?;
            let world = Arc::new(world);
            world.bind_projectile_gateways();
            Ok::<_, io::Error>((world, executor, view))
        };

        let (world, executor, view) = open()?;
        for (kind, snbt) in CASES {
            let (entity, pos) = summon(kind, snbt, &registry);
            world.summon_command(&view, &entity, pos)?;
        }
        for input in [
            r#"/summon mooshroom ~ ~ ~ {Type:"brown",CustomName:"Maple","Paper.SpawnReason":"COMMAND"}"#,
            r#"/summon sniffer ~ ~ ~ {Age:-48000,AgeLocked:1b}"#,
            r#"/summon sulfur_cube ~ ~ ~ {Size:1,from_bucket:1b,fuse:40}"#,
            r#"/summon interaction ~ ~ ~ {width:2.5f,height:0.5f,response:1b}"#,
            r#"/summon marker ~ ~ ~ {data:{key:"value"}}"#,
            r#"/summon command_block_minecart ~ ~ ~ {Command:"say test",SuccessCount:3,LastOutput:{text:"done",color:"green"},TrackOutput:1b,CustomName:{text:"runner",bold:1b},DisplayState:"minecraft:diamond_block",DisplayOffset:12}"#,
            r#"/summon spawner_minecart ~ ~ ~ {SpawnData:{entity:{id:"minecraft:pig",Age:-10}},SpawnPotentials:[{weight:3,data:{entity:{id:"minecraft:cow"}}},{weight:2,data:{entity:{id:"minecraft:pig"}}}],Delay:18s,MinSpawnDelay:25s,MaxSpawnDelay:50s,SpawnCount:2s,MaxNearbyEntities:3s,RequiredPlayerRange:8s,SpawnRange:2s}"#,
        ] {
            let Command::Summon { entity, pos } = CommandSet::all()
                .parse(input, [-6.5, 64., 8.5], &registry)
                .unwrap()
            else {
                panic!("expected summon")
            };
            world.summon_command(&view, &entity, pos)?;
        }
        world.save_ground_and_chunks(PearlSave::All)?;
        executor.shutdown().expect("region worker shutdown");
        drop(view);
        drop(world);

        let disk = || {
            let raw = RegionFile::open(root.join("entities"), key.into())?
                .read(key)?
                .unwrap();
            EntityChunk::from_nbt(
                key,
                crate::nbt::read_file(&raw, crate::nbt::Limits::uncompressed())
                    .map_err(io::Error::other)?,
            )
        };
        let before = disk()?;
        assert_eq!(before.entities().len(), 10);
        let (world, executor, _view) = open()?;
        let tracked = world.displays(key.into());
        assert_eq!(tracked.len(), 4);
        assert!(
            tracked
                .iter()
                .any(|actor| actor.kind == DisplayKind::Interaction)
        );
        assert!(
            tracked
                .iter()
                .all(|actor| actor.kind != DisplayKind::Marker)
        );
        assert_eq!(world.boat_snapshot(key).len(), 2);
        world.save_ground_and_chunks(PearlSave::All)?;
        let after = disk()?;
        for entity in before.entities() {
            assert_eq!(
                before.record_nbt(entity.uuid),
                after.record_nbt(entity.uuid),
                "{}",
                entity.id
            );
        }
        executor.shutdown().expect("region worker shutdown");
        Ok(())
    }
}
