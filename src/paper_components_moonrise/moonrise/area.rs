use super::chunk_key;
use std::{collections::HashMap, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaChange {
    Add,
    Remove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidArea;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkArea {
    x: i64,
    z: i64,
    radius: i64,
}

impl ChunkArea {
    pub fn new(x: i32, z: i32, radius: i32) -> Result<Self, InvalidArea> {
        if radius < 0
            || x.checked_sub(radius).is_none()
            || x.checked_add(radius).is_none()
            || z.checked_sub(radius).is_none()
            || z.checked_add(radius).is_none()
        {
            return Err(InvalidArea);
        }
        Ok(Self {
            x: x.into(),
            z: z.into(),
            radius: radius.into(),
        })
    }

    pub fn center(self) -> [i32; 2] {
        [self.x as i32, self.z as i32]
    }

    pub fn radius(self) -> i32 {
        self.radius as i32
    }

    fn contains(self, x: i64, z: i64) -> bool {
        (self.x - x).abs().max((self.z - z).abs()) <= self.radius
    }

    fn visit(self, mut visit: impl FnMut(i64, i64)) {
        rectangle(
            self.x - self.radius,
            self.x + self.radius + 1,
            self.z - self.radius,
            self.z + self.radius + 1,
            1,
            1,
            &mut visit,
        );
    }
}

fn rectangle(
    x0: i64,
    x1: i64,
    z0: i64,
    z1: i64,
    dx: i64,
    dz: i64,
    visit: &mut impl FnMut(i64, i64),
) {
    for xi in 0..((x1 - x0) * dx) {
        for zi in 0..((z1 - z0) * dz) {
            visit(x0 + xi * dx, z0 + zi * dz);
        }
    }
}

fn changes(
    old: Option<ChunkArea>,
    new: Option<ChunkArea>,
    mut emit: impl FnMut(AreaChange, i32, i32),
) {
    use AreaChange::{Add, Remove};
    let mut visit = |kind, x, z| emit(kind, x as i32, z as i32);
    let (Some(old), Some(new)) = (old, new) else {
        if let Some(old) = old {
            old.visit(|x, z| visit(Remove, x, z));
        }
        if let Some(new) = new {
            new.visit(|x, z| visit(Add, x, z));
        }
        return;
    };
    let dx = new.x - old.x;
    let dz = new.z - old.z;
    let radius = old.radius;
    if dx.abs().max(dz.abs()) > 2 * radius.max(new.radius) {
        old.visit(|x, z| visit(Remove, x, z));
        new.visit(|x, z| visit(Add, x, z));
        return;
    }
    if new.radius != radius {
        old.visit(|x, z| {
            if !new.contains(x, z) {
                visit(Remove, x, z);
            }
        });
        new.visit(|x, z| {
            if !old.contains(x, z) {
                visit(Add, x, z);
            }
        });
        return;
    }

    let right = if dx < 0 { -1 } else { 1 };
    let up = if dz < 0 { -1 } else { 1 };
    let width = radius * right;
    let height = radius * up;
    if dx != 0 {
        rectangle(
            old.x + width + right,
            new.x + width + right,
            new.z - height,
            old.z + height + up,
            right,
            up,
            &mut |x, z| visit(Add, x, z),
        );
    }
    if dz != 0 {
        rectangle(
            new.x - width,
            new.x + width + right,
            old.z + height + up,
            new.z + height + up,
            right,
            up,
            &mut |x, z| visit(Add, x, z),
        );
    }
    if dx != 0 {
        rectangle(
            old.x - width,
            new.x - width,
            new.z - height,
            old.z + height + up,
            right,
            up,
            &mut |x, z| visit(Remove, x, z),
        );
    }
    if dz != 0 {
        rectangle(
            old.x - width,
            old.x + width + right,
            old.z - height,
            new.z - height,
            right,
            up,
            &mut |x, z| visit(Remove, x, z),
        );
    }
}

pub struct SingleUserAreaMap<T> {
    parameter: T,
    area: Option<ChunkArea>,
}

impl<T> SingleUserAreaMap<T> {
    pub fn new(parameter: T) -> Self {
        Self {
            parameter,
            area: None,
        }
    }

    pub fn area(&self) -> Option<ChunkArea> {
        self.area
    }

    pub fn parameter(&self) -> &T {
        &self.parameter
    }

    pub fn add(&mut self, area: ChunkArea, emit: impl FnMut(&T, AreaChange, i32, i32)) -> bool {
        self.area.is_none() && self.replace(Some(area), emit)
    }

    pub fn update(&mut self, area: ChunkArea, emit: impl FnMut(&T, AreaChange, i32, i32)) -> bool {
        self.area.is_some() && self.replace(Some(area), emit)
    }

    pub fn remove(&mut self, emit: impl FnMut(&T, AreaChange, i32, i32)) -> bool {
        self.area.is_some() && self.replace(None, emit)
    }

    fn replace(
        &mut self,
        new: Option<ChunkArea>,
        mut emit: impl FnMut(&T, AreaChange, i32, i32),
    ) -> bool {
        let old = std::mem::replace(&mut self.area, new);
        changes(old, new, |kind, x, z| emit(&self.parameter, kind, x, z));
        true
    }
}

pub struct PositionCountingAreaMap<T> {
    objects: HashMap<*const T, (Rc<T>, ChunkArea)>,
    positions: HashMap<i64, usize>,
}

impl<T> Default for PositionCountingAreaMap<T> {
    fn default() -> Self {
        Self {
            objects: HashMap::new(),
            positions: HashMap::new(),
        }
    }
}

impl<T> PositionCountingAreaMap<T> {
    pub fn count(&self, key: i64) -> usize {
        self.positions.get(&key).copied().unwrap_or(0)
    }
    pub fn positions(&self) -> impl ExactSizeIterator<Item = i64> + '_ {
        self.positions.keys().copied()
    }
    pub fn objects(&self) -> impl ExactSizeIterator<Item = &Rc<T>> {
        self.objects.values().map(|(object, _)| object)
    }
    pub fn add(&mut self, object: Rc<T>, area: ChunkArea) -> bool {
        if self.objects.contains_key(&Rc::as_ptr(&object)) {
            return false;
        }
        self.add_or_update(object, area);
        true
    }
    pub fn update(&mut self, object: &Rc<T>, area: ChunkArea) -> bool {
        if !self.objects.contains_key(&Rc::as_ptr(object)) {
            return false;
        }
        self.add_or_update(Rc::clone(object), area);
        true
    }
    pub fn add_or_update(&mut self, object: Rc<T>, area: ChunkArea) {
        let old = self
            .objects
            .insert(Rc::as_ptr(&object), (object, area))
            .map(|(_, area)| area);
        self.apply(old, Some(area));
    }
    pub fn remove(&mut self, object: &Rc<T>) -> bool {
        let Some((_, old)) = self.objects.remove(&Rc::as_ptr(object)) else {
            return false;
        };
        self.apply(Some(old), None);
        true
    }
    fn apply(&mut self, old: Option<ChunkArea>, new: Option<ChunkArea>) {
        changes(old, new, |change, x, z| {
            let key = chunk_key(x, z);
            match change {
                AreaChange::Add => *self.positions.entry(key).or_default() += 1,
                AreaChange::Remove => {
                    if let std::collections::hash_map::Entry::Occupied(mut entry) =
                        self.positions.entry(key)
                    {
                        *entry.get_mut() -= 1;
                        if *entry.get() == 0 {
                            entry.remove();
                        }
                    }
                }
            }
        });
    }
}
