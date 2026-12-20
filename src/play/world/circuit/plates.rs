//! Entity contacts are sampled on the owning region. Only an unpressed
//! plate checks for new subjects. While pressed, only its block tick may
//! change strength or release it, even if the contact set changes earlier.
use super::*;
use crate::play::world::farming::dripleaf;
use crate::play::{PlateEntity, PlateEvent};
use crate::redstone::tripwire;
use crate::redstone::{
    Plate,
    rail::{DETECTOR, detector_bounds},
};
use crate::registry::CollisionBox;
use std::collections::BTreeMap;

fn contact_block(state: &BlockState) -> bool {
    if *state.name() == DETECTOR
        || *state.name() == tripwire::WIRE
        || *state.name() == dripleaf::BIG
    {
        return true;
    }
    let name = state.name().as_utf16();
    let suffix = |suffix: &[u8]| {
        name.len() >= suffix.len()
            && name[name.len() - suffix.len()..]
                .iter()
                .copied()
                .eq(suffix.iter().copied().map(u16::from))
    };
    suffix(b"_pressure_plate") || suffix(b"_button")
}

// Scan each palette once on attachment. After that, both individual edits
// and bulk publications maintain the count, including support losses.
pub(super) fn count(data: &ChunkData) -> u32 {
    let mut total = 0;
    for section in data.sections() {
        let Some(palette) = section.block_palette() else {
            continue;
        };
        if palette.iter().any(contact_block) {
            let plates: Vec<_> = palette.iter().map(contact_block).collect();
            for i in 0..4096 {
                total += u32::from(section.block_index(i).is_some_and(|id| plates[id]));
            }
        }
    }
    total
}

impl Queue {
    pub(in crate::play::world) fn plate_change(&mut self, old: &BlockState, new: &BlockState) {
        self.plates = self.plates.saturating_sub(u32::from(contact_block(old)))
            + u32::from(contact_block(new));
    }
}

struct Contact {
    actor: Option<Box<PlateEntity>>,
    living: bool,
    inside: bool,
    touches: bool,
}

type Contacts = BTreeMap<Pos, Vec<Contact>>;

pub(in crate::play::world) struct PlateScan<'a> {
    data: &'a ChunkData,
    only: Option<(Pos, CollisionBox)>,
    listeners: bool,
    contacts: Contacts,
}

fn string_shape(pos: Pos, state: &BlockState) -> CollisionBox {
    tripwire::bounds(
        pos,
        state.property("attached").is_some_and(|a| *a == "true"),
    )
}

fn touch(pos: Pos) -> CollisionBox {
    // BasePressurePlateBlock.TOUCH_AABB = Block.column(14, 0, 4).
    CollisionBox {
        min: [1. / 16., 0., 1. / 16.],
        max: [15. / 16., 0.25, 15. / 16.],
    }
    .translated(pos.map(f64::from))
}

