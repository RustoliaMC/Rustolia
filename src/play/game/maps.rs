//! Paper's carried map subscriptions. Connections share projected player
//! markers, retaining their own pixel snapshot and packet intervals.
mod banners;
mod carriers;
use super::{Item, OVERWORLD, Player, Pose, Session};
use crate::maps::{MapData, PluginMapCursor, PluginMapRender};
use crate::protocol::{invalid, put_varint};
use crate::registry::RegistrySnapshot;
pub(in crate::play) use carriers::Carriers;
use carriers::{Carrier, Membership};
use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

const MAP_ITEM_DATA: u32 = 52;
const SIZE: usize = 128;

#[derive(Default)]
pub(super) struct Viewer {
    maps: BTreeMap<i32, Holder>,
    checked: Option<i64>,
    frame_tick: Option<i64>,
}

#[derive(Default)]
struct Holder {
    carried: bool,
    framed: bool,
    settings: crate::config::MapSettings,
    frames: Vec<Marker>,
    target: Option<(&'static str, i32, i32)>,
    banners: banners::Icons,
    last_pixels: i64,
    dimension: Option<crate::level::BuiltinDimension>,
    game_time: i64,
    pixels: Option<Arc<MapData>>,
    membership: Option<Membership>,
    markers: Vec<Marker>,
    dirty_marker: bool,
    last_marker: i64,
    plugin_cursors: Vec<PluginMapCursor>,
    suppress_native: bool,
}

impl Viewer {
    fn subscribe(&mut self, inventory: &[Option<Item>], cursor: Option<&Item>) {
        for holder in self.maps.values_mut() {
            holder.carried = false;
        }
        for item in inventory.iter().flatten() {
            if let Some(id) = item.map_id() {
                let holder = self.maps.entry(id).or_default();
                holder.carried = true;
                holder.target = holder.target.or_else(|| item.map_target());
            }
        }
        // A cursor stack alone can keep a subscription but cannot start it.
        let cursor = cursor.and_then(Item::map_id);
        self.maps.retain(|&id, holder| {
            holder.carried || holder.framed || (holder.pixels.is_some() && cursor == Some(id))
        });
    }

