//! Typed client preferences, player model parts and legacy titles.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SkinPart {
    Cape,
    Jacket,
    LeftSleeve,
    RightSleeve,
    LeftPantsLeg,
    RightPantsLeg,
    Hat,
}

pub trait SkinParts {
    fn raw(&self) -> i32;
    fn enabled(&self, part: SkinPart) -> bool {
        self.raw() & (1 << part as u8) != 0
    }
    fn cape_enabled(&self) -> bool {
        self.enabled(SkinPart::Cape)
    }
    fn jacket_enabled(&self) -> bool {
        self.enabled(SkinPart::Jacket)
    }
    fn left_sleeve_enabled(&self) -> bool {
        self.enabled(SkinPart::LeftSleeve)
    }
    fn right_sleeve_enabled(&self) -> bool {
        self.enabled(SkinPart::RightSleeve)
    }
    fn left_pants_enabled(&self) -> bool {
        self.enabled(SkinPart::LeftPantsLeg)
    }
    fn right_pants_enabled(&self) -> bool {
        self.enabled(SkinPart::RightPantsLeg)
    }
    fn hats_enabled(&self) -> bool {
        self.enabled(SkinPart::Hat)
    }
    fn mutable_copy(&self) -> MutableSkinParts {
        MutableSkinParts::new(self.raw())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PaperSkinParts(i32);

impl PaperSkinParts {
    pub const MASK: i32 = 0x7f;
    pub const fn new(raw: i32) -> Self {
        Self(raw)
    }
}

impl SkinParts for PaperSkinParts {
    fn raw(&self) -> i32 {
        self.0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct MutableSkinParts(i32);

impl MutableSkinParts {
    pub const fn new(raw: i32) -> Self {
        Self(raw)
    }
    pub fn set_enabled(&mut self, part: SkinPart, enabled: bool) {
        let mask = 1 << part as u8;
        if enabled {
            self.0 |= mask;
        } else {
            self.0 &= !mask;
        }
    }
    pub fn set_cape_enabled(&mut self, value: bool) {
        self.set_enabled(SkinPart::Cape, value);
    }
    pub fn set_jacket_enabled(&mut self, value: bool) {
        self.set_enabled(SkinPart::Jacket, value);
    }
    pub fn set_left_sleeve_enabled(&mut self, value: bool) {
        self.set_enabled(SkinPart::LeftSleeve, value);
    }
    pub fn set_right_sleeve_enabled(&mut self, value: bool) {
        self.set_enabled(SkinPart::RightSleeve, value);
    }
    pub fn set_left_pants_enabled(&mut self, value: bool) {
        self.set_enabled(SkinPart::LeftPantsLeg, value);
    }
    pub fn set_right_pants_enabled(&mut self, value: bool) {
        self.set_enabled(SkinPart::RightPantsLeg, value);
    }
    pub fn set_hats_enabled(&mut self, value: bool) {
        self.set_enabled(SkinPart::Hat, value);
    }
    pub fn immutable_copy(&self) -> PaperSkinParts {
        PaperSkinParts::new(self.0)
    }
}

impl SkinParts for MutableSkinParts {
    fn raw(&self) -> i32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainHand {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatVisibility {
    Full,
    System,
    Hidden,
    Unknown,
}

impl ChatVisibility {
    pub fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::System => "system",
            Self::Hidden => "hidden",
            Self::Unknown => "unknown",
        }
    }
    pub fn translation_key(self) -> Option<&'static str> {
        match self {
            Self::Full => Some("options.chat.visibility.full"),
            Self::System => Some("options.chat.visibility.system"),
            Self::Hidden => Some("options.chat.visibility.hidden"),
            Self::Unknown => None,
        }
    }
    pub fn by_name(name: &str) -> Option<Self> {
        [Self::Full, Self::System, Self::Hidden, Self::Unknown]
            .into_iter()
            .find(|option| option.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleVisibility {
    All,
    Decreased,
    Minimal,
}

impl ParticleVisibility {
    pub fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Decreased => "decreased",
            Self::Minimal => "minimal",
        }
    }
    pub fn translation_key(self) -> &'static str {
        match self {
            Self::All => "options.particles.all",
            Self::Decreased => "options.particles.decreased",
            Self::Minimal => "options.particles.minimal",
        }
    }
    pub fn by_name(name: &str) -> Option<Self> {
        [Self::All, Self::Decreased, Self::Minimal]
            .into_iter()
            .find(|option| option.name() == name)
    }
}

pub struct ClientOption<T>(fn(&ClientOptions) -> &T);
impl<T> Copy for ClientOption<T> {}
impl<T> Clone for ClientOption<T> {
    fn clone(&self) -> Self {
        *self
    }
}

macro_rules! client_options {
    ($($constant:ident => $field:ident: $ty:ty),* $(,)?) => {
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct ClientOptions { $(pub $field: $ty),* }
        $(pub const $constant: ClientOption<$ty> = ClientOption(|prefs| &prefs.$field);)*
    };
}

client_options! {
    SKIN_PARTS => skin_parts: PaperSkinParts,
    CHAT_COLORS_ENABLED => chat_colors_enabled: bool,
    CHAT_VISIBILITY => chat_visibility: ChatVisibility,
    LOCALE => locale: String,
    MAIN_HAND => main_hand: MainHand,
    VIEW_DISTANCE => view_distance: i32,
    TEXT_FILTERING_ENABLED => text_filtering_enabled: bool,
    ALLOW_SERVER_LISTINGS => allow_server_listings: bool,
    PARTICLE_VISIBILITY => particle_visibility: ParticleVisibility,
}

impl ClientOptions {
    pub fn get<T>(&self, option: ClientOption<T>) -> &T {
        (option.0)(self)
    }
}

impl<T: 'static> ClientOption<T> {
    pub fn value_type(self) -> std::any::TypeId {
        std::any::TypeId::of::<T>()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Title<C> {
    pub title: Vec<C>,
    pub subtitle: Option<Vec<C>>,
    pub fade_in: u32,
    pub stay: u32,
    pub fade_out: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleError {
    MissingTitle,
    NegativeDuration,
}

pub trait TitleRecipient<C> {
    fn send_title(&mut self, title: &Title<C>);
}

impl<C> Title<C> {
    pub const DEFAULT_FADE_IN: u32 = 20;
    pub const DEFAULT_STAY: u32 = 200;
    pub const DEFAULT_FADE_OUT: u32 = 20;

    pub fn builder() -> TitleBuilder<C> {
        TitleBuilder::default()
    }
    pub fn send(&self, recipient: &mut impl TitleRecipient<C>) {
        recipient.send_title(self);
    }
    pub fn broadcast<'a, R: TitleRecipient<C> + 'a>(
        &self,
        recipients: impl IntoIterator<Item = &'a mut R>,
    ) {
        for recipient in recipients {
            self.send(recipient);
        }
    }
}

#[derive(Clone, Debug)]
pub struct TitleBuilder<C> {
    title: Option<Vec<C>>,
    subtitle: Option<Vec<C>>,
    fade_in: u32,
    stay: u32,
    fade_out: u32,
}

impl<C> Default for TitleBuilder<C> {
    fn default() -> Self {
        Self {
            title: None,
            subtitle: None,
            fade_in: Title::<C>::DEFAULT_FADE_IN,
            stay: Title::<C>::DEFAULT_STAY,
            fade_out: Title::<C>::DEFAULT_FADE_OUT,
        }
    }
}

impl<C> TitleBuilder<C> {
    pub fn title(mut self, title: Vec<C>) -> Self {
        self.title = Some(title);
        self
    }
    pub fn subtitle(mut self, subtitle: Option<Vec<C>>) -> Self {
        self.subtitle = subtitle;
        self
    }
    pub fn legacy_text(
        mut self,
        title: &str,
        subtitle: Option<&str>,
        mut parse: impl FnMut(&str) -> Vec<C>,
    ) -> Self {
        self.title = Some(parse(title));
        self.subtitle = subtitle.map(parse);
        self
    }
    pub fn durations(mut self, fade_in: i32, stay: i32, fade_out: i32) -> Result<Self, TitleError> {
        if [fade_in, stay, fade_out].into_iter().any(|value| value < 0) {
            return Err(TitleError::NegativeDuration);
        }
        self.fade_in = fade_in as u32;
        self.stay = stay as u32;
        self.fade_out = fade_out as u32;
        Ok(self)
    }
    pub fn build(self) -> Result<Title<C>, TitleError> {
        Ok(Title {
            title: self.title.ok_or(TitleError::MissingTitle)?,
            subtitle: self.subtitle,
            fade_in: self.fade_in,
            stay: self.stay,
            fade_out: self.fade_out,
        })
    }
}
