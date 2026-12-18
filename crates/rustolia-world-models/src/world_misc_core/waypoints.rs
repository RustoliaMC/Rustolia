use std::collections::HashMap;

pub type Vec3 = [f64; 3];
pub type BlockPos = [i32; 3];
pub type ChunkPos = [i32; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaypointStyleAsset;
pub struct WaypointStyleAssets;
impl WaypointStyleAssets {
    pub const ROOT_ID: &'static str = "minecraft:waypoint_style_asset";
    pub const DEFAULT: &'static str = "minecraft:default";
    pub const BOWTIE: &'static str = "minecraft:bowtie";
    pub fn create_id(path: &str) -> String {
        format!("minecraft:{path}")
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaypointIcon {
    pub style: String,
    pub color: Option<u32>,
}
impl Default for WaypointIcon {
    fn default() -> Self {
        Self {
            style: WaypointStyleAssets::DEFAULT.into(),
            color: None,
        }
    }
}
impl WaypointIcon {
    pub fn has_data(&self) -> bool {
        self.style != WaypointStyleAssets::DEFAULT || self.color.is_some()
    }
    pub fn with_team_color(&self, team: Option<super::scores::TeamColor>) -> Self {
        let color = self.color.or_else(|| {
            team.map(|color| {
                if color == super::scores::TeamColor::Black {
                    0xff303030
                } else {
                    color.rgb()
                }
            })
        });
        Self {
            style: self.style.clone(),
            color,
        }
    }
}
pub trait PartialTickSupplier<E> {
    fn apply(&self, entity: &E) -> f32;
}
impl<E, F: Fn(&E) -> f32> PartialTickSupplier<E> for F {
    fn apply(&self, entity: &E) -> f32 {
        self(entity)
    }
}
pub trait WaypointEntity {
    fn block_position(&self) -> BlockPos;
    fn eye_position(&self, partial_tick: f32) -> Vec3;
}
pub trait WaypointWorld {
    type Entity: WaypointEntity;
    fn entity(&self, id: [u8; 16]) -> Option<&Self::Entity>;
}
pub trait Projector {
    fn project_point_to_screen(&self, point: Vec3) -> Vec3;
    fn project_horizon_to_screen(&self) -> f64;
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub yaw: f32,
    pub position: Vec3,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PitchDirection {
    None,
    Up,
    Down,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WaypointId {
    Uuid([u8; 16]),
    Name(String),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WaypointPosition {
    Empty,
    Block(BlockPos),
    Chunk(ChunkPos),
    Azimuth(f32),
}
#[derive(Clone, Debug, PartialEq)]
pub struct TrackedWaypoint {
    pub id: WaypointId,
    pub icon: WaypointIcon,
    pub position: WaypointPosition,
}

fn center(pos: BlockPos) -> Vec3 {
    pos.map(|value| f64::from(value) + 0.5)
}
fn chunk_center([x, z]: ChunkPos, y: i32) -> Vec3 {
    center([
        x.wrapping_mul(16).wrapping_add(8),
        y,
        z.wrapping_mul(16).wrapping_add(8),
    ])
}
fn manhattan(a: BlockPos, b: BlockPos) -> u64 {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| u64::from(a.abs_diff(b)))
        .sum()
}
fn distance_sq([x, y, z]: Vec3, [other_x, other_y, other_z]: Vec3) -> f64 {
    let (dx, dy, dz) = (x - other_x, y - other_y, z - other_z);
    dx * dx + dy * dy + dz * dz
}
fn degrees_difference(from: f32, to: f32) -> f32 {
    let angle = (to - from) % 360.0;
    if angle >= 180.0 {
        angle - 360.0
    } else if angle < -180.0 {
        angle + 360.0
    } else {
        angle
    }
}
fn canvas_atan2(mut y: f64, mut x: f64) -> f64 {
    let squared = x * x + y * y;
    if squared.is_nan() {
        return f64::NAN;
    }
    let (negative_x, negative_y) = (x < 0.0, y < 0.0);
    if negative_x {
        x = -x;
    }
    if negative_y {
        y = -y;
    }
    let steep = y > x;
    if steep {
        std::mem::swap(&mut x, &mut y);
    }
    let estimate =
        f64::from_bits(6_910_469_410_427_058_090u64.wrapping_sub(squared.to_bits() >> 1));
    let inverse = estimate * (1.5 - 0.5 * squared * estimate * estimate);
    x *= inverse;
    y *= inverse;
    let bias = f64::from_bits(4_805_340_802_404_319_232);
    let biased = bias + y;
    let index = biased.to_bits() as u32;
    if index > 256 || !biased.is_finite() {
        return f64::NAN;
    }
    let phi = (f64::from(index) / 256.0).asin();
    let delta = y * phi.cos() - x * (biased - bias);
    let mut angle = phi + (6.0 + delta * delta) * delta * (1.0 / 6.0);
    if steep {
        angle = std::f64::consts::FRAC_PI_2 - angle;
    }
    if negative_x {
        angle = std::f64::consts::PI - angle;
    }
    if negative_y {
        angle = -angle;
    }
    angle
}
fn direction_angle(from: Vec3, target: Vec3) -> f32 {
    canvas_atan2(from[0] - target[0], -(from[2] - target[2])) as f32
}
fn pitch(y: f64) -> PitchDirection {
    if y < -1.0 {
        PitchDirection::Down
    } else if y > 1.0 {
        PitchDirection::Up
    } else {
        PitchDirection::None
    }
}

impl TrackedWaypoint {
    pub fn new(id: WaypointId, icon: WaypointIcon, position: WaypointPosition) -> Self {
        Self { id, icon, position }
    }
    pub fn empty(id: [u8; 16]) -> Self {
        Self::new(
            WaypointId::Uuid(id),
            WaypointIcon::default(),
            WaypointPosition::Empty,
        )
    }
    pub fn set_position(id: [u8; 16], icon: WaypointIcon, pos: BlockPos) -> Self {
        Self::new(WaypointId::Uuid(id), icon, WaypointPosition::Block(pos))
    }
    pub fn set_chunk(id: [u8; 16], icon: WaypointIcon, pos: ChunkPos) -> Self {
        Self::new(WaypointId::Uuid(id), icon, WaypointPosition::Chunk(pos))
    }
    pub fn set_azimuth(id: [u8; 16], icon: WaypointIcon, angle: f32) -> Self {
        Self::new(WaypointId::Uuid(id), icon, WaypointPosition::Azimuth(angle))
    }
    pub fn update(&mut self, other: &Self) -> bool {
        if matches!(self.position, WaypointPosition::Empty) {
            return true;
        }
        if std::mem::discriminant(&self.position) != std::mem::discriminant(&other.position) {
            return false;
        }
        self.position = other.position;
        true
    }
    fn block_target<W: WaypointWorld>(
        &self,
        pos: BlockPos,
        world: &W,
        partial: &impl PartialTickSupplier<W::Entity>,
    ) -> Vec3 {
        if let WaypointId::Uuid(uuid) = self.id
            && let Some(entity) = world.entity(uuid)
            && manhattan(entity.block_position(), pos) <= 3
        {
            return entity.eye_position(partial.apply(entity));
        }
        center(pos)
    }
    pub fn yaw_angle_to_camera<W: WaypointWorld>(
        &self,
        world: &W,
        camera: Camera,
        partial: &impl PartialTickSupplier<W::Entity>,
    ) -> f64 {
        let angle = match self.position {
            WaypointPosition::Empty => return f64::NAN,
            WaypointPosition::Azimuth(angle) => angle,
            WaypointPosition::Chunk(pos) => direction_angle(
                camera.position,
                chunk_center(pos, camera.position[1] as i32),
            ),
            WaypointPosition::Block(pos) => {
                direction_angle(camera.position, self.block_target(pos, world, partial))
            }
        };
        f64::from(degrees_difference(
            camera.yaw,
            angle * (180.0f32 / std::f32::consts::PI),
        ))
    }
    pub fn pitch_direction_to_camera<W: WaypointWorld>(
        &self,
        world: &W,
        projector: &impl Projector,
        partial: &impl PartialTickSupplier<W::Entity>,
    ) -> PitchDirection {
        match self.position {
            WaypointPosition::Empty => PitchDirection::None,
            WaypointPosition::Chunk(_) | WaypointPosition::Azimuth(_) => {
                pitch(projector.project_horizon_to_screen())
            }
            WaypointPosition::Block(pos) => {
                let [_, y, z] =
                    projector.project_point_to_screen(self.block_target(pos, world, partial));
                if z <= 1.0 || z.is_nan() {
                    return pitch(y);
                }
                match pitch(-y) {
                    PitchDirection::None if y > 0.0 => PitchDirection::Up,
                    PitchDirection::None if y < 0.0 => PitchDirection::Down,
                    direction => direction,
                }
            }
        }
    }
    pub fn distance_squared(&self, entity: Vec3) -> f64 {
        match self.position {
            WaypointPosition::Empty | WaypointPosition::Azimuth(_) => f64::INFINITY,
            WaypointPosition::Block(pos) => distance_sq(entity, center(pos)),
            WaypointPosition::Chunk(pos) => {
                distance_sq(entity, chunk_center(pos, entity[1].floor() as i32))
            }
        }
    }

    pub fn encode(&self, output: &mut Vec<u8>) -> Result<(), WaypointCodecError> {
        if matches!(&self.id, WaypointId::Name(name) if name.encode_utf16().count() > 32_767)
            || self.icon.style.encode_utf16().count() > 32_767
        {
            return Err(WaypointCodecError::StringLength);
        }
        match &self.id {
            WaypointId::Uuid(id) => {
                output.push(1);
                output.extend(id);
            }
            WaypointId::Name(name) => {
                output.push(0);
                write_string(output, name);
            }
        }
        write_string(output, &self.icon.style);
        output.push(u8::from(self.icon.color.is_some()));
        if let Some(color) = self.icon.color {
            output.extend(&color.to_be_bytes()[1..]);
        }
        match self.position {
            WaypointPosition::Empty => output.push(0),
            WaypointPosition::Block(pos) => {
                output.push(1);
                for value in pos {
                    write_varint(output, value);
                }
            }
            WaypointPosition::Chunk(pos) => {
                output.push(2);
                for value in pos {
                    write_varint(output, value);
                }
            }
            WaypointPosition::Azimuth(angle) => {
                output.push(3);
                output.extend(angle.to_be_bytes());
            }
        }
        Ok(())
    }
    pub fn decode(input: &mut &[u8]) -> Result<Self, WaypointCodecError> {
        let id = if read_bytes::<1>(input)?[0] != 0 {
            WaypointId::Uuid(read_bytes(input)?)
        } else {
            WaypointId::Name(read_string(input)?)
        };
        let style = read_string(input)?;
        let color = if read_bytes::<1>(input)?[0] != 0 {
            let [r, g, b] = read_bytes(input)?;
            Some(u32::from_be_bytes([255, r, g, b]))
        } else {
            None
        };
        let position = match read_varint(input)? {
            0 => WaypointPosition::Empty,
            1 => WaypointPosition::Block([
                read_varint(input)?,
                read_varint(input)?,
                read_varint(input)?,
            ]),
            2 => WaypointPosition::Chunk([read_varint(input)?, read_varint(input)?]),
            3 => WaypointPosition::Azimuth(f32::from_be_bytes(read_bytes(input)?)),
            _ => return Err(WaypointCodecError::UnknownType),
        };
        Ok(Self::new(id, WaypointIcon { style, color }, position))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaypointCodecError {
    Truncated,
    VarIntTooLong,
    StringLength,
    Utf8,
    UnknownType,
}
fn write_varint(output: &mut Vec<u8>, value: i32) {
    let mut bits = value as u32;
    while bits >= 128 {
        output.push(bits as u8 | 128);
        bits >>= 7;
    }
    output.push(bits as u8);
}
fn read_varint(input: &mut &[u8]) -> Result<i32, WaypointCodecError> {
    let mut result = 0u32;
    for shift in (0..=28).step_by(7) {
        let [byte] = read_bytes(input)?;
        result |= u32::from(byte & 127) << shift;
        if byte < 128 {
            return Ok(result as i32);
        }
    }
    Err(WaypointCodecError::VarIntTooLong)
}
fn read_bytes<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], WaypointCodecError> {
    let (value, rest) = input
        .split_first_chunk::<N>()
        .ok_or(WaypointCodecError::Truncated)?;
    *input = rest;
    Ok(*value)
}
fn write_string(output: &mut Vec<u8>, value: &str) {
    write_varint(output, value.len() as i32);
    output.extend(value.as_bytes());
}
fn read_string(input: &mut &[u8]) -> Result<String, WaypointCodecError> {
    let len = read_varint(input)?;
    if !(0..=98_301).contains(&len) {
        return Err(WaypointCodecError::StringLength);
    }
    let (value, rest) = input
        .split_at_checked(len as usize)
        .ok_or(WaypointCodecError::Truncated)?;
    let value = std::str::from_utf8(value).map_err(|_| WaypointCodecError::Utf8)?;
    if value.encode_utf16().count() > 32_767 {
        return Err(WaypointCodecError::StringLength);
    }
    *input = rest;
    Ok(value.to_owned())
}

pub trait WaypointManager<W> {
    fn track_waypoint(&mut self, waypoint: W);
    fn update_waypoint(&mut self, waypoint: W);
    fn untrack_waypoint(&mut self, waypoint: W);
}
pub trait TrackedWaypointManager: WaypointManager<TrackedWaypoint> {}
#[derive(Debug, Default)]
pub struct TrackedWaypoints {
    pub waypoints: HashMap<WaypointId, TrackedWaypoint>,
}
impl WaypointManager<TrackedWaypoint> for TrackedWaypoints {
    fn track_waypoint(&mut self, waypoint: TrackedWaypoint) {
        self.waypoints.insert(waypoint.id.clone(), waypoint);
    }
    fn update_waypoint(&mut self, waypoint: TrackedWaypoint) {
        if let Some(current) = self.waypoints.get_mut(&waypoint.id) {
            current.update(&waypoint);
        }
    }
    fn untrack_waypoint(&mut self, waypoint: TrackedWaypoint) {
        self.waypoints.remove(&waypoint.id);
    }
}
impl TrackedWaypointManager for TrackedWaypoints {}
pub trait WaypointTransmitter<Receiver> {
    fn is_transmitting_waypoint(&self) -> bool;
    fn make_waypoint_connection_with(&self, receiver: &Receiver) -> Option<WaypointConnection>;
    fn waypoint_icon(&self) -> &WaypointIcon;
}
pub const REALLY_FAR_DISTANCE: f32 = 332.0;
#[derive(Clone, Copy, Debug)]
pub struct ReceiverVisibility {
    pub can_see_source: bool,
    pub receiver_spectator: bool,
    pub source_spectator: bool,
    pub indirect_passenger: bool,
    pub transmit_range: f64,
    pub receive_range: f64,
}
impl ReceiverVisibility {
    pub fn ignores_source(self, source: Vec3, receiver: Vec3) -> bool {
        if !self.can_see_source {
            return true;
        }
        if self.receiver_spectator {
            return false;
        }
        if self.source_spectator {
            return true;
        }
        let dx = source[0] - receiver[0];
        let dz = source[2] - receiver[2];
        if dx * dx + dz * dz < 4.0 && self.indirect_passenger {
            return true;
        }
        let range = if self.transmit_range.is_nan() || self.receive_range.is_nan() {
            f64::NAN
        } else {
            self.transmit_range.min(self.receive_range)
        };
        f64::from(entity_distance(source, receiver)) >= range
    }
}
fn entity_distance(source: Vec3, receiver: Vec3) -> f32 {
    let [dx, dy, dz] = std::array::from_fn(|index| (source[index] - receiver[index]) as f32);
    (dx * dx + dy * dy + dz * dz).sqrt()
}
pub fn is_really_far(source: Vec3, receiver: Vec3) -> bool {
    entity_distance(source, receiver) > REALLY_FAR_DISTANCE
}

pub fn is_chunk_visible(on_receiver_thread: bool, is_sent: impl FnOnce() -> bool) -> bool {
    on_receiver_thread && is_sent()
}

#[derive(Clone, Debug, PartialEq)]
pub enum WaypointPacket {
    Add(TrackedWaypoint),
    Update(TrackedWaypoint),
    Remove(TrackedWaypoint),
}
#[derive(Clone, Debug)]
pub struct WaypointConnection {
    pub last: TrackedWaypoint,
}
impl WaypointConnection {
    pub fn for_entity(
        id: [u8; 16],
        icon: WaypointIcon,
        source: Vec3,
        receiver: Vec3,
        source_chunk_visible: bool,
    ) -> Self {
        let position = if is_really_far(source, receiver) {
            WaypointPosition::Azimuth(direction_angle(receiver, source))
        } else if source_chunk_visible {
            WaypointPosition::Block(block_position(source))
        } else {
            WaypointPosition::Chunk(chunk_position(source))
        };
        Self {
            last: TrackedWaypoint::new(WaypointId::Uuid(id), icon, position),
        }
    }
    pub fn connect(&self) -> WaypointPacket {
        WaypointPacket::Add(self.last.clone())
    }
    pub fn disconnect(&self) -> WaypointPacket {
        let waypoint = TrackedWaypoint::new(
            self.last.id.clone(),
            WaypointIcon::default(),
            WaypointPosition::Empty,
        );
        WaypointPacket::Remove(waypoint)
    }
    pub fn is_broken(
        &self,
        source: Vec3,
        receiver: Vec3,
        ignored: bool,
        recorded_chunk_visible: bool,
    ) -> bool {
        ignored
            || match self.last.position {
                WaypointPosition::Empty => true,
                WaypointPosition::Block(last) => manhattan(last, block_position(source)) > 1,
                WaypointPosition::Chunk(last) => {
                    chessboard(last, chunk_position(source)) > 1 || recorded_chunk_visible
                }
                WaypointPosition::Azimuth(_) => {
                    recorded_chunk_visible || !is_really_far(source, receiver)
                }
            }
    }
    pub fn update(&mut self, source: Vec3, receiver: Vec3) -> Option<WaypointPacket> {
        let next = match self.last.position {
            WaypointPosition::Block(last) => {
                let now = block_position(source);
                (last != now).then_some(WaypointPosition::Block(now))
            }
            WaypointPosition::Chunk(last) => {
                let now = chunk_position(source);
                (last != now).then_some(WaypointPosition::Chunk(now))
            }
            WaypointPosition::Azimuth(last) => {
                let now = direction_angle(receiver, source);
                ((now - last).abs() > 0.008_726_646).then_some(WaypointPosition::Azimuth(now))
            }
            WaypointPosition::Empty => None,
        }?;
        self.last.position = next;
        Some(WaypointPacket::Update(self.last.clone()))
    }
}
fn block_position(pos: Vec3) -> BlockPos {
    pos.map(|coord| coord.floor() as i32)
}
fn chunk_position(pos: Vec3) -> ChunkPos {
    let [x, _, z] = block_position(pos);
    [x >> 4, z >> 4]
}
fn chessboard([x, z]: ChunkPos, [other_x, other_z]: ChunkPos) -> u32 {
    x.abs_diff(other_x).max(z.abs_diff(other_z))
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Entity(BlockPos);
    impl WaypointEntity for Entity {
        fn block_position(&self) -> BlockPos {
            self.0
        }
        fn eye_position(&self, partial: f32) -> Vec3 {
            [0.5, 1.5 + f64::from(partial), -1.5]
        }
    }
    struct World(Entity);
    impl WaypointWorld for World {
        type Entity = Entity;
        fn entity(&self, _id: [u8; 16]) -> Option<&Entity> {
            Some(&self.0)
        }
    }
    struct Screen;
    impl Projector for Screen {
        fn project_horizon_to_screen(&self) -> f64 {
            -1.25
        }
        fn project_point_to_screen(&self, point: Vec3) -> Vec3 {
            [0.0, point[1] - 1.75, 2.0]
        }
    }
    #[test]
    fn canvas_waypoint_positions_directions_distances_and_wire_format() {
        let id = [7; 16];
        let world = World(Entity([0, 0, 0]));
        let partial = |_: &Entity| 0.5;
        let camera = Camera {
            yaw: 45.0,
            position: [0.5, 2.0, 0.5],
        };
        let block = TrackedWaypoint::set_position(id, WaypointIcon::default(), [0, 0, 1]);
        assert_eq!(block.distance_squared(camera.position), 3.25);
        assert_eq!(block.yaw_angle_to_camera(&world, camera, &partial), 135.0);
        assert_eq!(
            block.pitch_direction_to_camera(&world, &Screen, &partial),
            PitchDirection::Up
        );
        let chunk = TrackedWaypoint::set_chunk(id, WaypointIcon::default(), [-1, 1]);
        assert_eq!(chunk.distance_squared([-7.5, -1.25, 24.5]), 0.0625);
        assert_eq!(
            chunk.yaw_angle_to_camera(&world, camera, &partial),
            -26.565_032_958_984_375
        );
        assert_eq!(
            chunk.pitch_direction_to_camera(&world, &Screen, &partial),
            PitchDirection::Down
        );
        let azimuth =
            TrackedWaypoint::set_azimuth(id, WaypointIcon::default(), std::f32::consts::FRAC_PI_2);
        assert_eq!(azimuth.yaw_angle_to_camera(&world, camera, &partial), 45.0);
        assert!(azimuth.distance_squared(camera.position).is_infinite());
        let empty = TrackedWaypoint::empty(id);
        assert!(empty.yaw_angle_to_camera(&world, camera, &partial).is_nan());
        // Exact packet contents recorded from Canvas's TrackedWaypoint.write.
        let expected_suffixes: &[&[u8]; 4] = &[
            &[0, 1, 0, 0, 1],
            &[0, 2, 255, 255, 255, 255, 15, 1],
            &[0, 3, 63, 201, 15, 219],
            &[0, 0],
        ];
        for (waypoint, suffix) in [block, chunk, azimuth, empty]
            .into_iter()
            .zip(expected_suffixes)
        {
            let mut bytes = Vec::new();
            waypoint.encode(&mut bytes).unwrap();
            let mut expected = vec![1];
            expected.extend([7; 16]);
            expected.extend(b"\x11minecraft:default");
            expected.extend(*suffix);
            assert_eq!(bytes, expected);
            assert_eq!(TrackedWaypoint::decode(&mut bytes.as_slice()), Ok(waypoint));
            assert!(TrackedWaypoint::decode(&mut &bytes[..bytes.len() - 1]).is_err());
        }
    }
    #[test]
    fn canvas_connection_thresholds_and_update_packets() {
        let origin = [0.0; 3];
        let mut block = WaypointConnection::for_entity(
            [0; 16],
            WaypointIcon::default(),
            origin,
            [332.0, 0.0, 0.0],
            true,
        );
        assert!(matches!(
            block.last.position,
            WaypointPosition::Block([0, 0, 0])
        ));
        assert!(!block.is_broken([1.0, 0.0, 0.0], origin, false, true));
        assert!(block.is_broken([2.0, 0.0, 0.0], origin, false, true));
        assert!(matches!(
            block.update([1.0, 0.0, 0.0], origin),
            Some(WaypointPacket::Update(_))
        ));
        assert!(block.update([1.1, 0.0, 0.0], origin).is_none());
        let far = WaypointConnection::for_entity(
            [0; 16],
            WaypointIcon::default(),
            origin,
            [333.0, 0.0, 0.0],
            true,
        );
        assert!(matches!(far.last.position, WaypointPosition::Azimuth(_)));
        assert!(!far.is_broken(origin, [333.0, 0.0, 0.0], false, false));
        assert!(far.is_broken(origin, [332.0, 0.0, 0.0], false, false));
    }
}
