//! Item use and block placement queries.
use super::ItemStack;

pub type BlockPos = [i32; 3];
pub type Vec3 = [f64; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Direction {
    pub fn step(self) -> BlockPos {
        match self {
            Self::Down => [0, -1, 0],
            Self::Up => [0, 1, 0],
            Self::North => [0, 0, -1],
            Self::South => [0, 0, 1],
            Self::West => [-1, 0, 0],
            Self::East => [1, 0, 0],
        }
    }
    pub fn opposite(self) -> Self {
        match self {
            Self::Down => Self::Up,
            Self::Up => Self::Down,
            Self::North => Self::South,
            Self::South => Self::North,
            Self::West => Self::East,
            Self::East => Self::West,
        }
    }
    fn rotation(self) -> f32 {
        match self {
            Self::South => 0.0,
            Self::West => 90.0,
            Self::North => 180.0,
            Self::East => 270.0,
            Self::Up | Self::Down => -90.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    Main,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitResult {
    pub position: BlockPos,
    pub face: Direction,
    pub location: Vec3,
    pub inside: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerView {
    pub yaw: f32,
    pub pitch: f32,
    pub direction: Direction,
    pub secondary_use: bool,
}

impl PlayerView {
    pub fn nearest_directions(self) -> [Direction; 6] {
        let (sin_pitch, cos_pitch) = direction_sin_cos(self.pitch);
        let (sin_yaw, cos_yaw) = direction_sin_cos(-self.yaw);
        let x = sin_yaw.abs() * cos_pitch;
        let y = sin_pitch.abs();
        let z = cos_yaw.abs() * cos_pitch;
        let east = if sin_yaw > 0.0 {
            Direction::East
        } else {
            Direction::West
        };
        let up = if sin_pitch < 0.0 {
            Direction::Up
        } else {
            Direction::Down
        };
        let south = if cos_yaw > 0.0 {
            Direction::South
        } else {
            Direction::North
        };
        let [a, b, c] = if sin_yaw.abs() > cos_yaw.abs() {
            if y > x {
                [up, east, south]
            } else if z > y {
                [east, south, up]
            } else {
                [east, up, south]
            }
        } else if y > z {
            [up, south, east]
        } else if x > y {
            [south, east, up]
        } else {
            [south, up, east]
        };
        [a, b, c, c.opposite(), b.opposite(), a.opposite()]
    }
}

// Direction.orderedByNearest uses the Mth lookup table. Compute its two
// entries directly to preserve the strict comparisons around tied directions.
fn direction_sin_cos(angle: f32) -> (f32, f32) {
    const TABLE_SCALE: f64 = 10_430.378_350_470_453;
    let radians = f64::from(angle * (std::f32::consts::PI / 180.0));
    let entry = |offset| {
        let index = ((radians * TABLE_SCALE + offset) as i64) & 65_535;
        (index as f64 / TABLE_SCALE).sin() as f32
    };
    (entry(0.0), entry(16_384.0))
}

#[derive(Clone, Debug)]
pub struct UseOnContext {
    pub player: Option<PlayerView>,
    pub hand: Hand,
    pub item: ItemStack,
    pub hit: HitResult,
}

impl UseOnContext {
    pub fn clicked_pos(&self) -> BlockPos {
        self.hit.position
    }
    pub fn clicked_face(&self) -> Direction {
        self.hit.face
    }
    pub fn click_location(&self) -> Vec3 {
        self.hit.location
    }
    pub fn is_inside(&self) -> bool {
        self.hit.inside
    }
    pub fn horizontal_direction(&self) -> Direction {
        self.player.map_or(Direction::North, |p| p.direction)
    }
    pub fn secondary_use(&self) -> bool {
        self.player.is_some_and(|p| p.secondary_use)
    }
    pub fn rotation(&self) -> f32 {
        self.player.map_or(0.0, |p| p.yaw)
    }
}

#[derive(Clone, Debug)]
pub struct BlockPlaceContext {
    pub use_on: UseOnContext,
    relative: BlockPos,
    replace_clicked: bool,
}

impl BlockPlaceContext {
    pub fn new(use_on: UseOnContext, replaceable: impl FnOnce(BlockPos, &Self) -> bool) -> Self {
        let step = use_on.clicked_face().step();
        let clicked = use_on.clicked_pos();
        let relative = std::array::from_fn(|axis| clicked[axis].wrapping_add(step[axis]));
        let mut context = Self {
            use_on,
            relative,
            replace_clicked: true,
        };
        context.replace_clicked = replaceable(clicked, &context);
        context
    }

    pub fn at(
        &self,
        position: BlockPos,
        face: Direction,
        replaceable: impl FnOnce(BlockPos, &Self) -> bool,
    ) -> Self {
        let step = face.step();
        let location = std::array::from_fn(|axis| {
            f64::from(position[axis]) + 0.5 + f64::from(step[axis]) * 0.5
        });
        let hit = HitResult {
            position,
            face,
            location,
            inside: false,
        };
        Self::new(
            UseOnContext {
                hit,
                ..self.use_on.clone()
            },
            replaceable,
        )
    }

    pub fn clicked_pos(&self) -> BlockPos {
        if self.replace_clicked {
            self.use_on.clicked_pos()
        } else {
            self.relative
        }
    }
    pub fn replacing_clicked_on_block(&self) -> bool {
        self.replace_clicked
    }
    pub fn can_place(&self, replaceable: impl FnOnce(BlockPos, &Self) -> bool) -> bool {
        self.replace_clicked || replaceable(self.clicked_pos(), self)
    }
    pub fn nearest_looking_direction(&self) -> Option<Direction> {
        self.use_on.player.map(|p| p.nearest_directions()[0])
    }
    pub fn nearest_looking_vertical_direction(&self) -> Option<Direction> {
        self.use_on.player.map(|p| {
            if p.pitch < 0.0 {
                Direction::Up
            } else {
                Direction::Down
            }
        })
    }
    pub fn nearest_looking_directions(&self) -> Option<[Direction; 6]> {
        let mut directions = self.use_on.player?.nearest_directions();
        if !self.replace_clicked {
            let opposite = self.use_on.clicked_face().opposite();
            if let Some(index) = directions
                .iter()
                .position(|&direction| direction == opposite)
            {
                directions[..=index].rotate_right(1);
            }
        }
        Some(directions)
    }
}

#[derive(Clone, Debug)]
pub struct DirectionalPlaceContext {
    pub use_on: UseOnContext,
    pub direction: Direction,
}

impl DirectionalPlaceContext {
    pub fn new(position: BlockPos, direction: Direction, item: ItemStack, face: Direction) -> Self {
        let [x, y, z] = position.map(f64::from);
        let hit = HitResult {
            position,
            face,
            location: [x + 0.5, y, z + 0.5],
            inside: false,
        };
        Self {
            use_on: UseOnContext {
                player: None,
                hand: Hand::Main,
                item,
                hit,
            },
            direction,
        }
    }
    pub fn clicked_pos(&self) -> BlockPos {
        self.use_on.clicked_pos()
    }
    pub fn can_place(&self, replaceable: impl FnOnce(BlockPos, &Self) -> bool) -> bool {
        replaceable(self.clicked_pos(), self)
    }
    pub fn replacing_clicked_on_block(
        &self,
        replaceable: impl FnOnce(BlockPos, &Self) -> bool,
    ) -> bool {
        self.can_place(replaceable)
    }
    pub fn nearest_looking_direction(&self) -> Direction {
        Direction::Down
    }
    pub fn nearest_looking_directions(&self) -> [Direction; 6] {
        use Direction::*;
        match self.direction {
            Down => [Down, North, East, South, West, Up],
            Up => [Down, Up, North, East, South, West],
            North => [Down, North, East, West, Up, South],
            South => [Down, South, East, West, Up, North],
            West => [Down, West, South, Up, North, East],
            East => [Down, East, South, Up, North, West],
        }
    }
    pub fn horizontal_direction(&self) -> Direction {
        match self.direction {
            Direction::Down | Direction::Up => Direction::North,
            direction => direction,
        }
    }
    pub fn secondary_use(&self) -> bool {
        false
    }
    pub fn rotation(&self) -> f32 {
        self.direction.rotation()
    }
}
