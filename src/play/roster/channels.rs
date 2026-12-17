use super::*;
use crate::protocol::{Packet, custom};
use std::collections::HashMap;
impl PlayerEntities {
    pub fn set_packet_interceptor(
        &self,
        id: i32,
        enabled: bool,
        handler: impl Fn(bool, Packet) -> Option<Packet> + Send + Sync + 'static,
    ) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        channels.lock().unwrap().interceptor.set(enabled, handler);
        true
    }
}

type ResourcePackPush = ([u8; 16], String, String, bool, Option<Vec<u8>>);

enum Delivery {
    Packet(Packet),
    Virtual(Packet),
    Blocks(BuiltinDimension, Vec<Packet>),
}

#[derive(Default)]
pub(in crate::play) struct Channels {
    brand: Option<String>,
    interceptor: Arc<game::PacketInterceptor>,
    pub(super) compass: Option<[i32; 3]>,
    pub(super) compass_pending: bool,
    pack_status: Option<u8>,
    cookies: HashMap<String, usize>,
    queries: Vec<TagQuery>,
    pending: usize,
    outbox: Vec<Delivery>,
    bytes: usize,
}

impl Channels {
    pub(super) fn enqueue(&mut self, packet: Packet) -> bool {
        let bytes = packet.payload.len();
        self.push(Delivery::Packet(packet), bytes)
    }

    pub(super) fn enqueue_blocks(
        &mut self,
        dimension: BuiltinDimension,
        packets: Vec<Packet>,
    ) -> bool {
        let bytes = packets.iter().map(|packet| packet.payload.len()).sum();
        self.push(Delivery::Blocks(dimension, packets), bytes)
    }

    fn push(&mut self, delivery: Delivery, bytes: usize) -> bool {
        if self.outbox.len() >= 256 || self.bytes + bytes > 4 * 1024 * 1024 {
            return false;
        }
        self.bytes += bytes;
        self.outbox.push(delivery);
        true
    }
}

impl PlayerEntities {
    pub(super) fn channels(&self, id: i32) -> Option<Arc<Mutex<Channels>>> {
        let peers = self.peers.upgrade()?;
        let peers = peers.lock().unwrap();
        let player = peers.get(&id)?;
        (!player.quitting && player.kick.get().is_none()).then(|| player.channels.clone())
    }
    pub fn client_brand(&self, id: i32) -> Option<String> {
        self.channels(id)?.lock().unwrap().brand.clone()
    }
    pub fn send_payload(&self, id: i32, channel: &str, data: &[u8]) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        let Some(packet) = custom::payload(channel, data) else {
            return false;
        };
        channels.lock().unwrap().enqueue(packet)
    }
    /// Queue an encoded Protocol 777 play packet for this login's existing TCP writer.
    pub fn send_virtual_packet(&self, id: i32, mut bytes: &[u8]) -> bool {
        let Ok(packet_id) = crate::protocol::varint(&mut bytes, 5) else {
            return false;
        };
        let Some(registration) = crate::protocol_game::CLIENTBOUND_TEMPLATE.by_id(packet_id as i32)
        else {
            return false;
        };
        if registration.packet_type.is_terminal() || bytes.len() > 1024 * 1024 {
            return false;
        }
        self.channels(id).is_some_and(|channels| {
            channels.lock().unwrap().push(
                Delivery::Virtual(Packet {
                    id: packet_id,
                    payload: bytes.to_vec(),
                }),
                bytes.len(),
            )
        })
    }
    pub fn request_cookie(&self, id: i32, key: &str) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        let Some(key) = crate::commands::stopwatch_id(key) else {
            return false;
        };
        let mut channels = channels.lock().unwrap();
        let Some(packet) = custom::cookie_packet(&key, None) else {
            return false;
        };
        if channels.pending >= 1024 || !channels.enqueue(packet) {
            return false;
        }
        *channels.cookies.entry(key).or_default() += 1;
        channels.pending += 1;
        true
    }
    pub fn store_cookie(&self, id: i32, key: &str, data: &[u8]) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        let Some(key) = crate::commands::stopwatch_id(key) else {
            return false;
        };
        let Some(packet) = custom::cookie_packet(&key, Some(data)) else {
            return false;
        };
        channels.lock().unwrap().enqueue(packet)
    }
}

impl Slot {
    pub(in crate::play) fn packet_interceptor(&self) -> Arc<game::PacketInterceptor> {
        self.channels.lock().unwrap().interceptor.clone()
    }

    pub(in crate::play) fn set_brand(&self, brand: String) {
        self.channels.lock().unwrap().brand = Some(brand)
    }
    pub(in crate::play) fn take_cookie(&self, key: &str) -> bool {
        let mut channels = self.channels.lock().unwrap();
        let Some(count) = channels.cookies.get_mut(key) else {
            return false;
        };
        *count -= 1;
        if *count == 0 {
            channels.cookies.remove(key);
        }
        channels.pending -= 1;
        true
    }
    pub(in crate::play) fn take_channel_packets(&self) -> Vec<(Packet, bool)> {
        let dimension = self.dimension();
        let outbox = {
            let mut channels = self.channels.lock().unwrap();
            channels.bytes = 0;
            channels.compass_pending = false;
            std::mem::take(&mut channels.outbox)
        };
        let mut packets = Vec::new();
        for delivery in outbox {
            match delivery {
                Delivery::Packet(packet) if packet.id != u32::MAX => packets.push((packet, false)),
                Delivery::Virtual(packet) => packets.push((packet, true)),
                Delivery::Blocks(world, batch) if world == dimension => {
                    packets.extend(batch.into_iter().map(|packet| (packet, false)))
                }
                _ => {}
            }
        }
        packets
    }
}

