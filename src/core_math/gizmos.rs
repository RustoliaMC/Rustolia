//! Debug geometry, primitive emission, and thread-local collection.
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;

use super::math::Quaternion;
use crate::phys::{Aabb, BlockPos, Direction, Vec3};

pub trait Gizmo {
    fn emit(&self, primitives: &mut dyn GizmoPrimitives, alpha_multiplier: f32);
}

pub trait GizmoPrimitives {
    fn add_point(&mut self, pos: Vec3, color: u32, size: f32);
    fn add_line(&mut self, start: Vec3, end: Vec3, color: u32, width: f32);
    fn add_triangle_fan(&mut self, points: &[Vec3], color: u32);
    fn add_quad(&mut self, corners: [Vec3; 4], color: u32);
    fn add_text(&mut self, pos: Vec3, text: &str, style: TextStyle);
}

fn multiply_alpha(color: u32, multiplier: f32) -> u32 {
    if color == 0 || multiplier <= 0.0 {
        return 0;
    }
    if multiplier >= 1.0 {
        return color;
    }
    let alpha = (color >> 24) as f32 / 255.0;
    let channel = (alpha * multiplier * 255.0).floor() as u32;
    channel << 24 | (color & 0xff_ffff)
}

fn multiply_color(color: u32, tint: u32) -> u32 {
    [0, 8, 16, 24]
        .into_iter()
        .map(|shift| {
            let a = (color >> shift) & 255;
            let b = (tint >> shift) & 255;
            (a * b / 255) << shift
        })
        .sum()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoStyle {
    pub stroke: u32,
    pub stroke_width: f32,
    pub fill: u32,
}

impl GizmoStyle {
    pub const DEFAULT_WIDTH: f32 = 2.5;
    pub const fn stroke(argb: u32) -> Self {
        Self::stroke_with_width(argb, Self::DEFAULT_WIDTH)
    }
    pub const fn stroke_with_width(argb: u32, width: f32) -> Self {
        Self::stroke_and_fill(argb, width, 0)
    }
    pub const fn fill(argb: u32) -> Self {
        Self::stroke_and_fill(0, 0., argb)
    }
    pub const fn stroke_and_fill(stroke: u32, stroke_width: f32, fill: u32) -> Self {
        Self {
            stroke,
            stroke_width,
            fill,
        }
    }
    pub fn has_fill(self) -> bool {
        self.fill != 0
    }
    pub fn has_stroke(self) -> bool {
        self.stroke != 0 && self.stroke_width > 0.
    }
    pub fn multiplied_stroke(self, multiplier: f32) -> u32 {
        multiply_alpha(self.stroke, multiplier)
    }
    pub fn multiplied_fill(self, multiplier: f32) -> u32 {
        multiply_alpha(self.fill, multiplier)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LineGizmo {
    pub start: Vec3,
    pub end: Vec3,
    pub color: u32,
    pub width: f32,
}
impl LineGizmo {
    pub const DEFAULT_WIDTH: f32 = 3.0;
}
impl Gizmo for LineGizmo {
    fn emit(&self, sink: &mut dyn GizmoPrimitives, alpha: f32) {
        sink.add_line(
            self.start,
            self.end,
            multiply_alpha(self.color, alpha),
            self.width,
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PointGizmo {
    pub pos: Vec3,
    pub color: u32,
    pub size: f32,
}
impl Gizmo for PointGizmo {
    fn emit(&self, sink: &mut dyn GizmoPrimitives, alpha: f32) {
        sink.add_point(self.pos, multiply_alpha(self.color, alpha), self.size);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ArrowGizmo {
    pub start: Vec3,
    pub end: Vec3,
    pub color: u32,
    pub width: f32,
}
impl ArrowGizmo {
    pub const DEFAULT_WIDTH: f32 = 2.5;
}
impl Gizmo for ArrowGizmo {
    fn emit(&self, sink: &mut dyn GizmoPrimitives, alpha: f32) {
        let color = multiply_alpha(self.color, alpha);
        sink.add_line(self.start, self.end, color, self.width);
        let delta = (self.end - self.start).to_f32_array();
        let normalize = |[x, y, z]: [f32; 3]| {
            let reciprocal = (x * x + (y * y + z * z)).sqrt().recip();
            [x * reciprocal, y * reciprocal, z * reciprocal]
        };
        let [x, y, z] = normalize(normalize(delta));
        let quaternion = if x < -1.0 + 1e-6 {
            Quaternion([0., -1., 0., 0.])
        } else {
            let twice_cosine = ((1.0 + x) * 2.0).sqrt();
            let reciprocal = twice_cosine.recip();
            Quaternion([0., -z * reciprocal, y * reciprocal, twice_cosine * 0.5]).normalized()
        };
        let [x, y, z, w] = quaternion.0;
        let inverse_norm = (x * x + y * y + z * z + w * w).recip();
        let rotation = quaternion.matrix().mul_component_wise(inverse_norm);
        let length = (self.end.distance(self.start) * f64::from(0.1_f32))
            .clamp(f64::from(0.1_f32), 1.0) as f32;
        for tip in [
            [-length, length, 0.],
            [-length, 0., length],
            [-length, -length, 0.],
            [-length, 0., -length],
        ] {
            let [x, y, z] = rotation.transform(tip).map(f64::from);
            sink.add_line(self.end + Vec3::new(x, y, z), self.end, color, self.width);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CircleGizmo {
    pub pos: Vec3,
    pub radius: f32,
    pub style: GizmoStyle,
}
impl Gizmo for CircleGizmo {
    fn emit(&self, sink: &mut dyn GizmoPrimitives, alpha: f32) {
        if !self.style.has_fill() && !self.style.has_stroke() {
            return;
        }
        let mut points = [self.pos; 21];
        for (i, point) in points[..20].iter_mut().enumerate() {
            let theta = i as f32 * (std::f64::consts::PI / 10.) as f32;
            let (sine, cosine) = f64::from(theta).sin_cos();
            *point = self.pos
                + Vec3::new(
                    f64::from((f64::from(self.radius) * cosine) as f32),
                    0.,
                    f64::from((f64::from(self.radius) * sine) as f32),
                );
        }
        points[20] = points[0];
        if self.style.has_fill() {
            sink.add_triangle_fan(&points, self.style.multiplied_fill(alpha));
        }
        if self.style.has_stroke() {
            let color = self.style.multiplied_stroke(alpha);
            for i in 0..20 {
                sink.add_line(points[i], points[i + 1], color, self.style.stroke_width);
            }
        }
    }
}

fn corners(a: Vec3, b: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|index| {
        Vec3::new(
            if index & 1 == 0 { a.x } else { b.x },
            if index & 2 == 0 { a.y } else { b.y },
            if index & 4 == 0 { a.z } else { b.z },
        )
    })
}

#[derive(Clone, Copy, Debug)]
pub struct RectGizmo {
    pub corners: [Vec3; 4],
    pub style: GizmoStyle,
}
impl RectGizmo {
    pub fn from_cuboid_face(a: Vec3, b: Vec3, face: Direction, style: GizmoStyle) -> Self {
        let vertices = corners(a, b);
        let indices = match face {
            Direction::Down => [0, 1, 5, 4],
            Direction::Up => [2, 6, 7, 3],
            Direction::North => [0, 2, 3, 1],
            Direction::South => [4, 5, 7, 6],
            Direction::West => [0, 4, 6, 2],
            Direction::East => [1, 3, 7, 5],
        };
        Self {
            corners: indices.map(|index| vertices[index]),
            style,
        }
    }
}
impl Gizmo for RectGizmo {
    fn emit(&self, sink: &mut dyn GizmoPrimitives, alpha: f32) {
        if self.style.has_fill() {
            sink.add_quad(self.corners, self.style.multiplied_fill(alpha));
        }
        if self.style.has_stroke() {
            let color = self.style.multiplied_stroke(alpha);
            for i in 0..4 {
                sink.add_line(
                    self.corners[i],
                    self.corners[(i + 1) % 4],
                    color,
                    self.style.stroke_width,
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CuboidGizmo {
    pub aabb: Aabb,
    pub style: GizmoStyle,
    pub colored_corner_stroke: bool,
}
impl Gizmo for CuboidGizmo {
    fn emit(&self, sink: &mut dyn GizmoPrimitives, alpha: f32) {
        let [x0, y0, z0] = self.aabb.min;
        let [x1, y1, z1] = self.aabb.max;
        let a = Vec3::new(x0, y0, z0);
        let b = Vec3::new(x1, y1, z1);
        if self.style.has_fill() {
            let color = self.style.multiplied_fill(alpha);
            for face in [
                Direction::East,
                Direction::West,
                Direction::North,
                Direction::South,
                Direction::Up,
                Direction::Down,
            ] {
                sink.add_quad(
                    RectGizmo::from_cuboid_face(a, b, face, self.style).corners,
                    color,
                );
            }
        }
        if self.style.has_stroke() {
            let points = corners(a, b);
            let color = self.style.multiplied_stroke(alpha);
            let edges = [
                (0, 1),
                (0, 2),
                (0, 4),
                (1, 3),
                (3, 2),
                (2, 6),
                (6, 4),
                (4, 5),
                (5, 1),
                (6, 7),
                (5, 7),
                (3, 7),
            ];
            let tints = [
                (-34953_i32) as u32,
                (-8913033_i32) as u32,
                (-8947713_i32) as u32,
            ];
            for (index, (start, end)) in edges.into_iter().enumerate() {
                let stroke = if self.colored_corner_stroke && index < 3 {
                    multiply_color(color, tints[index])
                } else {
                    color
                };
                sink.add_line(points[start], points[end], stroke, self.style.stroke_width);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub color: u32,
    pub scale: f32,
    pub adjust_left: Option<f64>,
}
impl TextStyle {
    pub const DEFAULT_SCALE: f32 = 0.32;
    pub const fn white_and_centered() -> Self {
        Self::for_color_and_centered(u32::MAX)
    }
    pub const fn for_color_and_centered(color: u32) -> Self {
        Self {
            color,
            scale: Self::DEFAULT_SCALE,
            adjust_left: None,
        }
    }
    pub const fn for_color(color: u32) -> Self {
        Self::for_color_and_centered(color).with_left_alignment(0.)
    }
    pub const fn with_scale(self, scale: f32) -> Self {
        Self { scale, ..self }
    }
    pub const fn with_left_alignment(self, align: f32) -> Self {
        Self {
            adjust_left: Some(align as f64),
            ..self
        }
    }
}

#[derive(Clone, Debug)]
pub struct TextGizmo {
    pub pos: Vec3,
    pub text: String,
    pub style: TextStyle,
}
impl Gizmo for TextGizmo {
    fn emit(&self, sink: &mut dyn GizmoPrimitives, alpha: f32) {
        let mut style = self.style;
        if alpha < 1.0 {
            style.color = multiply_alpha(style.color, alpha);
        }
        sink.add_text(self.pos, &self.text, style);
    }
}

pub trait GizmoCollector {
    fn add(&self, gizmo: Box<dyn Gizmo>) -> GizmoProperties;
}

pub struct NoopCollector;
impl GizmoCollector for NoopCollector {
    fn add(&self, _: Box<dyn Gizmo>) -> GizmoProperties {
        GizmoProperties::default()
    }
}

#[derive(Clone, Default)]
pub struct GizmoProperties(Option<Rc<GizmoInstance>>);

impl GizmoProperties {
    pub fn set_always_on_top(&self) -> &Self {
        if let Some(instance) = &self.0 {
            instance.always_on_top.set(true);
        }
        self
    }

    pub fn persist_for_millis(&self, milliseconds: i32) -> &Self {
        self.persist_at(current_millis(), milliseconds)
    }

    pub fn persist_at(&self, now: i64, milliseconds: i32) -> &Self {
        if let Some(instance) = &self.0 {
            instance.start_time.set(now);
            instance
                .expire_time
                .set(now.wrapping_add(i64::from(milliseconds)));
        }
        self
    }

    pub fn fade_out(&self) -> &Self {
        if let Some(instance) = &self.0 {
            instance.fade_out.set(true);
        }
        self
    }
}

fn current_millis() -> i64 {
    static START: OnceLock<Instant> = OnceLock::new();
    // Match the collector's zero expiry sentinel even during its first millisecond.
    START.get_or_init(Instant::now).elapsed().as_millis() as i64 + 1
}

pub struct GizmoInstance {
    gizmo: Box<dyn Gizmo>,
    always_on_top: Cell<bool>,
    start_time: Cell<i64>,
    expire_time: Cell<i64>,
    fade_out: Cell<bool>,
}

impl GizmoInstance {
    pub fn gizmo(&self) -> &dyn Gizmo {
        &*self.gizmo
    }
    pub fn is_always_on_top(&self) -> bool {
        self.always_on_top.get()
    }
    pub fn expire_time_millis(&self) -> i64 {
        self.expire_time.get()
    }
    pub fn alpha_multiplier(&self, now: i64) -> f32 {
        if self.fade_out.get() {
            let start = self.start_time.get();
            let duration = self.expire_time.get().wrapping_sub(start);
            1.0 - (now.wrapping_sub(start) as f32 / duration as f32).clamp(0., 1.)
        } else {
            1.0
        }
    }
}

#[derive(Default)]
pub struct SimpleGizmoCollector {
    gizmos: RefCell<Vec<Rc<GizmoInstance>>>,
    temporary: RefCell<Vec<Rc<GizmoInstance>>>,
}

impl GizmoCollector for SimpleGizmoCollector {
    fn add(&self, gizmo: Box<dyn Gizmo>) -> GizmoProperties {
        let instance = Rc::new(GizmoInstance {
            gizmo,
            always_on_top: Cell::new(false),
            start_time: Cell::new(0),
            expire_time: Cell::new(0),
            fade_out: Cell::new(false),
        });
        self.gizmos.borrow_mut().push(instance.clone());
        GizmoProperties(Some(instance))
    }
}

impl SimpleGizmoCollector {
    pub fn gizmos(&self) -> Vec<Rc<GizmoInstance>> {
        self.gizmos.borrow().clone()
    }
    pub fn add_temporary_gizmos(&self, instances: impl IntoIterator<Item = Rc<GizmoInstance>>) {
        self.temporary.borrow_mut().extend(instances);
    }
    pub fn drain_gizmos(&self) -> Vec<Rc<GizmoInstance>> {
        self.drain_at(current_millis())
    }
    pub fn drain_at(&self, now: i64) -> Vec<Rc<GizmoInstance>> {
        let mut gizmos = self.gizmos.borrow_mut();
        let mut result = gizmos.clone();
        result.append(&mut self.temporary.borrow_mut());
        gizmos.retain(|instance| instance.expire_time_millis() >= now);
        result
    }
}

thread_local! {
    static COLLECTOR: RefCell<Option<Rc<dyn GizmoCollector>>> = const { RefCell::new(None) };
}

#[must_use]
pub struct TemporaryCollection {
    previous: Option<Option<Rc<dyn GizmoCollector>>>,
}
impl TemporaryCollection {
    pub fn close(&mut self) {
        if let Some(previous) = self.previous.take() {
            COLLECTOR.with(|active| {
                active.replace(previous);
            });
        }
    }
}
impl Drop for TemporaryCollection {
    fn drop(&mut self) {
        self.close();
    }
}

pub struct Gizmos;
impl Gizmos {
    pub fn with_collector(collector: Rc<dyn GizmoCollector>) -> TemporaryCollection {
        let previous = COLLECTOR.with(|active| active.replace(Some(collector)));
        TemporaryCollection {
            previous: Some(previous),
        }
    }

    #[track_caller]
    pub fn add_gizmo(gizmo: impl Gizmo + 'static) -> GizmoProperties {
        let collector = COLLECTOR.with(|active| active.borrow().clone());
        collector
            .expect("Gizmos cannot be created here! No GizmoCollector has been registered.")
            .add(Box::new(gizmo))
    }

    pub fn cuboid(aabb: Aabb, style: GizmoStyle) -> GizmoProperties {
        Self::colored_cuboid(aabb, style, false)
    }
    pub fn colored_cuboid(
        aabb: Aabb,
        style: GizmoStyle,
        colored_corner_stroke: bool,
    ) -> GizmoProperties {
        Self::add_gizmo(CuboidGizmo {
            aabb,
            style,
            colored_corner_stroke,
        })
    }
    pub fn block_cuboid(pos: BlockPos, padding: f32, style: GizmoStyle) -> GizmoProperties {
        Self::cuboid(
            Aabb::from_block(pos).inflate(Vec3::splat(f64::from(padding))),
            style,
        )
    }
    pub fn circle(pos: Vec3, radius: f32, style: GizmoStyle) -> GizmoProperties {
        Self::add_gizmo(CircleGizmo { pos, radius, style })
    }
    pub fn line(start: Vec3, end: Vec3, color: u32) -> GizmoProperties {
        Self::line_with_width(start, end, color, LineGizmo::DEFAULT_WIDTH)
    }
    pub fn line_with_width(start: Vec3, end: Vec3, color: u32, width: f32) -> GizmoProperties {
        Self::add_gizmo(LineGizmo {
            start,
            end,
            color,
            width,
        })
    }
    pub fn arrow(start: Vec3, end: Vec3, color: u32) -> GizmoProperties {
        Self::arrow_with_width(start, end, color, ArrowGizmo::DEFAULT_WIDTH)
    }
    pub fn arrow_with_width(start: Vec3, end: Vec3, color: u32, width: f32) -> GizmoProperties {
        Self::add_gizmo(ArrowGizmo {
            start,
            end,
            color,
            width,
        })
    }
    pub fn rect(corners: [Vec3; 4], style: GizmoStyle) -> GizmoProperties {
        Self::add_gizmo(RectGizmo { corners, style })
    }
    pub fn face_rect(a: Vec3, b: Vec3, face: Direction, style: GizmoStyle) -> GizmoProperties {
        Self::add_gizmo(RectGizmo::from_cuboid_face(a, b, face, style))
    }
    pub fn point(pos: Vec3, color: u32, size: f32) -> GizmoProperties {
        Self::add_gizmo(PointGizmo { pos, color, size })
    }
    pub fn billboard_text(text: impl Into<String>, pos: Vec3, style: TextStyle) -> GizmoProperties {
        Self::add_gizmo(TextGizmo {
            pos,
            text: text.into(),
            style,
        })
    }
    pub fn billboard_text_over_block(
        text: impl Into<String>,
        block: BlockPos,
        row: i32,
        color: u32,
        scale: f32,
    ) -> GizmoProperties {
        let pos = Vec3::at_lower_corner_with_offset(
            block,
            Vec3::new(0.5, 1.3 + f64::from(row) * 0.2, 0.5),
        );
        let properties = Self::billboard_text(
            text,
            pos,
            TextStyle::for_color_and_centered(color).with_scale(scale),
        );
        properties.set_always_on_top();
        properties
    }
    pub fn billboard_text_over_mob(
        text: impl Into<String>,
        block: BlockPos,
        y: f64,
        row: i32,
        color: u32,
        scale: f32,
    ) -> GizmoProperties {
        let pos = Vec3::new(
            f64::from(block[0]) + 0.5,
            y + 2.4 + f64::from(row) * 0.25,
            f64::from(block[2]) + 0.5,
        );
        let properties = Self::billboard_text(
            text,
            pos,
            TextStyle::for_color(color)
                .with_scale(scale)
                .with_left_alignment(0.5),
        );
        properties.set_always_on_top();
        properties
    }
}