impl PlateScan<'_> {
    pub(in crate::play::world) fn visit_living(
        &mut self,
        kind: &str,
        marker_armor_stand: bool,
        body: CollisionBox,
        actor: impl Fn() -> Option<PlateEntity>,
    ) {
        if !tripwire::ignores_block_triggers(kind, marker_armor_stand) {
            self.visit(body, true, actor);
        }
    }

    // No plugin callbacks or world lookups here. Snapshot the subject only
    // for callbacks or a possible rising edge with a vibration source.
    pub(in crate::play::world) fn visit(
        &mut self,
        body: CollisionBox,
        living: bool,
        actor: impl Fn() -> Option<PlateEntity>,
    ) {
        self.detect(body, living, false, actor);
    }

    pub(in crate::play::world) fn vehicle(
        &mut self,
        body: CollisionBox,
        cart: bool,
        vehicle: impl Fn() -> crate::play::VehicleSnapshot,
    ) {
        self.detect(body, false, cart, || Some(PlateEntity::Vehicle(vehicle())));
    }

    fn detect(
        &mut self,
        body: CollisionBox,
        living: bool,
        cart: bool,
        actor: impl Fn() -> Option<PlateEntity>,
    ) {
        if let Some((pos, bounds)) = self.only {
            if bounds.intersects_entity(&body) {
                self.contacts.entry(pos).or_default().push(Contact {
                    actor: if self.listeners {
                        actor().map(Box::new)
                    } else {
                        None
                    },
                    living,
                    inside: false,
                    touches: true,
                });
            }
            return;
        }
        let key = self.data.pos();
        let min = body.min.map(|v| v.floor() as i32);
        let max = body.max.map(|v| v.floor() as i32);
        let first_x = min[0].max(key.x * 16);
        let last_x = max[0].min(key.x * 16 + 15);
        let first_z = min[2].max(key.z * 16);
        let last_z = max[2].min(key.z * 16 + 15);
        if first_x > last_x || first_z > last_z {
            return;
        }
        let margin = f64::from(1.0e-5f32);
        for y in min[1].max(-64)..=max[1].min(319) {
            for z in first_z..=last_z {
                for x in first_x..=last_x {
                    let Some(block) = self.data.block(x, y, z).filter(|s| contact_block(s)) else {
                        continue;
                    };
                    let pos = [x, y, z];
                    let detector = *block.name() == DETECTOR;
                    if detector && !cart && !self.listeners {
                        continue;
                    }
                    // Entity.checkInsideBlocks uses the deflated body against
                    // the full block. The later press query uses a smaller box
                    // against each original, undeflated entity.
                    let (inside, touches) = if *block.name() == tripwire::WIRE {
                        // A string's entityInside shape shrinks when attached.
                        let shape = string_shape(pos, block);
                        let inside = (0..3).all(|i| {
                            body.min[i] + margin < shape.max[i]
                                && body.max[i] - margin > shape.min[i]
                        });
                        (inside, shape.intersects_entity(&body))
                    } else {
                        let inside = (0..3).all(|i| {
                            let start = f64::from(pos[i]);
                            body.min[i] + margin < start + 1. && body.max[i] - margin > start
                        });
                        let touches = if detector {
                            cart && detector_bounds(pos).intersects_entity(&body)
                        } else {
                            touch(pos).intersects_entity(&body)
                        };
                        (inside, touches)
                    };
                    if inside || touches {
                        let rising = inside
                            && !detector
                            && *block.name() != tripwire::WIRE
                            && !block.property("powered").is_some_and(|v| *v == "true")
                            && block.property("power").is_none_or(|v| *v == "0");
                        self.contacts.entry(pos).or_default().push(Contact {
                            actor: if self.listeners || rising {
                                actor().map(Box::new)
                            } else {
                                None
                            },
                            living,
                            inside,
                            touches,
                        });
                    }
                }
            }
        }
    }
}

fn collect(
    chunks: &Chunks,
    sim: &mobs::Simulation,
    ground: &ground::Ground,
    players: &[crate::mobs::Target],
    key: ChunkPos,
    only: Option<Pos>,
) -> Contacts {
    let data = chunks[&key].chunk.read().unwrap().clone();
    let mut scan = PlateScan {
        data: &data,
        only: only.map(|pos @ [x, y, z]| {
            let bounds = match data.block(x, y, z) {
                Some(s) if *s.name() == tripwire::WIRE => string_shape(pos, s),
                _ => touch(pos),
            };
            (pos, bounds)
        }),
        listeners: sim.plate_events.is_some(),
        contacts: Contacts::new(),
    };
    // Snapshot only subjects from this owner. An entity can stand across
    // the chunk boundary without changing the chunk containing its center.
    let keys: Vec<_> = grid(key)
        .filter(|k| k.x.abs_diff(key.x) <= 1 && k.z.abs_diff(key.z) <= 1 && chunks.contains_key(k))
        .collect();
    for player in players {
        if keys.contains(&chunk(player.pos.map(|n| n.floor() as i32))) {
            scan.visit_living("minecraft:player", false, player.body, || {
                Some(PlateEntity::Player(player.id))
            });
        }
    }
    sim.plate_contacts(&keys, &mut scan);
    ground.plate_contacts(&keys, &mut scan);
    scan.contacts
}

fn permitted(
    sim: &mobs::Simulation,
    chunks: &Chunks,
    pos: Pos,
    subject: &Contact,
    inside: bool,
) -> bool {
    let (Some(callback), Some(entity)) = (&sim.plate_events, subject.actor.as_deref()) else {
        return true;
    };
    let Some(owner) = sim.owner.upgrade() else {
        return false;
    };
    let chunk = chunks[&chunk(pos)].chunk.read().unwrap().clone();
    callback(PlateEvent {
        owner,
        chunk,
        pos,
        entity: entity.clone(),
        inside,
    })
}