    pub(super) fn sync<'a>(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
        tick: i64,
        framed: impl Iterator<Item = &'a crate::play::world::Frame>,
    ) -> io::Result<()> {
        let Some(store) = &session.world.maps else {
            return Ok(());
        };
        // Use the same player tick as painting, including turns before a
        // first map is acquired, so the initial image includes that pass.
        if self.checked == Some(tick) {
            return Ok(());
        }
        self.checked = Some(tick);
        // Track every displayed map only once, even when it is in both
        // hands, multiple frames and the cursor at the same time.
        for holder in self.maps.values_mut() {
            holder.framed = false;
        }
        // ServerEntity registers a viewer immediately. Only the periodic
        // tickFrame updates the map's persistent frame and static decorations.
        let refresh = session
            .world
            .map_settings
            .pixel_interval
            .is_some_and(|period| {
                self.frame_tick
                    .is_none_or(|last| tick.wrapping_sub(last) >= i64::from(period))
            });
        for frame in framed {
            let Some(item) = frame.item.as_ref() else {
                continue;
            };
            let Some(id) = item.map_id() else { continue };
            let holder = self.maps.entry(id).or_default();
            holder.framed = true;
            if refresh {
                self.frame_tick = Some(tick);
                if let Some(_loaded) = store.get(id)? {
                    session
                        .world
                        .tick_map_frame(frame, id, holder.target.is_some());
                    holder.target = holder.target.or_else(|| item.map_target());
                }
            }
        }
        self.subscribe(&player.inventory, player.menus.cursor());
        if self.maps.is_empty() {
            return Ok(());
        }
        let carrier = Carrier::new(session, player);
        let game_time = session.level_time.game_time();
        for (&id, holder) in &mut self.maps {
            let Some(map) = store.get(id)? else {
                holder.membership = None;
                continue;
            };
            holder.dimension = Some(session.world.dimension());
            holder.game_time = game_time;
            holder.settings = session.world.map_settings;
            if holder
                .banners
                .sync(&map, store.banner_markers(id), session.registry)?
            {
                holder.dirty_marker = true;
            }
            holder.frames.clear();
            holder.frames.extend(
                store
                    .frame_markers(id)
                    .iter()
                    .filter_map(|frame| frame_marker(&map, *frame, game_time)),
            );
            let rendered = if store.has_plugin_renderer(id) && let Some(render) = session.map_render {
                let render = Arc::clone(render);
                let dimension = session.world.dimension();
                let viewer = session.slot.id;
                let source = map.clone();
                session.slot.on_owner(&session.world.live, move || render(dimension, viewer, id, &source))?
            } else {
                None
            };
            if let Some(packet) = holder.update(id, map, &carrier, tick, session.registry, rendered)? {
                session.conn.send(MAP_ITEM_DATA, &packet)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Marker {
    kind: &'static str,
    x: i8,
    y: i8,
    rot: u8,
}

fn coordinate(delta: f32) -> i8 {
    if delta <= -63. {
        -128
    } else if delta >= 63. {
        127
    } else {
        (f64::from(delta * 2.) + 0.5) as i8
    }
}

fn rotation(map: &MapData, yaw: f64, game_time: i64) -> u8 {
    if map.dimension == "minecraft:the_nether" {
        let t = (game_time / 10) as i32;
        let phase = t
            .wrapping_mul(t)
            .wrapping_mul(34187121)
            .wrapping_add(t.wrapping_mul(121));
        return ((phase >> 15) & 15) as u8;
    }
    let adjusted = if yaw < 0. { yaw - 8. } else { yaw + 8. };
    ((adjusted * 16. / 360.) as i32 & 15) as u8
}

fn frame_marker(map: &MapData, frame: crate::maps::MapFrame, game_time: i64) -> Option<Marker> {
    fixed_marker(
        map,
        ("minecraft:frame", frame.pos[0], frame.pos[2]),
        f64::from(frame.rotation),
        game_time,
    )
}

fn fixed_marker(
    map: &MapData,
    (kind, x, z): (&'static str, i32, i32),
    yaw: f64,
    game_time: i64,
) -> Option<Marker> {
    let scale = (1 << map.scale) as f32;
    let dx = (f64::from(x) - f64::from(map.x)) as f32 / scale;
    let dz = (f64::from(z) - f64::from(map.z)) as f32 / scale;
    if !map.unlimited && dx.abs().max(dz.abs()) > 63. {
        return None;
    }
    Some(Marker {
        kind,
        x: coordinate(dx),
        y: coordinate(dz),
        rot: rotation(map, yaw, game_time),
    })
}

#[cfg(test)]
fn marker(map: &MapData, pose: Pose) -> Option<Marker> {
    player_marker(map, pose, OVERWORLD, 0)
}

fn player_marker(map: &MapData, pose: Pose, dimension: &str, game_time: i64) -> Option<Marker> {
    if map.dimension != dimension || !map.tracking {
        return None;
    }
    // MapItemSavedData casts each difference to float before scaling,
    // and truncates toward zero after adding 0.5 even on negative axes.
    let scale = (1 << map.scale) as f32;
    let dx = (pose.pos[0] - f64::from(map.x)) as f32 / scale;
    let dz = (pose.pos[2] - f64::from(map.z)) as f32 / scale;
    let distance = dx.abs().max(dz.abs());
    let kind = if distance <= 63. {
        "minecraft:player"
    } else if distance < 320. {
        "minecraft:player_off_map"
    } else if map.unlimited {
        "minecraft:player_off_limits"
    } else {
        return None;
    };
    Some(Marker {
        kind,
        x: coordinate(dx),
        y: coordinate(dz),
        rot: rotation(map, f64::from(pose.rotation[0]), game_time),
    })
}

#[derive(Debug, Eq, PartialEq)]
struct Patch {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

impl Patch {
    fn changed(old: Option<&Arc<MapData>>, new: &Arc<MapData>) -> Option<Self> {
        let Some(old) = old else {
            return Some(Self {
                x: 0,
                y: 0,
                width: SIZE,
                height: SIZE,
            });
        };
        if Arc::ptr_eq(old, new) {
            return None;
        }
        let (mut x, mut y, mut right, mut bottom) = (SIZE, SIZE, 0, 0);
        for (index, (before, after)) in old.colors.iter().zip(&new.colors).enumerate() {
            if before != after {
                x = x.min(index % SIZE);
                y = y.min(index / SIZE);
                right = right.max(index % SIZE + 1);
                bottom = index / SIZE + 1;
            }
        }
        (x < SIZE).then(|| Self {
            x,
            y,
            width: right - x,
            height: bottom - y,
        })
    }

    fn write(self, bytes: &mut Vec<u8>, colors: &[u8]) {
        bytes.extend([
            self.width as u8,
            self.height as u8,
            self.x as u8,
            self.y as u8,
        ]);
        put_varint(bytes, self.width * self.height);
        for row in self.y..self.y + self.height {
            let start = row * SIZE + self.x;
            bytes.extend_from_slice(&colors[start..start + self.width]);
        }
    }
}

impl Holder {
    fn update(
        &mut self,
        id: i32,
        map: Arc<MapData>,
        carrier: &Carrier<'_>,
        tick: i64,
        registry: &RegistrySnapshot,
        rendered: Option<PluginMapRender>,
    ) -> io::Result<Option<Vec<u8>>> {
        self.observe(id, &map, carrier);
        let (map, cursors, suppress_native) = match rendered {
            Some(rendered) if rendered.colors.len() == SIZE * SIZE => {
                let mut pixels = map;
                if pixels.colors != rendered.colors {
                    Arc::make_mut(&mut pixels).colors = rendered.colors;
                }
                (pixels, rendered.cursors, !rendered.include_native)
            }
            _ => (map, Vec::new(), false),
        };
        if self.plugin_cursors != cursors || self.suppress_native != suppress_native {
            self.plugin_cursors = cursors;
            self.suppress_native = suppress_native;
            self.dirty_marker = true;
        }
        let metadata_changed = self.pixels.as_ref()
            .is_some_and(|previous| previous.scale != map.scale || previous.locked != map.locked);
        // Paper MapItemSavedData.HoldingPlayer uses independent intervals
        // for pixels and decorations. Inventory access takes precedence.
        let frame_only = self.framed && !self.carried;
        let due = |last: i64, interval: Option<i32>| {
            interval.is_some_and(|period| tick.wrapping_sub(last) >= i64::from(period))
        };
        let marker_interval = if frame_only {
            self.settings.decoration_interval
        } else {
            Some(5)
        };
        let decorations =
            self.pixels.is_none() || (self.dirty_marker && due(self.last_marker, marker_interval));
        let mut patch = None;
        if self.pixels.is_none()
            || !frame_only
            || metadata_changed
            || due(self.last_pixels, self.settings.pixel_interval)
        {
            patch = Patch::changed(self.pixels.as_ref(), &map);
            self.pixels = Some(map.clone());
            if patch.is_some() {
                self.last_pixels = tick;
            }
        }
        if patch.is_none() && !decorations && !metadata_changed {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        put_varint(&mut bytes, id as u32 as usize);
        bytes.extend([map.scale, map.locked as u8, decorations as u8]);
        if decorations {
            self.last_marker = tick;
            self.dirty_marker = false;
            let custom = self.plugin_cursors.iter().filter_map(|cursor| {
                let kind = registry.id("minecraft:map_decoration_type", &cursor.kind)?;
                Some((kind, cursor))
            }).collect::<Vec<_>>();
            let native_count = if self.suppress_native { 0 } else { self.markers.len() + self.banners.count };
            put_varint(&mut bytes, native_count + custom.len());
            if !self.suppress_native {
                bytes.extend_from_slice(&self.banners.restored);
                for icon in &self.markers {
                    let kind = registry
                        .id("minecraft:map_decoration_type", icon.kind)
                        .ok_or_else(|| invalid("unknown map decoration type"))?;
                    put_varint(&mut bytes, kind as usize);
                    bytes.extend([icon.x as u8, icon.y as u8, icon.rot, 0]); // no caption
                }
                bytes.extend_from_slice(&self.banners.placed);
            }
            for (kind, cursor) in custom {
                put_varint(&mut bytes, kind as usize);
                bytes.extend([cursor.x as u8, cursor.y as u8, cursor.rotation]);
                let caption = cursor.caption.as_ref().and_then(|json| {
                    let json = serde_json::from_str(json).ok()?;
                    let component = crate::chat::ComponentSerialization::from_json(&json).ok()?;
                    let tag = crate::chat::ComponentSerialization::to_nbt(&component).ok()?;
                    crate::nbt::write_network(&tag).ok()
                });
                bytes.push(u8::from(caption.is_some()));
                if let Some(caption) = caption {
                    bytes.extend(caption);
                }
            }
        }
        if let Some(patch) = patch {
            patch.write(&mut bytes, &map.colors);
        } else {
            bytes.push(0);
        }
        Ok(Some(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_map() -> MapData {
        MapData {
            x: 0,
            z: 0,
            scale: 0,
            locked: false,
            colors: vec![0; SIZE * SIZE],
            tracking: true,
            unlimited: false,
            dimension: OVERWORLD.into(),
        }
    }

    fn peer(carriers: &Arc<Carriers>, owner: i32, x: f64) -> Carrier<'_> {
        Carrier {
            carriers,
            owner,
            pose: Pose {
                pos: [x, 64., 0.],
                rotation: [0.; 2],
                grounded: true,
            },
            joined: true,
            hidden: false,
        }
    }

    #[test]
    fn shared_map_filters_unconfirmed_and_hidden_peers_and_retires_markers() -> io::Result<()> {
        let carriers = Arc::new(Carriers::default());
        let a = peer(&carriers, 7, 1.);
        let mut b = peer(&carriers, 2, 3.);
        let pixels = Arc::new(empty_map());
        let first = marker(&pixels, a.pose).unwrap();
        let second = marker(&pixels, b.pose).unwrap();
        let mut stack = Item::new("filled_map", 1)?;
        stack.set_map_id(42)?;
        let mut alice = Viewer::default();
        let mut bob = Viewer::default();
        let inventory = [Some(stack.clone())];
        alice.subscribe(&inventory, None);
        bob.subscribe(&inventory, None);
        let left = alice.maps.get_mut(&42).unwrap();
        left.observe(42, &pixels, &a);
        let right = bob.maps.get_mut(&42).unwrap();
        right.pixels = Some(pixels.clone());
        b.joined = false;
        right.observe(42, &pixels, &b);
        left.observe(42, &pixels, &a);
        assert_eq!(right.markers, [second]);
        assert_eq!(left.markers, [first]);
        b.joined = true;
        b.hidden = true;
        right.observe(42, &pixels, &b);
        left.observe(42, &pixels, &a);
        assert_eq!(right.markers, [first, second]);
        assert_eq!(left.markers, [first]);
        b.hidden = false;
        right.observe(42, &pixels, &b);
        left.observe(42, &pixels, &a);
        assert_eq!(left.markers, [first, second]);
        bob.subscribe(&[], Some(&stack));
        let right = bob.maps.get_mut(&42).unwrap();
        right.observe(42, &pixels, &b);
        left.observe(42, &pixels, &a);
        assert_eq!(right.markers, [first]);
        assert_eq!(left.markers, [first]);
        bob.subscribe(&inventory, None);
        bob.maps.get_mut(&42).unwrap().observe(42, &pixels, &b);
        left.observe(42, &pixels, &a);
        assert_eq!(left.markers, [first, second]);
        stack.set_map_id(43)?;
        bob.subscribe(&[Some(stack)], None);
        bob.maps.get_mut(&43).unwrap().observe(43, &pixels, &b);
        left.observe(42, &pixels, &a);
        assert_eq!(left.markers, [first]);
        assert_eq!(bob.maps[&43].markers, [second]);
        Ok(())
    }

    #[test]
    fn contextual_map_pixels_do_not_modify_saved_terrain() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let carriers = Arc::new(Carriers::default());
        let map = Arc::new(empty_map());
        let mut colors = map.colors.clone();
        colors[7] = 42;
        let mut holder = Holder { carried: true, ..Default::default() };
        let rendered = PluginMapRender {
            colors,
            cursors: vec![PluginMapCursor {
                kind: "minecraft:player".into(),
                x: 1,
                y: -2,
                rotation: 4,
                caption: Some(r#"{"text":"home"}"#.into()),
            }],
            include_native: false,
        };
        let viewer = peer(&carriers, 7, 1.);
        let packet = holder.update(42, map.clone(), &viewer, 0, &registry, Some(rendered))?.unwrap();
        assert!(holder.suppress_native);
        assert_eq!(holder.plugin_cursors.len(), 1);
        assert_eq!(holder.pixels.as_ref().unwrap().colors[7], 42);
        assert_eq!(packet[packet.len() - SIZE * SIZE + 7], 42);
        assert_eq!(map.colors[7], 0);
        assert!(holder.update(42, map.clone(), &viewer, 5, &registry, None)?.is_some());
        assert!(!holder.suppress_native);
        assert!(holder.plugin_cursors.is_empty());
        assert!(Arc::ptr_eq(holder.pixels.as_ref().unwrap(), &map));
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn shared_map_sends_ordered_markers_then_disconnect_removal_at_interval() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let carriers = Arc::new(Carriers::default());
        let pixels = Arc::new(empty_map());
        let mut stack = Item::new("filled_map", 1)?;
        stack.set_map_id(42)?;
        let mut alice = Viewer::default();
        let mut bob = Viewer::default();
        let inventory = [Some(stack)];
        alice.subscribe(&inventory, None);
        bob.subscribe(&inventory, None);
        let packet = |v: &mut Viewer, owner, x, tick| {
            v.maps.get_mut(&42).unwrap().update(
                42,
                pixels.clone(),
                &peer(&carriers, owner, x),
                tick,
                &registry,
                None,
            )
        };
        assert!(packet(&mut alice, 7, 1., 0)?.is_some());
        let initial = packet(&mut bob, 2, 3., 0)?.unwrap();
        let both = [42, 0, 0, 1, 2, 0, 2, 0, 0, 0, 0, 6, 0, 0, 0];
        assert_eq!(&initial[..both.len()], &both);
        assert!(packet(&mut alice, 7, 1., 4)?.is_none());
        let shared = packet(&mut alice, 7, 1., 5)?.unwrap();
        assert_eq!(shared, [&both[..], &[0]].concat());
        drop(bob);
        assert!(packet(&mut alice, 7, 1., 6)?.is_none());
        let alone = packet(&mut alice, 7, 1., 10)?.unwrap();
        assert_eq!(alone, [42, 0, 0, 1, 1, 0, 2, 0, 0, 0, 0]);
        Ok(())
    }

    #[test]
    fn duplicate_map_stacks_and_cursor_keep_one_subscription() -> io::Result<()> {
        let mut stack = Item::new("filled_map", 1)?;
        stack.set_map_id(42)?;
        let mut viewer = Viewer::default();
        viewer.subscribe(&[], Some(&stack));
        assert!(viewer.maps.is_empty());
        viewer.subscribe(&[Some(stack.clone()), Some(stack.clone())], None);
        assert_eq!(viewer.maps.len(), 1);
        let holder = viewer.maps.get_mut(&42).unwrap();
        assert!(holder.carried);
        let pixels = Arc::new(empty_map());
        holder.pixels = Some(pixels.clone());
        viewer.subscribe(&[], Some(&stack));
        assert!(!viewer.maps[&42].carried);
        viewer.subscribe(&[Some(stack)], None);
        assert!(Arc::ptr_eq(
            viewer.maps[&42].pixels.as_ref().unwrap(),
            &pixels
        ));
        viewer.subscribe(&[], None);
        assert!(viewer.maps.is_empty());
        Ok(())
    }

    #[test]
    fn map_edges_clamp_before_the_off_map_and_off_limits_thresholds() {
        let mut map = empty_map();
        let mut pose = Pose {
            pos: [-63., 70., 63.],
            rotation: [-90., 0.],
            grounded: true,
        };
        assert_eq!(
            marker(&map, pose),
            Some(Marker {
                kind: "minecraft:player",
                x: -128,
                y: 127,
                rot: 12,
            })
        );
        pose.pos[0] = 63.25;
        assert_eq!(marker(&map, pose).unwrap().kind, "minecraft:player_off_map");
        pose.pos[0] = -320.;
        assert!(marker(&map, pose).is_none());
        map.unlimited = true;
        assert_eq!(
            marker(&map, pose).unwrap().kind,
            "minecraft:player_off_limits"
        );
        map.tracking = false;
        assert!(marker(&map, pose).is_none());
    }

    #[derive(serde::Deserialize)]
    struct Row {
        tick: i64,
        id: i32,
        x: i32,
        z: i32,
        scale: u8,
        locked: bool,
        tracking: bool,
        unlimited: bool,
        pose: [f64; 3],
        updates: Vec<(usize, u8)>,
        packet: i32,
        wire: Vec<u8>,
    }

    #[test]
    #[ignore = "requires JDK 25, assembled Canvas and the vanilla registry snapshot"]
    fn carried_map_pixels_markers_and_intervals_match_canvas() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let temp = tempfile::tempdir()?;
        let output = std::process::Command::new(if cfg!(windows) {
            "gradlew.bat"
        } else {
            "./gradlew"
        })
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/crafting/maps.gradle",
            ":canvas-server:rustoliaMapTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", temp.path().display()))
        .output()?;
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );

        let mut holders = BTreeMap::<i32, Holder>::new();
        let carriers = Arc::new(Carriers::default());
        let mut counts = [0; 2];
        for line in std::fs::read_to_string(temp.path().join("packets.jsonl"))?.lines() {
            let row: Row = serde_json::from_str(line)?;
            let holder = holders.entry(row.id).or_default();
            holder.carried = true;
            let mut map = holder.pixels.clone().unwrap_or_else(|| {
                Arc::new(MapData {
                    x: row.x,
                    z: row.z,
                    scale: row.scale,
                    locked: row.locked,
                    tracking: row.tracking,
                    unlimited: row.unlimited,
                    ..empty_map()
                })
            });
            for (index, color) in row.updates {
                Arc::make_mut(&mut map).colors[index] = color;
            }
            let [x, z, yaw] = row.pose;
            let pose = Pose {
                pos: [x, 64., z],
                rotation: [yaw as f32, 0.],
                grounded: true,
            };
            let carrier = Carrier {
                carriers: &carriers,
                owner: 1,
                pose,
                joined: true,
                hidden: false,
            };
            let packet = holder.update(row.id, map, &carrier, row.tick, &registry, None)?;
            counts[usize::from(packet.is_some())] += 1;
            assert_eq!(
                packet.as_ref().map_or(-1, |_| MAP_ITEM_DATA as i32),
                row.packet,
                "map {} tick {}",
                row.id,
                row.tick
            );
            let body = packet.unwrap_or_default();
            assert_eq!(
                body.len(),
                row.wire.len(),
                "map {} tick {}",
                row.id,
                row.tick
            );
            if let Some(i) = body.iter().zip(&row.wire).position(|(a, b)| a != b) {
                panic!(
                    "map {} tick {} byte {i}: Rust {} Canvas {}",
                    row.id, row.tick, body[i], row.wire[i]
                );
            }
        }
        assert_eq!(holders.len(), 2);
        assert_eq!(counts, [30, 12]); // no update, then emitted packet
        Ok(())
    }
}
