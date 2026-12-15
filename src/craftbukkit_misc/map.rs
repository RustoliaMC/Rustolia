use super::{Holder, Key};

pub const MAP_SIZE: usize = 128;
pub const MAP_AREA: usize = MAP_SIZE * MAP_SIZE;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecorationType {
    pub registry_id: u32,
    pub asset: Key,
}

pub type CraftMapCursorType = Holder<DecorationType>;

impl CraftMapCursorType {
    pub fn legacy_value(&self) -> i8 {
        self.value.registry_id as i8
    }
}

#[derive(Clone, Debug)]
pub struct CraftMapCursor {
    pub x: i8,
    pub y: i8,
    pub direction: u8,
    pub kind: CraftMapCursorType,
    pub visible: bool,
    pub caption: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RenderData {
    pub cursors: Vec<CraftMapCursor>,
    pub buffer: Box<[u8; MAP_AREA]>,
}
impl Default for RenderData {
    fn default() -> Self {
        Self {
            cursors: Vec::new(),
            buffer: Box::new([0; MAP_AREA]),
        }
    }
}

#[derive(Clone, Debug)]
pub struct CraftMapCanvas {
    pub render: RenderData,
    pub base: Box<[u8; MAP_AREA]>,
}

impl Default for CraftMapCanvas {
    fn default() -> Self {
        let render = RenderData {
            buffer: Box::new([255; MAP_AREA]),
            ..RenderData::default()
        };
        Self {
            render,
            base: Box::new([0; MAP_AREA]),
        }
    }
}

fn pixel_index(x: i32, y: i32) -> Option<usize> {
    let limit = MAP_SIZE as i32;
    if (0..limit).contains(&x) && (0..limit).contains(&y) {
        Some(y as usize * MAP_SIZE + x as usize)
    } else {
        None
    }
}

impl CraftMapCanvas {
    /// Reports whether the map view needs to mark this pixel dirty.
    pub fn set_pixel(&mut self, x: i32, y: i32, color: u8) -> bool {
        let Some(index) = pixel_index(x, y) else {
            return false;
        };
        let pixel = &mut self.render.buffer[index];
        if *pixel == color {
            return false;
        }
        *pixel = color;
        true
    }
    pub fn pixel(&self, x: i32, y: i32) -> u8 {
        pixel_index(x, y).map_or(0, |i| self.render.buffer[i])
    }
    pub fn base_pixel(&self, x: i32, y: i32) -> u8 {
        pixel_index(x, y).map_or(0, |i| self.base[i])
    }
    pub fn set_pixel_color(
        &mut self,
        x: i32,
        y: i32,
        color: Option<u32>,
        lookup: impl FnOnce(u32) -> u8,
    ) -> bool {
        self.set_pixel(x, y, color.map_or(255, lookup))
    }
    pub fn pixel_color(
        &self,
        x: i32,
        y: i32,
        lookup: impl FnOnce(u8) -> Option<u32>,
    ) -> Option<u32> {
        match self.pixel(x, y) {
            255 => None,
            color => lookup(color),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canvas_bounds_and_transparent_pixel() {
        let mut canvas = CraftMapCanvas::default();
        assert_eq!(canvas.pixel(127, 127), 255);
        assert!(canvas.set_pixel(127, 127, 14));
        assert!(!canvas.set_pixel(127, 127, 14));
        assert_eq!(canvas.pixel(127, 127), 14);
        assert_eq!(canvas.base_pixel(127, 127), 0);
        assert!(!canvas.set_pixel(128, 127, 14));
        assert!(!canvas.set_pixel(-1, 0, 14));
        assert_eq!(canvas.pixel(0, i32::MIN), 0);
    }
}