fn strength(
    sim: &mobs::Simulation,
    chunks: &Chunks,
    pos: Pos,
    plate: Plate,
    contacts: &[Contact],
    held: bool,
) -> u8 {
    let mut count = 0;
    for contact in contacts {
        if !contact.touches || (plate == Plate::Stone && !contact.living) {
            continue;
        }
        // Only binary plates can short-circuit. Weighted plates ask for
        // every contact, including on scheduled checks while held down.
        if (!held || plate.weighted()) && !permitted(sim, chunks, pos, contact, false) {
            continue;
        }
        count += 1;
        if !plate.weighted() {
            break;
        }
    }
    plate.strength(count)
}

impl Simulation {
    fn plate_signal(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        sim: &mobs::Simulation,
        pos: Pos,
        signal: u8,
        actor: Option<&PlateEntity>,
    ) -> io::Result<()> {
        let pressed = |chunks: &Chunks| {
            let state = self.registry.block_state(self.read(chunks, pos)?)?;
            let Kind::Plate(plate) = kind(&state.name) else {
                return None;
            };
            Some(plate.current(state) != 0)
        };
        let before = pressed(chunks);
        self.apply(chunks, ground, &[Action::Plate(pos, signal)], None)?;
        if let (Some(old), Some(now)) = (before, pressed(chunks))
            && old != now
        {
            let name = if now {
                "minecraft:block_activate"
            } else {
                "minecraft:block_deactivate"
            };
            self.contact_event(chunks, sim, pos, name, actor);
        }
        Ok(())
    }

    pub(super) fn tripwire_tick(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        sim: &mobs::Simulation,
        pos: Pos,
    ) -> io::Result<()> {
        // A held wire polls the measured shape, without firing a second
        // PHYSICAL interaction for any of the remaining entities.
        let contacts = collect(
            chunks,
            sim,
            ground,
            &sim.players.mob_targets(),
            chunk(pos),
            Some(pos),
        );
        self.apply(
            chunks,
            ground,
            &[Action::Tripwire(pos, contacts.contains_key(&pos))],
            None,
        )?;
        Ok(())
    }

    pub(super) fn plate_tick(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        sim: &mobs::Simulation,
        pos: Pos,
        plate: Plate,
    ) -> io::Result<()> {
        let scan = collect(
            chunks,
            sim,
            ground,
            &sim.players.mob_targets(),
            chunk(pos),
            Some(pos),
        );
        let contacts = scan.get(&pos).map_or(&[][..], Vec::as_slice);
        let signal = strength(sim, chunks, pos, plate, contacts, true);
        self.plate_signal(chunks, ground, sim, pos, signal, None)
    }

