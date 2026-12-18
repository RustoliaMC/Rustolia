//! Minecart movement interfaces, command block, and spawner variants.

use super::super::{BlockPos, Vec3};

mod interpolation;
mod new_behavior;

pub use interpolation::{MinecartInterpolation, MinecartStep, StepPartialTicks};
pub use new_behavior::*;

pub trait MinecartBehavior<W: MinecartWorld> {
    fn cart(&self) -> &Minecart;
    fn cart_mut(&mut self) -> &mut Minecart;
    fn tick(&mut self, world: &mut W);
    fn move_along_track(&mut self, world: &mut W);
    fn step_along_track(
        &mut self,
        world: &mut W,
        pos: BlockPos,
        shape: RailShape,
        movement_left: f64,
    ) -> f64;
    fn push_and_pickup_entities(&mut self, world: &mut W) -> bool;
    fn max_speed(&self) -> f64;
    fn slowdown_factor(&self) -> f64;

    fn on_interpolation_start(&mut self) {}

    fn lerp_motion(&mut self, movement: Vec3) {
        self.cart_mut().velocity = movement;
    }

    fn known_movement(&self, movement: Vec3) -> Vec3 {
        movement
    }

    fn motion_direction(&self) -> HorizontalDirection {
        HorizontalDirection::from_yaw(self.cart().yaw)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HorizontalDirection {
    South,
    West,
    North,
    East,
}

impl HorizontalDirection {
    pub fn from_yaw(yaw: f32) -> Self {
        match ((f64::from(yaw) / 90. + 0.5).floor() as i32) & 3 {
            0 => Self::South,
            1 => Self::West,
            2 => Self::North,
            _ => Self::East,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MinecartCommandBlock<C: MinecartCommand> {
    pub command_block: C,
    pub synced_command: String,
    pub synced_last_output: C::Output,
    last_activated: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CommandSource {
    pub position: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub permission_level: u8,
    pub valid: bool,
}

pub trait MinecartCommand {
    type Output: Clone;
    type Saved;
    fn load(&mut self, saved: &Self::Saved);
    fn save(&self) -> Self::Saved;
    fn command(&self) -> &str;
    fn set_command(&mut self, command: String);
    fn last_output(&self) -> &Self::Output;
    fn set_last_output(&mut self, output: Self::Output);
    fn perform_command(&mut self, source: CommandSource);
}

impl<C: MinecartCommand> MinecartCommandBlock<C> {
    pub const DROP_ITEM: &str = "minecraft:minecart";
    pub const PICK_ITEM: &str = "minecraft:command_block_minecart";
    pub const DISPLAY_BLOCK: &str = "minecraft:command_block";
    pub const ACTIVATION_DELAY: i32 = 4;

    pub fn new(command_block: C) -> Self {
        Self {
            synced_command: command_block.command().to_owned(),
            synced_last_output: command_block.last_output().clone(),
            command_block,
            last_activated: 0,
        }
    }

    pub fn load(&mut self, saved: &C::Saved) {
        self.command_block.load(saved);
        self.sync();
    }

    pub fn save(&self) -> C::Saved {
        self.command_block.save()
    }

    pub fn sync(&mut self) {
        self.synced_command = self.command_block.command().to_owned();
        self.synced_last_output = self.command_block.last_output().clone();
    }

    pub fn receive_command(&mut self, command: String) {
        self.command_block.set_command(command.clone());
        self.synced_command = command;
    }

    pub fn receive_last_output(&mut self, output: C::Output) {
        self.command_block.set_last_output(output.clone());
        self.synced_last_output = output;
    }

    pub fn activate(&mut self, tick: i32, powered: bool, source: CommandSource) -> bool {
        if !powered || tick.wrapping_sub(self.last_activated) < Self::ACTIVATION_DELAY {
            return false;
        }
        self.command_block.perform_command(source);
        self.last_activated = tick;
        self.sync();
        true
    }

    /// Canvas disables player interaction with the command block minecart.
    pub const fn interact(&self) -> InteractionResult {
        InteractionResult::Fail
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InteractionResult {
    Fail,
}

pub trait SpawnerLogic {
    type Saved;
    fn server_tick(&mut self, pos: BlockPos, broadcast_entity_event: impl FnMut(u8));
    fn client_tick(&mut self, pos: BlockPos);
    fn on_event(&mut self, server: bool, id: u8);
    fn load(&mut self, pos: BlockPos, saved: &Self::Saved);
    fn save(&self) -> Self::Saved;
}

pub struct MinecartSpawner<S> {
    pub spawner: S,
    server: bool,
}

impl<S: SpawnerLogic> MinecartSpawner<S> {
    pub const DROP_ITEM: &str = "minecraft:minecart";
    pub const PICK_ITEM: &str = "minecraft:minecart";
    pub const DISPLAY_BLOCK: &str = "minecraft:spawner";

    pub fn new(spawner: S, server: bool) -> Self {
        Self { spawner, server }
    }

    pub fn tick(
        &mut self,
        tick_cart: impl FnOnce() -> Vec3,
        broadcast_entity_event: impl FnMut(u8),
    ) {
        let position = BlockPos::containing(tick_cart());
        if self.server {
            self.spawner.server_tick(position, broadcast_entity_event);
        } else {
            self.spawner.client_tick(position);
        }
    }

    pub fn handle_entity_event(&mut self, id: u8) {
        self.spawner.on_event(self.server, id);
    }

    pub fn load(&mut self, position: Vec3, saved: &S::Saved) {
        self.spawner.load(BlockPos::containing(position), saved);
    }

    pub fn save(&self) -> S::Saved {
        self.spawner.save()
    }
}
