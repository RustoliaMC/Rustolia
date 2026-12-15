//! Player-scoped moderation with UTF-16 masks and an injectable request transport.

use std::collections::HashSet;
use std::sync::{Condvar, Mutex, MutexGuard};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FilterMask {
    PassThrough,
    FullyFiltered,
    Partial(Vec<usize>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FilteredText {
    pub raw: String,
    pub mask: FilterMask,
}

impl FilteredText {
    pub fn is_filtered(&self) -> bool {
        self.mask != FilterMask::PassThrough
    }

    pub fn filtered_or_empty(&self) -> String {
        self.filtered().unwrap_or_default()
    }

    pub fn filtered(&self) -> Option<String> {
        match self.mask {
            FilterMask::PassThrough => Some(self.raw.clone()),
            _ => self
                .filtered_utf16()
                .map(|units| String::from_utf16_lossy(&units)),
        }
    }

    /// Preserves UTF-16 even when a service masks only half of a surrogate pair.
    pub fn filtered_utf16(&self) -> Option<Vec<u16>> {
        if self.mask == FilterMask::FullyFiltered {
            return None;
        }
        let mut units: Vec<_> = self.raw.encode_utf16().collect();
        if let FilterMask::Partial(indices) = &self.mask {
            for &index in indices {
                if let Some(unit) = units.get_mut(index) {
                    *unit = u16::from(b'#');
                }
            }
        }
        Some(units)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IgnoreStrategy {
    Never,
    FullyFiltered,
    Threshold(i32),
}

impl IgnoreStrategy {
    pub fn select(hashes_to_drop: i32) -> Self {
        match hashes_to_drop {
            -1 => Self::Never,
            0 => Self::FullyFiltered,
            threshold => Self::Threshold(threshold),
        }
    }

    pub fn parse_mask(self, message: &str, removed: &[i32]) -> FilterMask {
        if removed.is_empty() {
            return FilterMask::PassThrough;
        }
        let length = message.encode_utf16().count();
        let ignore = match self {
            Self::Never => false,
            Self::FullyFiltered => length == removed.len(),
            Self::Threshold(limit) => limit <= 0 || removed.len() >= limit as usize,
        };
        if ignore || removed.iter().any(|i| *i < 0) {
            return FilterMask::FullyFiltered;
        }
        let mut indices: Vec<_> = removed.iter().map(|index| *index as usize).collect();
        indices.sort_unstable();
        indices.dedup();
        FilterMask::Partial(indices)
    }
}

pub trait TextFilter {
    fn join(&mut self) {}
    fn leave(&mut self) {}
    fn process_stream_message(&mut self, message: &str) -> FilteredText;
    fn process_message_bundle(&mut self, messages: &[&str]) -> Vec<FilteredText> {
        messages
            .iter()
            .map(|message| self.process_stream_message(message))
            .collect()
    }
}

#[derive(Default)]
pub struct DummyTextFilter;

impl TextFilter for DummyTextFilter {
    fn process_stream_message(&mut self, message: &str) -> FilteredText {
        FilteredText {
            raw: message.into(),
            mask: FilterMask::PassThrough,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Profile {
    pub id: String,
    pub name: String,
}

/// A POST request. The transport supplies TLS and encodes the typed fields as a JSON object.
pub struct Request<'a> {
    pub endpoint: &'a str,
    pub authorization: Authorization<'a>,
    pub connect_timeout_ms: u32,
    pub read_timeout_ms: u32,
    pub content_type: &'static str,
    pub accept: &'static str,
    pub user_agent: &'static str,
    pub fields: Vec<(&'static str, Field<'a>)>,
}

pub enum Field<'a> {
    Text(&'a str),
    Owned(String),
    Integer(i32),
}

pub enum Authorization<'a> {
    /// Encode the supplied API key as US-ASCII Base64.
    BasicKey(&'a str),
    /// Acquire an OAuth token and send it as a Bearer token.
    PlayerSafety,
}

#[derive(Default)]
pub struct LegacyResponse {
    pub response: bool,
    pub hashed: Option<String>,
    pub hashes: Option<Vec<i32>>,
}

pub struct SafetyResult {
    pub filtered: Option<bool>,
    pub events: Vec<String>,
    pub redacted_text_indices: Vec<i32>,
}

pub enum Response {
    NoContent,
    Legacy(LegacyResponse),
    PlayerSafety(Option<SafetyResult>),
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct RequestFailed;

pub trait FilterTransport: Sync {
    /// Reports non-2xx responses and malformed payloads as errors.
    fn post(&self, request: Request<'_>) -> Result<Response, RequestFailed>;
}

pub struct LegacyTextFilter {
    pub api_key: String,
    pub server_id: String,
    pub room_id: String,
    pub rule_id: i32,
    pub chat_endpoint: String,
    pub join_endpoint: String,
    pub leave_endpoint: String,
    pub legacy_chat_schema: bool,
}

impl LegacyTextFilter {
    pub fn new(origin: &str, api_key: String) -> Option<Self> {
        if api_key.is_empty() {
            return None;
        }
        let slash = origin.find("://")? + 3;
        if !matches!(&origin[..slash], "http://" | "https://") {
            return None;
        }
        let end = origin[slash..]
            .find(['/', '?', '#'])
            .map_or(origin.len(), |i| slash + i);
        let origin = &origin[..end];
        if end == slash || origin.chars().any(char::is_whitespace) {
            return None;
        }
        Some(Self {
            api_key,
            server_id: String::new(),
            room_id: "Java:Chat".into(),
            rule_id: 1,
            chat_endpoint: format!("{origin}/v1/chat"),
            join_endpoint: format!("{origin}/v1/join"),
            leave_endpoint: format!("{origin}/v1/leave"),
            legacy_chat_schema: true,
        })
    }

    pub fn filter(
        &self,
        strategy: IgnoreStrategy,
        message: &str,
        result: LegacyResponse,
    ) -> FilterMask {
        if result.response {
            return FilterMask::PassThrough;
        }
        match (result.hashed, result.hashes) {
            (Some(_), Some(indices)) => strategy.parse_mask(message, &indices),
            _ => FilterMask::FullyFiltered,
        }
    }

    fn request<'a>(&'a self, profile: &'a Profile, event: Event<'a>) -> Request<'a> {
        use Field::Text;
        let (endpoint, fields) = match event {
            Event::Join | Event::Leave => (
                match event {
                    Event::Join => &self.join_endpoint,
                    _ => &self.leave_endpoint,
                },
                vec![
                    ("server", Text(&self.server_id)),
                    ("room", Text(&self.room_id)),
                    ("user_id", Text(&profile.id)),
                    ("user_display_name", Text(&profile.name)),
                ],
            ),
            Event::Chat(message) if self.legacy_chat_schema => (
                &self.chat_endpoint,
                vec![
                    ("rule", Field::Integer(self.rule_id)),
                    ("server", Text(&self.server_id)),
                    ("room", Text(&self.room_id)),
                    ("player", Text(&profile.id)),
                    ("player_display_name", Text(&profile.name)),
                    ("text", Text(message)),
                    ("language", Text("*")),
                ],
            ),
            Event::Chat(message) => (
                &self.chat_endpoint,
                vec![
                    ("rule_id", Field::Owned(self.rule_id.to_string())),
                    ("category", Text(&self.server_id)),
                    ("subcategory", Text(&self.room_id)),
                    ("user_id", Text(&profile.id)),
                    ("user_display_name", Text(&profile.name)),
                    ("text", Text(message)),
                    ("language", Text("*")),
                ],
            ),
        };
        request(
            endpoint,
            Authorization::BasicKey(&self.api_key),
            2000,
            fields,
        )
    }
}

pub struct PlayerSafetyServiceTextFilter {
    pub endpoint: String,
    pub room_id: String,
    pub server_id: String,
    pub fully_filtered_events: HashSet<String>,
    pub read_timeout_ms: u32,
}

impl PlayerSafetyServiceTextFilter {
    pub fn new(endpoint: String, fully_filtered_events: HashSet<String>) -> Self {
        Self {
            endpoint,
            room_id: "Java:Chat".into(),
            server_id: String::new(),
            fully_filtered_events,
            read_timeout_ms: 2000,
        }
    }

    pub fn filter(
        &self,
        strategy: IgnoreStrategy,
        message: &str,
        result: Option<SafetyResult>,
    ) -> FilterMask {
        let Some(result) = result else {
            return FilterMask::FullyFiltered;
        };
        if result.filtered == Some(false) {
            return FilterMask::PassThrough;
        }
        if result
            .events
            .iter()
            .any(|id| self.fully_filtered_events.contains(id))
        {
            return FilterMask::FullyFiltered;
        }
        strategy.parse_mask(message, &result.redacted_text_indices)
    }

    fn request<'a>(&'a self, profile: &'a Profile, message: &'a str) -> Request<'a> {
        use Field::Text;
        request(
            &self.endpoint,
            Authorization::PlayerSafety,
            self.read_timeout_ms,
            vec![
                ("userId", Text(&profile.id)),
                ("userDisplayName", Text(&profile.name)),
                ("server", Text(&self.server_id)),
                ("room", Text(&self.room_id)),
                ("area", Text("JavaChatRealms")),
                ("data", Text(message)),
                ("language", Text("*")),
            ],
        )
    }
}

fn request<'a>(
    endpoint: &'a str,
    authorization: Authorization<'a>,
    read_timeout_ms: u32,
    fields: Vec<(&'static str, Field<'a>)>,
) -> Request<'a> {
    Request {
        endpoint,
        authorization,
        connect_timeout_ms: 15_000,
        read_timeout_ms,
        content_type: "application/json; charset=utf-8",
        accept: "application/json",
        user_agent: "Minecraft server26.3",
        fields,
    }
}

#[derive(Clone, Copy)]
enum Event<'a> {
    Join,
    Leave,
    Chat(&'a str),
}

pub enum Backend {
    Legacy(LegacyTextFilter),
    PlayerSafety(PlayerSafetyServiceTextFilter),
}

impl Backend {
    pub const fn config_version(&self) -> i32 {
        match self {
            Self::Legacy(_) => 0,
            Self::PlayerSafety(_) => 1,
        }
    }
}

struct State {
    in_flight: usize,
    closed: bool,
}

pub struct ServerTextFilter<T> {
    backend: Backend,
    strategy: IgnoreStrategy,
    transport: T,
    max_concurrent_requests: usize,
    state: Mutex<State>,
    ready: Condvar,
}

impl<T: FilterTransport> ServerTextFilter<T> {
    pub const DEFAULT_CONCURRENCY: usize = 7;

    pub fn new(
        backend: Backend,
        strategy: IgnoreStrategy,
        transport: T,
        max_concurrent_requests: usize,
    ) -> Option<Self> {
        (max_concurrent_requests > 0).then(|| Self {
            backend,
            strategy,
            transport,
            max_concurrent_requests,
            state: Mutex::new(State {
                in_flight: 0,
                closed: false,
            }),
            ready: Condvar::new(),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn close(&self) {
        self.state().closed = true;
        self.ready.notify_all();
    }

    fn send(&self, request: Request<'_>) -> Result<Response, RequestFailed> {
        let mut state = self.state();
        while !state.closed && state.in_flight >= self.max_concurrent_requests {
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(|poison| poison.into_inner());
        }
        if state.closed {
            return Err(RequestFailed);
        }
        state.in_flight += 1;
        drop(state);
        let _permit = Permit(self);
        self.transport.post(request)
    }

    pub fn create_context(&self, profile: Profile) -> PlayerContext<'_, T> {
        PlayerContext {
            server: self,
            profile,
        }
    }
}

struct Permit<'a, T: FilterTransport>(&'a ServerTextFilter<T>);

impl<T: FilterTransport> Drop for Permit<'_, T> {
    fn drop(&mut self) {
        self.0.state().in_flight -= 1;
        self.0.ready.notify_one();
    }
}

pub struct PlayerContext<'a, T> {
    server: &'a ServerTextFilter<T>,
    profile: Profile,
}

impl<T: FilterTransport> PlayerContext<'_, T> {
    fn presence(&self, event: Event<'_>) {
        if let Backend::Legacy(legacy) = &self.server.backend {
            let _ = self.server.send(legacy.request(&self.profile, event));
        }
    }
}

impl<T: FilterTransport> TextFilter for PlayerContext<'_, T> {
    fn join(&mut self) {
        self.presence(Event::Join);
    }
    fn leave(&mut self) {
        self.presence(Event::Leave);
    }

    fn process_stream_message(&mut self, message: &str) -> FilteredText {
        let mask = if message.is_empty() {
            FilterMask::PassThrough
        } else {
            match &self.server.backend {
                Backend::Legacy(legacy) => match self
                    .server
                    .send(legacy.request(&self.profile, Event::Chat(message)))
                {
                    Ok(Response::Legacy(result)) => {
                        legacy.filter(self.server.strategy, message, result)
                    }
                    _ => FilterMask::FullyFiltered,
                },
                Backend::PlayerSafety(safety) => {
                    match self.server.send(safety.request(&self.profile, message)) {
                        Ok(Response::PlayerSafety(result)) => {
                            safety.filter(self.server.strategy, message, result)
                        }
                        _ => FilterMask::FullyFiltered,
                    }
                }
            }
        };
        FilteredText {
            raw: message.into(),
            mask,
        }
    }
}

mod http;
pub use http::*;