    pub(in crate::play::world) fn pressure_plates(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        let mut keys = Vec::new();
        for &key in chunks.entity_ticking_keys().iter() {
            let Some(loaded) = chunks.get(&key) else {
                continue;
            };
            if loaded.circuit.plates != 0
                && loaded.editable
                && self.allows_chunk(loaded)
                && loaded.writing.strong_count() == 0
                && live.owns(key)
                && live
                    .tick_readiness(key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                keys.push(key);
            }
        }
        if keys.is_empty() {
            return Ok(());
        }
        keys.sort_unstable_by_key(|k| (k.x, k.z));
        let players = sim.players.mob_targets();
        for key in keys {
            for (pos, contacts) in collect(chunks, sim, ground, &players, key, None) {
                for subject in contacts.iter().filter(|c| c.inside) {
                    let Some(id) = self.read(chunks, pos) else {
                        break;
                    };
                    let Some(state) = self.registry.block_state(id) else {
                        break;
                    };
                    if let Kind::Button(delay) = kind(&state.name) {
                        // EntityInsideBlockEvent is for the entering actor.
                        // EntityInteractEvent is for the first arrow in the
                        // outline, even if a different actor entered first.
                        if permitted(sim, chunks, pos, subject, true)
                            && delay == 30
                            && !crate::redstone::powered(state)
                            && let Some(arrow) = sim.button_arrow(chunks, pos, id)
                        {
                            let actor = PlateEntity::Arrow(Box::new(arrow));
                            if sim.plate_events.as_ref().is_none_or(|listener| {
                                let chunk = chunks[&key].chunk.read().unwrap().clone();
                                sim.owner.upgrade().is_some_and(|owner| {
                                    listener(PlateEvent {
                                        owner,
                                        chunk,
                                        pos,
                                        entity: actor.clone(),
                                        inside: false,
                                    })
                                })
                            }) {
                                self.apply_contact(
                                    chunks,
                                    ground,
                                    &[Action::Use(pos)],
                                    None,
                                    Some((sim, &actor)),
                                )?;
                            }
                        }
                        if sim.plate_events.is_none() {
                            break;
                        }
                        continue;
                    }
                    if state.name == dripleaf::BIG {
                        if permitted(sim, chunks, pos, subject, true)
                            && state.pairs().any(|(name, v)| name == "tilt" && v == "none")
                            && self.supply_at(chunks, pos) == Some(false)
                            && let Some(actor) = subject.actor.as_deref()
                            && let Some(source) = dripleaf::subject(sim, live, pos, actor)
                            && permitted(sim, chunks, pos, subject, false)
                        {
                            dripleaf::press(chunks, ground, sim, self, pos, Some(source), false)?;
                        }
                        continue;
                    }
                    if state.name == tripwire::WIRE {
                        // On first contact Java passes only the entering entity.
                        // A release also schedules a single tick of dead time.
                        if permitted(sim, chunks, pos, subject, true)
                            && !crate::redstone::powered(state)
                            && !chunks[&key].has_scheduled_tick(pos, tripwire::WIRE)?
                            && (!tripwire::attached(state)
                                || permitted(sim, chunks, pos, subject, false))
                        {
                            self.apply(chunks, ground, &[Action::Tripwire(pos, true)], None)?;
                        }
                        if sim.plate_events.is_none() {
                            break;
                        }
                        continue;
                    }
                    if state.name == DETECTOR {
                        // EntityInsideBlockEvent runs for every entering entity.
                        // Only a permitted entry makes the rail query the cart
                        // box. It never fires a second PHYSICAL event.
                        if permitted(sim, chunks, pos, subject, true)
                            && !crate::redstone::powered(state)
                        {
                            let occupied = contacts.iter().any(|actor| actor.touches);
                            self.apply(chunks, ground, &[Action::Detector(pos, occupied)], None)?;
                        }
                        if sim.plate_events.is_none() {
                            break;
                        }
                        continue;
                    }
                    let Kind::Plate(plate) = kind(&state.name) else {
                        break;
                    };
                    if plate.current(state) > 0 && sim.plate_events.is_none() {
                        break;
                    }
                    if !permitted(sim, chunks, pos, subject, true) || plate.current(state) > 0 {
                        continue;
                    }
                    let signal = strength(sim, chunks, pos, plate, &contacts, false);
                    if signal > 0 {
                        self.plate_signal(
                            chunks,
                            ground,
                            sim,
                            pos,
                            signal,
                            subject.actor.as_deref(),
                        )?;
                    } else if sim.plate_events.is_none() {
                        break;
                    }
                }
            }
        }
        Ok(())
    }
}

#[test]
fn tripwire_ignores_trap_avoiding_contacts_on_entry_and_poll() {
    let pos @ [x, y, z] = [40, 64, 40];
    let mut data = crate::storage::flat_chunk(chunk(pos));
    let wire = BlockState::new(tripwire::WIRE).with_property("attached", "true");
    let shape = string_shape(pos, &wire);
    data.set_block(x, y, z, wire).unwrap();
    let body = CollisionBox::standing([40.5, 64., 40.5]);
    for only in [None, Some((pos, shape))] {
        for (kind, marker, activates) in [
            ("minecraft:bat", false, false),
            ("minecraft:armor_stand", true, false),
            ("minecraft:marker", false, false),
            ("minecraft:item_display", false, false),
            ("minecraft:armor_stand", false, true),
            ("minecraft:zombie", false, true),
            ("minecraft:player", false, true),
        ] {
            let mut scan = PlateScan {
                data: &data,
                only,
                listeners: false,
                contacts: Contacts::new(),
            };
            scan.visit_living(kind, marker, body, || None);
            let activates_wire = scan.contacts.get(&pos).is_some_and(|contacts| {
                contacts.iter().any(|contact| {
                    if only.is_some() {
                        contact.touches
                    } else {
                        contact.inside
                    }
                })
            });
            assert_eq!(activates_wire, activates, "{kind} (marker={marker})");
        }
    }
}
