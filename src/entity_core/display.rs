//! Client render snapshots and persisted settings for display entities.

use super::{Aabb, LinearInterpolationHandler, SlotProvider, Vec3};

named_enum! {
    pub enum BillboardConstraints {
        Fixed = 0 => "fixed", Vertical = 1 => "vertical",
        Horizontal = 2 => "horizontal", Center = 3 => "center",
    }
}

impl BillboardConstraints {
    pub fn from_id(id: i32) -> Self {
        Self::by_id(id).unwrap_or(Self::Fixed)
    }
}

named_enum! {
    pub enum ItemDisplayContext {
        None = 0 => "none", ThirdPersonLeftHand = 1 => "thirdperson_lefthand",
        ThirdPersonRightHand = 2 => "thirdperson_righthand", FirstPersonLeftHand = 3 => "firstperson_lefthand",
        FirstPersonRightHand = 4 => "firstperson_righthand", Head = 5 => "head", Gui = 6 => "gui",
        Ground = 7 => "ground", Fixed = 8 => "fixed", OnShelf = 9 => "on_shelf",
    }
}

impl ItemDisplayContext {
    pub fn from_id(id: i32) -> Self {
        Self::by_id(id).unwrap_or(Self::None)
    }
}

named_enum! { pub enum TextAlign { Center = 0 => "center", Left = 1 => "left", Right = 2 => "right" } }

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TextFlags(pub u8);

impl TextFlags {
    pub const SHADOW: u8 = 1;
    pub const SEE_THROUGH: u8 = 2;
    pub const USE_DEFAULT_BACKGROUND: u8 = 4;
    pub const ALIGN_LEFT: u8 = 8;
    pub const ALIGN_RIGHT: u8 = 16;

    pub const fn new(
        shadow: bool,
        see_through: bool,
        use_default_background: bool,
        align: TextAlign,
    ) -> Self {
        let align = match align {
            TextAlign::Center => 0,
            TextAlign::Left => Self::ALIGN_LEFT,
            TextAlign::Right => Self::ALIGN_RIGHT,
        };
        Self(shadow as u8 | (see_through as u8) << 1 | (use_default_background as u8) << 2 | align)
    }

    pub const fn has(self, mask: u8) -> bool {
        self.0 & mask != 0
    }

