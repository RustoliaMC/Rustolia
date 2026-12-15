use super::*;
use crate::nbt::{Compound, Tag};
use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BossBarColor {
    Pink,
    Blue,
    Red,
    Green,
    Yellow,
    Purple,
    White,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BossBarOverlay {
    Progress,
    Notched6,
    Notched10,
    Notched12,
    Notched20,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BossBarFlag {
    DarkenScreen,
    PlayBossMusic,
    CreateWorldFog,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BossBarState {
    pub name: Component,
    pub progress: f32,
    pub color: BossBarColor,
    pub overlay: BossBarOverlay,
    pub flags: HashSet<BossBarFlag>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BossBarUpdate {
    Add(Box<BossBarState>),
    Remove,
    Name(Box<Component>),
    Progress(f32),
    Style(BossBarColor, BossBarOverlay),
    Flags(HashSet<BossBarFlag>),
}

/// The provider creates its native bar on first show. Updates fan out to the active viewers.
pub struct BossBarImplementation<A> {
    state: BossBarState,
    viewers: HashSet<A>,
}

impl<A: Eq + Hash + Clone> BossBarImplementation<A> {
    pub fn create(state: BossBarState) -> Result<Self, AdventureError> {
        if !(0.0..=1.0).contains(&state.progress) {
            return Err(AdventureError("boss bar progress must be in 0..=1".into()));
        }
        Ok(Self {
            state,
            viewers: HashSet::new(),
        })
    }

    pub fn viewers(&self) -> impl ExactSizeIterator<Item = &A> {
        self.viewers.iter()
    }

    pub fn show(&mut self, viewer: A, emit: impl FnOnce(&A, BossBarUpdate)) {
        if self.viewers.insert(viewer.clone()) {
            emit(&viewer, BossBarUpdate::Add(Box::new(self.state.clone())));
        }
    }

    pub fn hide(&mut self, viewer: &A, emit: impl FnOnce(&A, BossBarUpdate)) {
        if self.viewers.remove(viewer) {
            emit(viewer, BossBarUpdate::Remove);
        }
    }

    pub fn update(
        &mut self,
        update: BossBarUpdate,
        mut emit: impl FnMut(&A, &BossBarUpdate),
    ) -> Result<bool, AdventureError> {
        match &update {
            BossBarUpdate::Name(name) if **name != self.state.name => {
                self.state.name = name.as_ref().clone()
            }
            BossBarUpdate::Progress(progress) if *progress != self.state.progress => {
                if !(0.0..=1.0).contains(progress) {
                    return Err(AdventureError("boss bar progress must be in 0..=1".into()));
                }
                self.state.progress = *progress;
            }
            BossBarUpdate::Style(color, overlay)
                if (*color, *overlay) != (self.state.color, self.state.overlay) =>
            {
                self.state.color = *color;
                self.state.overlay = *overlay;
            }
            BossBarUpdate::Flags(flags) if flags != &self.state.flags => {
                self.state.flags = flags.clone()
            }
            _ => return Ok(false),
        }
        for viewer in &self.viewers {
            emit(viewer, &update);
        }
        Ok(true)
    }
}

pub const CLICK_CALLBACK_KEY: &str = "paper:click_callback";
pub const DIALOG_CLICK_CALLBACK_KEY: &str = "paper:dialog_click_callback";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallbackOptions {
    pub lifetime: Option<Duration>,
    pub uses: Option<u32>,
}

impl Default for CallbackOptions {
    fn default() -> Self {
        Self {
            lifetime: Some(Duration::from_secs(12 * 60 * 60)),
            uses: Some(1),
        }
    }
}

type Callback<A> = dyn Fn(&A, &Compound) + Send + Sync;

struct StoredCallback<A> {
    created: Instant,
    options: CallbackOptions,
    callback: Arc<Callback<A>>,
}

impl<A> StoredCallback<A> {
    fn expired(&self, at: Instant) -> bool {
        self.options
            .lifetime
            .is_some_and(|lifetime| at.saturating_duration_since(self.created) >= lifetime)
    }
    fn valid(&self, at: Instant) -> bool {
        self.options.uses != Some(0) && !self.expired(at)
    }
}

pub struct ClickCallbackProvider<A> {
    key: &'static str,
    callbacks: Mutex<HashMap<[i32; 4], StoredCallback<A>>>,
}

impl<A> ClickCallbackProvider<A> {
    pub fn adventure() -> Self {
        Self::new(CLICK_CALLBACK_KEY)
    }
    pub fn dialog() -> Self {
        Self::new(DIALOG_CLICK_CALLBACK_KEY)
    }

    fn new(key: &'static str) -> Self {
        Self {
            key,
            callbacks: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<[i32; 4], StoredCallback<A>>> {
        self.callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn register(
        &self,
        options: CallbackOptions,
        callback: impl Fn(&A, &Compound) + Send + Sync + 'static,
    ) -> Result<ClickEvent, AdventureError> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).map_err(|error| AdventureError(error.to_string()))?;
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let id =
            std::array::from_fn(|i| i32::from_be_bytes(std::array::from_fn(|j| bytes[4 * i + j])));
        Ok(self.register_at(id, options, Instant::now(), callback))
    }

    pub fn register_at(
        &self,
        id: [i32; 4],
        options: CallbackOptions,
        time: Instant,
        callback: impl Fn(&A, &Compound) + Send + Sync + 'static,
    ) -> ClickEvent {
        self.lock().insert(
            id,
            StoredCallback {
                created: time,
                options,
                callback: Arc::new(callback),
            },
        );
        let mut payload = Compound::new();
        payload.insert("id", Tag::IntArray(id.into()));
        ClickEvent::Custom {
            id: self.key.into(),
            payload: Some(Tag::Compound(payload)),
        }
    }

    pub fn tick(&self, tick: i64, now: Instant) {
        if tick.rem_euclid(100) == 0 {
            self.lock().retain(|_, callback| !callback.expired(now));
        }
    }

    pub fn invoke(&self, audience: &A, key: &str, payload: Option<&Tag>, at: Instant) -> bool {
        if key != self.key {
            return false;
        }
        let Some(Tag::Compound(payload)) = payload else {
            return false;
        };
        let Some(Tag::IntArray(id)) = payload.get("id") else {
            return false;
        };
        let Ok(id) = <[i32; 4]>::try_from(id.as_slice()) else {
            return false;
        };
        let callback = {
            let mut state = self.lock();
            let Some(entry) = state.get_mut(&id) else {
                return false;
            };
            if !entry.valid(at) {
                state.remove(&id);
                return false;
            }
            let callback = Arc::clone(&entry.callback);
            if let Some(uses) = &mut entry.options.uses {
                *uses -= 1;
                if *uses == 0 {
                    state.remove(&id);
                }
            }
            callback
        };
        callback(audience, payload);
        true
    }
}

pub struct LazyChatAudienceSet<A, F> {
    audience: OnceLock<HashSet<A>>,
    collect: F,
}

impl<A: Eq + Hash, F: Fn() -> HashSet<A>> LazyChatAudienceSet<A, F> {
    pub fn new(collect: F) -> Self {
        Self {
            audience: OnceLock::new(),
            collect,
        }
    }

    pub fn materialized(&self) -> bool {
        self.audience.get().is_some()
    }

    pub fn viewers(&self) -> &HashSet<A> {
        self.audience.get_or_init(&self.collect)
    }
}

pub struct ImprovedChatDecorator;

impl ImprovedChatDecorator {
    pub async fn decorate<A, F, Fut>(
        sender: Option<A>,
        command: bool,
        original: Component,
        listener: F,
    ) -> Component
    where
        F: FnOnce(Option<A>, bool, Component) -> Fut,
        Fut: std::future::Future<Output = Option<Component>>,
    {
        listener(sender, command, original.clone())
            .await
            .unwrap_or(original)
    }
}

pub const DEFAULT_LEGACY_CHAT_FORMAT: &str = "<%1$s> %2$s";

pub struct ChatProcessor;

impl ChatProcessor {
    pub fn render_default(display_name: Component, message: Component) -> Component {
        Component::translatable("chat.type.text", vec![display_name.into(), message.into()])
    }

    pub fn render_legacy(
        format: &str,
        display_name: &str,
        message: &Component,
    ) -> Result<Component, AdventureError> {
        let message = LegacyComponentSerializer::SECTION.serialize(message)?;
        let formatted = format_chat(format, [display_name, &message])?;
        Ok(LegacyComponentSerializer::SECTION.deserialize(&formatted))
    }

    pub fn broadcast<A>(
        viewers: impl IntoIterator<Item = A>,
        cancelled: bool,
        mut render: impl FnMut(&A) -> Component,
        mut send: impl FnMut(A, Component),
    ) {
        if !cancelled {
            for viewer in viewers {
                let message = render(&viewer);
                send(viewer, message);
            }
        }
    }
}

/// Java Formatter's string conversions used by the two-argument legacy chat format.
pub fn format_chat(format: &str, arguments: [&str; 2]) -> Result<String, AdventureError> {
    const MAX_RENDERED: usize = 1 << 20;
    let invalid = || AdventureError("invalid legacy chat format".into());
    let mut output = String::new();
    let mut rest = format;
    let mut implicit = 0;
    let mut previous = None;
    while let Some(pos) = rest.find('%') {
        output.push_str(&rest[..pos]);
        rest = &rest[pos + 1..];
        let index_digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let explicit = if index_digits > 0 && rest[index_digits..].starts_with('$') {
            let index: usize = rest[..index_digits].parse().map_err(|_| invalid())?;
            rest = &rest[index_digits + 1..];
            Some(index.checked_sub(1).ok_or_else(invalid)?)
        } else {
            None
        };
        let flags = rest.bytes().take_while(|ch| b"-<".contains(ch)).count();
        let left = rest[..flags].contains('-');
        let reuse = rest[..flags].contains('<');
        if flags != usize::from(left) + usize::from(reuse) {
            return Err(invalid());
        }
        rest = &rest[flags..];
        let width_digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let width = if width_digits > 0 {
            rest[..width_digits]
                .parse::<usize>()
                .map_err(|_| invalid())?
        } else {
            0
        };
        rest = &rest[width_digits..];
        let precision = if let Some(after) = rest.strip_prefix('.') {
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            let precision = after[..digits].parse::<usize>().map_err(|_| invalid())?;
            rest = &after[digits..];
            Some(precision)
        } else {
            None
        };
        if width > MAX_RENDERED || output.len() > MAX_RENDERED || left && width == 0 {
            return Err(invalid());
        }
        let conversion = rest.chars().next().ok_or_else(invalid)?;
        rest = &rest[conversion.len_utf8()..];
        if conversion == 'n' {
            if left || reuse || width != 0 || precision.is_some() {
                return Err(invalid());
            }
            output.push('\n');
            continue;
        }
        let value = match conversion {
            '%' if !reuse && precision.is_none() => "%".to_owned(),
            's' | 'S' | 'b' | 'B' | 'h' | 'H' => {
                let index = if reuse {
                    previous.ok_or_else(invalid)?
                } else if let Some(index) = explicit {
                    index
                } else {
                    let index = implicit;
                    implicit += 1;
                    index
                };
                let argument = *arguments.get(index).ok_or_else(invalid)?;
                previous = Some(index);
                let value = match conversion.to_ascii_lowercase() {
                    'b' => "true".into(),
                    'h' => format!(
                        "{:x}",
                        argument.encode_utf16().fold(0u32, |hash, unit| hash
                            .wrapping_mul(31)
                            .wrapping_add(u32::from(unit)))
                    ),
                    _ => argument.to_owned(),
                };
                let truncated = if let Some(precision) = precision {
                    let units = value.encode_utf16().take(precision).collect::<Vec<_>>();
                    String::from_utf16_lossy(&units)
                } else {
                    value
                };
                if conversion.is_ascii_uppercase() {
                    truncated.to_uppercase()
                } else {
                    truncated
                }
            }
            _ => return Err(invalid()),
        };
        let padding = width.saturating_sub(value.encode_utf16().count());
        if !left {
            output.extend(std::iter::repeat_n(' ', padding));
        }
        output.push_str(&value);
        if left {
            output.extend(std::iter::repeat_n(' ', padding));
        }
    }
    output.push_str(rest);
    if output.len() > MAX_RENDERED {
        return Err(invalid());
    }
    Ok(output)
}