impl PlayerEntities {
    pub fn push_resource_pack(
        &self,
        id: i32,
        uuid: [u8; 16],
        url: &str,
        hash: &str,
        required: bool,
        prompt: Option<Vec<u8>>,
    ) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        let Some(packet) = custom::pack_push(uuid, url, hash, required, prompt.as_deref()) else {
            return false;
        };
        channels.lock().unwrap().enqueue(packet)
    }
    pub fn pop_resource_pack(&self, id: i32, uuid: Option<[u8; 16]>) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        channels.lock().unwrap().enqueue(custom::pack_pop(uuid))
    }
    pub fn resource_pack_bundle(
        &self,
        id: i32,
        pushes: Vec<ResourcePackPush>,
        pops: Vec<[u8; 16]>,
    ) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        let count = pushes.len() + pops.len();
        if count > 4096 {
            return false;
        }
        if count == 0 {
            return true;
        }
        // Build before taking the lock so a bad entry cannot strand the client inside a bundle.
        let mut packets = Vec::with_capacity(count + 2);
        packets.push(Packet {
            id: 0,
            payload: Vec::new(),
        });
        packets.extend(pops.into_iter().map(|id| custom::pack_pop(Some(id))));
        for (uuid, url, hash, required, prompt) in pushes {
            let Some(packet) = custom::pack_push(uuid, &url, &hash, required, prompt.as_deref())
            else {
                return false;
            };
            packets.push(packet);
        }
        packets.push(Packet {
            id: 0,
            payload: Vec::new(),
        });
        let bytes = packets.iter().map(|p| p.payload.len()).sum::<usize>();
        let mut channels = channels.lock().unwrap();
        if channels.outbox.len() >= 256 || channels.bytes + bytes > 4 * 1024 * 1024 {
            return false;
        }
        channels.bytes += bytes;
        channels
            .outbox
            .extend(packets.into_iter().map(Delivery::Packet));
        true
    }

    pub fn resource_pack_status(&self, id: i32) -> Option<u8> {
        self.channels(id)?.lock().unwrap().pack_status
    }
}
impl Slot {
    pub(in crate::play) fn set_pack_status(&self, status: Option<u8>) -> Option<u8> {
        std::mem::replace(&mut self.channels.lock().unwrap().pack_status, status)
    }
}

// The recipient serializes its own player state on the next connection pass.
// Binding the return path to the login avoids an entity-id reuse after logout.
pub(in crate::play) struct TagQuery {
    requester: std::sync::Weak<Mutex<Channels>>,
    pub dimension: crate::level::BuiltinDimension,
    pub transaction: u32,
}
impl TagQuery {
    pub(in crate::play) fn reply(self, packet: Packet) {
        if let Some(requester) = self.requester.upgrade() {
            requester.lock().unwrap().enqueue(packet);
        }
    }
}
impl Slot {
    pub(in crate::play) fn query_player(&self, id: i32, transaction: u32) -> bool {
        let dimension = self.dimension();
        let Some(peer) = self
            .roster
            .peers
            .lock()
            .unwrap()
            .get(&id)
            .filter(|p| p.dimension == dimension && p.pose.is_some() && !p.quitting)
            .map(|p| p.channels.clone())
        else {
            return false;
        };
        let mut target = peer.lock().unwrap();
        if target.queries.len() < 64 {
            target.queries.push(TagQuery {
                requester: Arc::downgrade(&self.channels),
                dimension,
                transaction,
            });
        }
        true
    }
    pub(in crate::play) fn take_queries(&self) -> Vec<TagQuery> {
        std::mem::take(&mut self.channels.lock().unwrap().queries)
    }
}

/// These two packets use trusted component codecs on the plugin side.
/// The plugin cannot choose an arbitrary packet type or raw frame.
impl PlayerEntities {
    pub fn send_server_links(&self, id: i32, encoded: &[u8]) -> bool {
        self.connection_notice(id, 140, encoded)
    }
    pub fn send_report_details(&self, id: i32, encoded: &[u8]) -> bool {
        self.connection_notice(id, 139, encoded)
    }
    pub fn configuration_transfer(&self, id: i32, host: &str, port: u16) -> bool {
        let Some(data) = super::transfer_payload(host, port) else {
            return false;
        };
        self.connection_notice(id, 132, &data)
    }
    pub fn configuration_disconnect(&self, id: i32, component: &[u8]) -> bool {
        self.connection_notice(id, 32, component)
    }
    pub fn configuration_clear_chat(&self, id: i32) -> bool {
        self.connection_notice(id, u32::MAX, &[])
    }
    fn connection_notice(&self, id: i32, kind: u32, data: &[u8]) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        if data.len() > 1048576 {
            return false;
        }
        channels.lock().unwrap().enqueue(Packet {
            id: kind,
            payload: data.to_vec(),
        })
    }
}

impl Slot {
    pub(in crate::play) fn take_configuration_packets(&self) -> Vec<Packet> {
        // Preserve ordering across independent plugin APIs. Unrelated play
        // messages remain queued until this login enters the game.
        let mut channels = self.channels.lock().unwrap();
        let mut ready = Vec::new();
        for delivery in std::mem::take(&mut channels.outbox) {
            let Delivery::Packet(mut packet) = delivery else {
                channels.outbox.push(delivery);
                continue;
            };
            packet.id = match packet.id {
                21 => 0,
                24 => 1,
                32 => 2,
                u32::MAX => 6,
                81 => 8,
                82 => 9,
                122 => 11,
                132 => 12,
                139 => 16,
                140 => 17,
                _ => {
                    channels.outbox.push(Delivery::Packet(packet));
                    continue;
                }
            };
            channels.bytes -= packet.payload.len();
            ready.push(packet);
        }
        ready
    }
}
