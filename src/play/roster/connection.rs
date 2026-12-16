use super::*;
use crate::protocol::{ClientInformation, put_string, put_varint};
use crate::status::Handshake;

/// Snapshot scoped to one login. The virtual host is never resolved by the
/// server. Admission and moderation use the actual socket address.
#[derive(Clone, Debug)]
pub struct ConnectionInfo {
    pub remote: std::net::SocketAddr,
    pub host: String,
    pub port: u16,
    pub protocol: i32,
    pub transferred: bool,
    pub latency: i32,
    pub locale: String,
    pub view_distance: i32,
    pub chat_visibility: u32,
    pub chat_colors: bool,
    pub skin_parts: u8,
    pub main_hand: u32,
    pub text_filtering: bool,
    pub allow_listing: bool,
    pub particles: u32,
}

impl From<Handshake> for ConnectionInfo {
    fn from(info: Handshake) -> Self {
        Self {
            remote: info.remote,
            host: info.host,
            port: info.port,
            protocol: info.protocol,
            transferred: info.transferred,
            latency: 0,
            locale: "en_us".to_owned(),
            view_distance: 2,
            chat_visibility: 0,
            chat_colors: true,
            skin_parts: 0,
            main_hand: 1,
            text_filtering: false,
            allow_listing: false,
            particles: 0,
        }
    }
}

impl Slot {
    pub(in crate::play) fn update_client_options(&self, options: &ClientInformation) {
        self.set_client_view_distance(options.view_distance);
        let mut peers = self.roster.peers.lock().unwrap();
        let Some(peer) = peers.get_mut(&self.id) else {
            return;
        };
        peer.chat_visibility = ChatVisibility::by_id(options.chat_visibility);
        peer.allow_listing = options.allow_listing;
        if let Some(info) = peer.connection.as_mut() {
            let state = Arc::make_mut(info);
            state.locale.clone_from(&options.language);
            state.view_distance = options.view_distance.into();
            state.chat_visibility = options.chat_visibility;
            state.chat_colors = options.chat_colors;
            state.skin_parts = options.skin_parts;
            state.main_hand = options.main_hand;
            state.text_filtering = options.filter_text;
            state.allow_listing = options.allow_listing;
            state.particles = options.particles;
        }
    }
}

pub(in crate::play) fn transfer_payload(host: &str, port: u16) -> Option<Arc<[u8]>> {
    if host.encode_utf16().count() > 32767 || port == 0 {
        return None;
    }
    let mut data = Vec::with_capacity(host.len() + 6);
    put_string(&mut data, host);
    put_varint(&mut data, port as usize);
    Some(data.into())
}

impl PlayerEntities {
    pub fn connection_info(&self, id: i32) -> Option<ConnectionInfo> {
        self.peers
            .upgrade()?
            .lock()
            .unwrap()
            .get(&id)?
            .connection
            .as_deref()
            .cloned()
    }

    pub fn ping(&self, id: i32) -> Option<i32> {
        let peers = self.peers.upgrade()?;
        let peers = peers.lock().ok()?;
        let peer = self.peer(&peers, id)?;
        Some(peer.connection.as_ref()?.latency)
    }

    pub fn transfer_server(&self, id: i32, host: &str, port: u16) -> bool {
        let Some(payload) = transfer_payload(host, port) else {
            return false;
        };
        let Some(peers) = self.peers.upgrade() else {
            return false;
        };
        peers.lock().unwrap().get(&id).is_some_and(|peer| {
            !peer.quitting
                && peer.kick.get().is_none()
                && peer
                    .command_send
                    .try_send(mailbox::Request::TransferServer(payload))
                    .is_ok()
        })
    }
}
