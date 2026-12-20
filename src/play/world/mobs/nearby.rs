//! Secondary indices into one immutable tick. Narrow-phase tests and tie
//! breaks belong to the goal, not the iteration order of the bins.
use super::*;

pub(super) struct Cells<T>(HashMap<[i32; 2], Vec<T>>);

impl<T> Default for Cells<T> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

fn cell(v: f64) -> i32 {
    (v.floor() as i32) >> 3
}

impl<T> Cells<T> {
    pub(super) fn insert(&mut self, [x, _, z]: [f64; 3], value: T) {
        self.0.entry([cell(x), cell(z)]).or_default().push(value);
    }

    pub(super) fn around(&self, [x, _, z]: [f64; 3], radius: f64) -> impl Iterator<Item = &T> {
        (cell(z - radius)..=cell(z + radius))
            .flat_map(move |cz| {
                (cell(x - radius)..=cell(x + radius)).filter_map(move |cx| self.0.get(&[cx, cz]))
            })
            .flatten()
    }
}
