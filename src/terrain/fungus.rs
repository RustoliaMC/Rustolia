//! HugeFungusFeature. Terrain and live bone meal share the stem, cap and
//! weeping-vine rolls. Only natural fungi have a height cut-off or thick stem.
use crate::random::RandomSource;
type Pos = [i32; 3];

pub(crate) enum Part {
    Air,
    Stem,
    Hat,
    Light,
    Vine,
    Tip(u8),
}

pub(crate) trait Site {
    fn replace(&mut self, pos: Pos, stem: bool) -> bool;
    fn hat(&self, pos: Pos) -> bool;
    fn air(&self, pos: Pos) -> bool;
    fn place(&mut self, pos: Pos, part: Part);
}

pub(crate) fn grow(
    site: &mut impl Site,
    random: &mut impl RandomSource,
    origin @ [x, y, z]: Pos,
    crimson: bool,
    natural_height: Option<i32>,
) -> bool {
    let mut height = 4 + random.next_bounded(10);
    if random.next_bounded(12) == 0 {
        height *= 2;
    }
    if natural_height.is_some_and(|limit| y + height + 1 >= limit) {
        return false;
    }
    let radius = i32::from(natural_height.is_some() && random.next_float() < 0.06);
    site.place(origin, Part::Air);
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            let corner = dx != 0 && dz != 0;
            for dy in 0..height {
                let p = [x + dx, y + dy, z + dz];
                if site.replace(p, true) && (!corner || random.next_float() < 0.1) {
                    site.place(p, Part::Stem);
                }
            }
        }
    }
    let hat = (5 + random.next_bounded(1 + height / 3)).min(height);
    let start = height - hat;
    for dy in start..=height {
        let mut extent = if dy < height - random.next_bounded(3) {
            2
        } else {
            1
        };
        if hat > 8 && dy < start + 4 {
            extent = 3;
        }
        extent += radius;
        for dx in -extent..=extent {
            for dz in -extent..=extent {
                let p = [x + dx, y + dy, z + dz];
                if !site.replace(p, false) {
                    continue;
                }
                let inside = dx.abs() < extent && dz.abs() < extent && dy != height;
                let corner = dx.abs() == extent && dz.abs() == extent;
                if dy < start + 3 {
                    if !inside {
                        if site.hat([p[0], p[1] - 1, p[2]]) {
                            site.place(p, Part::Hat);
                        } else if f64::from(random.next_float()) < 0.15 {
                            site.place(p, Part::Hat);
                            if crimson && random.next_bounded(11) == 0 {
                                hang(site, random, p);
                            }
                        }
                    }
                } else {
                    let (light, cap, vine) = if inside {
                        (0.1, 0.2, 0.1)
                    } else if corner {
                        (0.01, 0.7, 0.083)
                    } else {
                        (0.0005, 0.98, 0.07)
                    };
                    if random.next_float() < light {
                        site.place(p, Part::Light);
                    } else if random.next_float() < cap {
                        site.place(p, Part::Hat);
                        // Warped caps still consume the zero-probability vine roll.
                        if random.next_float() < vine && crimson {
                            hang(site, random, p);
                        }
                    }
                }
            }
        }
    }
    true
}

fn hang(site: &mut impl Site, random: &mut impl RandomSource, [x, y, z]: Pos) {
    if !site.air([x, y - 1, z]) {
        return;
    }
    let mut height = 1 + random.next_bounded(5);
    if random.next_bounded(7) == 0 {
        height *= 2;
    }
    for i in 0..=height {
        let p = [x, y - 1 - i, z];
        if !site.air(p) {
            continue;
        }
        if i == height || !site.air([x, y - 2 - i, z]) {
            site.place(p, Part::Tip(23 + random.next_bounded(3) as u8));
            break;
        }
        site.place(p, Part::Vine);
    }
}
