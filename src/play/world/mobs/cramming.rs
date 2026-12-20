//! Active mob pairs are already handled in push_groups. Index only
//! additional contacts (players, vehicles and non-ticking neighbors).
use super::*;
use crate::registry::CollisionBox;

#[derive(Default)]
pub(super) struct Contacts {
    bins: HashMap<[i32; 2], Vec<(ChunkPos, i32, CollisionBox)>>,
    radius: f64,
}

fn cell(x: f64) -> i32 {
    (x * 0.5).floor() as i32
}

impl Contacts {
    pub(super) fn insert(&mut self, chunk: ChunkPos, id: i32, body: CollisionBox) {
        let bin = [0, 2].map(|axis| {
            let center = (body.min[axis] + body.max[axis]) * 0.5;
            self.radius = self
                .radius
                .max(center - body.min[axis])
                .max(body.max[axis] - center);
            cell(center)
        });
        self.bins.entry(bin).or_default().push((chunk, id, body));
    }

    pub(super) fn overlaps(
        &self,
        key: ChunkPos,
        bounds: CollisionBox,
        exclude: Option<i32>,
        limit: usize,
    ) -> usize {
        if self.bins.is_empty() {
            return 0;
        }
        // Store each body once. Include wide bodies crossing a seam, and
        // retain the original chunk window for unusually scaled entities.
        let range = |axis: usize| {
            cell(bounds.min[axis] - self.radius)..=cell(bounds.max[axis] + self.radius)
        };
        range(2)
            .flat_map(|z| range(0).map(move |x| [x, z]))
            .filter_map(|bin| self.bins.get(&bin))
            .flatten()
            .filter(|(chunk, id, body)| {
                Some(*id) != exclude && visible(key, *chunk) && bounds.intersects_entity(body)
            })
            .take(limit)
            .count()
    }
}

#[test]
fn wide_contacts_across_negative_seams_count_once_and_stop_at_limit() {
    let mut contacts = Contacts::default();
    let key = ChunkPos::new(-1, -1);
    let probe = CollisionBox {
        min: [-0.3, 0., -0.3],
        max: [0.3, 1., 0.3],
    };
    for id in 0..500 {
        let body = CollisionBox {
            min: [-0.2, 0., -0.2],
            max: [6., 1., 6.],
        };
        contacts.insert(ChunkPos::new(0, 0), id, body);
    }
    contacts.insert(key, 500, probe.translated([0., 1., 0.]));
    assert_eq!(contacts.overlaps(key, probe, None, 24), 24);
    assert_eq!(contacts.overlaps(key, probe, Some(1), 1000), 499);
}