    pub const fn alignment(self) -> TextAlign {
        if self.has(Self::ALIGN_LEFT) {
            TextAlign::Left
        } else if self.has(Self::ALIGN_RIGHT) {
            TextAlign::Right
        } else {
            TextAlign::Center
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Brightness {
    block: u8,
    sky: u8,
}

impl Brightness {
    pub const FULL_BRIGHT: Self = Self { block: 15, sky: 15 };
    pub const fn new(block: u8, sky: u8) -> Option<Self> {
        if block <= 15 && sky <= 15 {
            Some(Self { block, sky })
        } else {
            None
        }
    }
    pub const fn block(self) -> u8 {
        self.block
    }
    pub const fn sky(self) -> u8 {
        self.sky
    }
    pub const fn pack(self) -> i32 {
        (self.block as i32) << 4 | (self.sky as i32) << 20
    }
    pub const fn unpack(packed: i32) -> Self {
        Self {
            block: ((packed >> 4) & 15) as u8,
            sky: ((packed >> 20) & 15) as u8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quaternion(pub [f32; 4]);

impl Quaternion {
    pub const IDENTITY: Self = Self([0.0, 0.0, 0.0, 1.0]);

    pub fn slerp(self, other: Self, progress: f32) -> Self {
        let dot = self.0.iter().zip(other.0).map(|(a, b)| a * b).sum::<f32>();
        let magnitude = dot.abs();
        let (from_weight, to_weight) = if 1.0 - magnitude > 1.0e-6 {
            let sine = (1.0 - magnitude * magnitude).sqrt();
            let angle = sine.atan2(magnitude);
            (
                ((1.0 - progress) * angle).sin() / sine,
                (progress * angle).sin() / sine,
            )
        } else {
            (1.0 - progress, progress)
        };
        let to_weight = if dot < 0.0 { -to_weight } else { to_weight };
        Self(std::array::from_fn(|i| {
            from_weight * self.0[i] + to_weight * other.0[i]
        }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transformation {
    pub translation: [f32; 3],
    pub left_rotation: Quaternion,
    pub scale: [f32; 3],
    pub right_rotation: Quaternion,
}

impl Default for Transformation {
    fn default() -> Self {
        Self {
            translation: [0.0; 3],
            scale: [1.0; 3],
            left_rotation: Quaternion::IDENTITY,
            right_rotation: Quaternion::IDENTITY,
        }
    }
}

impl Transformation {
    pub fn interpolate(self, other: Self, progress: f32) -> Self {
        if progress >= 1.0 {
            return other;
        }
        let lerp = |a: [f32; 3], b: [f32; 3]| {
            std::array::from_fn(|i| (b[i] - a[i]).mul_add(progress, a[i]))
        };
        Self {
            translation: lerp(self.translation, other.translation),
            left_rotation: self.left_rotation.slerp(other.left_rotation, progress),
            scale: lerp(self.scale, other.scale),
            right_rotation: self.right_rotation.slerp(other.right_rotation, progress),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayData {
    pub transformation: Transformation,
    pub billboard: BillboardConstraints,
    pub brightness: Option<Brightness>,
    pub view_range: f32,
    pub shadow_radius: f32,
    pub shadow_strength: f32,
    pub width: f32,
    pub height: f32,
    pub glow_color_override: i32,
    pub interpolation_duration: i32,
    pub teleport_duration: i32,
}

impl Default for DisplayData {
    fn default() -> Self {
        Self {
            transformation: Transformation::default(),
            billboard: BillboardConstraints::Fixed,
            brightness: None,
            view_range: 1.0,
            shadow_radius: 0.0,
            shadow_strength: 1.0,
            width: 0.0,
            height: 0.0,
            glow_color_override: -1,
            interpolation_duration: 0,
            teleport_duration: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderState {
    pub transformation: Transformation,
    pub billboard: BillboardConstraints,
    pub packed_brightness: i32,
    pub shadow_radius: f32,
    pub shadow_strength: f32,
    pub glow_color_override: i32,
}

impl From<&DisplayData> for RenderState {
    fn from(data: &DisplayData) -> Self {
        Self {
            transformation: data.transformation,
            billboard: data.billboard,
            packed_brightness: data.brightness.map_or(-1, Brightness::pack),
            shadow_radius: data.shadow_radius,
            shadow_strength: data.shadow_strength,
            glow_color_override: data.glow_color_override,
        }
    }
}

pub trait DisplayContent: Clone + PartialEq {
    fn interpolate(&self, target: &Self, _progress: f32) -> Self {
        target.clone()
    }
}

impl DisplayContent for () {}

#[derive(Debug, Clone, PartialEq)]
pub struct BlockDisplayContent<B> {
    pub block_state: B,
}

impl<B: Clone + PartialEq> DisplayContent for BlockDisplayContent<B> {}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemDisplayContent<I> {
    pub item: Option<I>,
    pub item_display: ItemDisplayContext,
}

impl<I> Default for ItemDisplayContent<I> {
    fn default() -> Self {
        Self {
            item: None,
            item_display: ItemDisplayContext::None,
        }
    }
}

impl<I: Clone + PartialEq> DisplayContent for ItemDisplayContent<I> {}

#[derive(Debug, Clone, PartialEq)]
pub struct TextDisplayContent<C> {
    pub text: C,
    pub line_width: i32,
    pub text_opacity: i32,
    pub background: u32,
    pub flags: TextFlags,
}

/// The persisted representation of the text-specific display settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextDisplayData<C> {
    pub text: Option<C>,
    pub line_width: i32,
    pub text_opacity: i8,
    pub background: u32,
    pub shadow: bool,
    pub see_through: bool,
    pub default_background: bool,
    pub alignment: TextAlign,
}

impl<C> Default for TextDisplayData<C> {
    fn default() -> Self {
        Self {
            text: None,
            line_width: 200,
            text_opacity: -1,
            background: 0x40000000,
            shadow: false,
            see_through: false,
            default_background: false,
            alignment: TextAlign::Center,
        }
    }
}

impl<C: Default> Default for TextDisplayContent<C> {
    fn default() -> Self {
        Self {
            text: C::default(),
            line_width: 200,
            text_opacity: -1,
            background: 0x40000000,
            flags: TextFlags::default(),
        }
    }
}

impl<C: Clone + PartialEq> DisplayContent for TextDisplayContent<C> {
    fn interpolate(&self, target: &Self, progress: f32) -> Self {
        Self {
            text_opacity: lerp_int(self.text_opacity, target.text_opacity, progress),
            background: srgb_lerp(self.background, target.background, progress),
            ..target.clone()
        }
    }
}

fn lerp_int(from: i32, to: i32, progress: f32) -> i32 {
    from.wrapping_add((progress * to.wrapping_sub(from) as f32).floor() as i32)
}

fn srgb_lerp(from: u32, to: u32, progress: f32) -> u32 {
    [0, 8, 16, 24].into_iter().fold(0, |color, shift| {
        let start = ((from >> shift) & 255) as i32;
        let end = ((to >> shift) & 255) as i32;
        color | ((lerp_int(start, end, progress) as u32 & 255) << shift)
    })
}

#[derive(Debug, Clone, PartialEq)]
struct RenderTransition<C> {
    from: Option<(RenderState, C)>,
    to: (RenderState, C),
}

impl<C: DisplayContent> RenderTransition<C> {
    fn sample(&self, progress: f32) -> (RenderState, C) {
        let Some((from, from_content)) = &self.from else {
            return self.to.clone();
        };
        let (to, to_content) = &self.to;
        let lerp = |a, b| a + progress * (b - a);
        (
            RenderState {
                transformation: from.transformation.interpolate(to.transformation, progress),
                shadow_radius: lerp(from.shadow_radius, to.shadow_radius),
                shadow_strength: lerp(from.shadow_strength, to.shadow_strength),
                ..*to
            },
            from_content.interpolate(to_content, progress),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedLine<L> {
    pub contents: L,
    pub width: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedInfo<L> {
    pub lines: Vec<CachedLine<L>>,
    pub width: i32,
}

#[derive(Debug)]
pub struct Display<C = (), L = String> {
    data: DisplayData,
    content: C,
    pending_delay: Option<i32>,
    start_tick: i64,
    duration: i32,
    last_progress: f32,
    dirty: bool,
    render: Option<RenderTransition<C>>,
    line_cache: Option<CachedInfo<L>>,
    movement: LinearInterpolationHandler,
}

pub type BlockDisplay<B> = Display<BlockDisplayContent<B>>;
pub type ItemDisplay<I> = Display<ItemDisplayContent<I>>;
pub type TextDisplay<C, L = String> = Display<TextDisplayContent<C>, L>;

impl<C: DisplayContent, L> Display<C, L> {
    pub const NO_PHYSICS: bool = true;
    pub const IGNORES_BLOCK_TRIGGERS: bool = true;
    pub const IGNORES_PISTONS: bool = true;
    pub const HURT_SERVER: bool = false;

    pub fn new(content: C) -> Self {
        Self {
            data: DisplayData::default(),
            content,
            pending_delay: None,
            start_tick: i64::from(i32::MIN),
            duration: 0,
            last_progress: 0.0,
            dirty: false,
            render: None,
            line_cache: None,
            movement: LinearInterpolationHandler::with_steps(0),
        }
    }

    pub fn data(&self) -> &DisplayData {
        &self.data
    }
    pub fn content(&self) -> &C {
        &self.content
    }

    pub fn set_content(&mut self, content: C) {
        self.dirty |= self.content != content;
        self.content = content;
    }

    pub fn set_data(&mut self, data: DisplayData) {
        let before = RenderState {
            glow_color_override: -1,
            ..RenderState::from(&self.data)
        };
        let after = RenderState {
            glow_color_override: -1,
            ..RenderState::from(&data)
        };
        self.dirty |= before != after;
        self.movement
            .set_interpolation_length(data.teleport_duration);
        self.data = data;
    }

    pub fn load_data(&mut self, mut data: DisplayData, start_interpolation: i32) {
        data.teleport_duration = data.teleport_duration.clamp(0, 59);
        self.set_data(data);
        self.set_interpolation_delay(start_interpolation);
    }

    pub fn set_interpolation_delay(&mut self, delay: i32) {
        self.pending_delay = Some(delay);
    }
    pub fn movement_interpolation(&mut self) -> &mut LinearInterpolationHandler {
        &mut self.movement
    }
    pub fn invalidate_render_state(&mut self) {
        self.dirty = true;
    }

    /// Apply synchronized changes. The return value requests dismounting from a removed vehicle.
    pub fn tick(&mut self, client_side: bool, tick: i32, vehicle_removed: bool) -> bool {
        if client_side {
            if let Some(delay) = self.pending_delay.take() {
                self.start_tick = i64::from(tick.wrapping_add(delay));
            }
            self.duration = self.data.interpolation_duration;
            if std::mem::take(&mut self.dirty) {
                let target = (RenderState::from(&self.data), self.content.clone());
                let previous = if self.duration != 0 {
                    self.render.as_ref()
                } else {
                    None
                };
                let from = previous.map(|render| render.sample(self.last_progress));
                self.render = Some(RenderTransition { from, to: target });
                self.line_cache = None;
            }
        }
        vehicle_removed
    }

    pub fn calculate_interpolation_progress(&mut self, tick: i32, partial_tick: f32) -> f32 {
        if self.duration <= 0 {
            return 1.0;
        }
        let elapsed = (i64::from(tick) - self.start_tick) as f32 + partial_tick;
        self.last_progress = (elapsed / self.duration as f32).clamp(0.0, 1.0);
        self.last_progress
    }

    pub fn render_state(&self, progress: f32) -> Option<(RenderState, C)> {
        self.render.as_ref().map(|state| state.sample(progress))
    }

    pub fn affected_by_culling(&self) -> bool {
        self.data.width != 0.0 && self.data.height != 0.0
    }

    pub fn interpolated_bounding_box(&self, position: Vec3, old: Vec3, partial_ticks: f32) -> Aabb {
        Aabb::centered_at_feet(position, self.data.width, self.data.height).translated(
            if old == position {
                Vec3::ZERO
            } else {
                old.lerp(position, f64::from(partial_ticks)) - position
            },
        )
    }

    pub fn should_render_at_squared_distance(&self, distance: f64, view_scale: f64) -> bool {
        let range = f64::from(self.data.view_range) * 64.0 * view_scale;
        distance < range * range
    }

    pub fn team_color(&self, base: i32) -> i32 {
        if self.data.glow_color_override == -1 {
            base
        } else {
            self.data.glow_color_override
        }
    }
}

impl<I: Clone + PartialEq> SlotProvider<Option<I>> for ItemDisplay<I> {
    fn slot(&self, slot: i32) -> Option<&Option<I>> {
        (slot == 0).then_some(&self.content.item)
    }

    fn slot_mut(&mut self, slot: i32) -> Option<&mut Option<I>> {
        if slot != 0 {
            return None;
        }
        self.dirty = true;
        Some(&mut self.content.item)
    }
}

impl<C: Clone + PartialEq + Default, L> TextDisplay<C, L> {
    pub fn save_text_data(&self) -> TextDisplayData<C> {
        let content = self.content();
        TextDisplayData {
            text: Some(content.text.clone()),
            line_width: content.line_width,
            text_opacity: content.text_opacity as i8,
            background: content.background,
            shadow: content.flags.has(TextFlags::SHADOW),
            see_through: content.flags.has(TextFlags::SEE_THROUGH),
            default_background: content.flags.has(TextFlags::USE_DEFAULT_BACKGROUND),
            alignment: content.flags.alignment(),
        }
    }

    pub fn load_text_data<E>(
        &mut self,
        data: TextDisplayData<C>,
        server_side: bool,
        resolve: impl FnOnce(C) -> Result<C, E>,
    ) -> Result<(), E> {
        self.set_content(TextDisplayContent {
            text: self.content.text.clone(),
            line_width: data.line_width,
            text_opacity: i32::from(data.text_opacity),
            background: data.background,
            flags: TextFlags::new(
                data.shadow,
                data.see_through,
                data.default_background,
                data.alignment,
            ),
        });
        self.load_text(data.text, server_side, resolve)
    }

    pub fn load_text<E>(
        &mut self,
        text: Option<C>,
        server_side: bool,
        resolve: impl FnOnce(C) -> Result<C, E>,
    ) -> Result<(), E> {
        if let Some(text) = text {
            let mut content = self.content.clone();
            content.text = if server_side {
                resolve(text)?
            } else {
                C::default()
            };
            self.set_content(content);
        }
        Ok(())
    }

    pub fn cache_display(
        &mut self,
        split: impl FnOnce(&C, i32) -> CachedInfo<L>,
    ) -> &CachedInfo<L> {
        self.line_cache.get_or_insert_with(|| {
            self.render.as_ref().map_or_else(
                || CachedInfo {
                    lines: Vec::new(),
                    width: 0,
                },
                |state| split(&state.to.1.text, state.to.1.line_width),
            )
        })
    }
}
