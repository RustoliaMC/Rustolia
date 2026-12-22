//! Player chat, remote chat sessions and signable command arguments.
use super::*;
use crate::nbt::{Compound, Tag};
use crate::play::roster::ChatVisibility;
use crate::protocol::chat::{
    self as wire, Body, Decoder, Delivery, Envelope, KeyUpdate, LastSeen, Message, SessionKey,
};
use std::collections::HashMap;

/// Called on the sender's connection worker, outside the roster lock and
/// region owner. Return (recipient entity ID, rendered message) pairs.
/// Returning no deliveries cancels this chat message.
pub type ChatEvents = Arc<dyn Fn(i32, &str) -> Vec<(i32, String)> + Send + Sync>;

const BAD_ACK: &str = "multiplayer.disconnect.chat_validation_failed";
const BAD_CHAR: &str = "multiplayer.disconnect.illegal_characters";

pub(super) struct Chat<'a> {
    pub(super) disable_reporting: bool,
    require_signatures: bool,
    pub(super) login_enforces_secure_chat: bool,
    disable_order: bool,
    authority: Option<&'a (dyn SessionVerifier + Send + Sync)>,
    decoder: Decoder,
    last_seen: LastSeen,
    published: HashMap<[u8; 16], Arc<SessionKey>>,
    signed_command: bool,
    argument: Option<Arc<Message>>,
    events: Option<&'a ChatEvents>,
    operators: Option<&'a Operators>,
    messages: TickThrottler,
    commands: TickThrottler,
}

impl<'a> Chat<'a> {
    pub(super) fn new(settings: &'a PlaySettings) -> Self {
        let enforce = settings.secure_profile_enforcement()();
        Self {
            disable_reporting: settings.disable_chat_reporting,
            disable_order: settings.disable_chat_verification_order,
            authority: settings.profile_key_verifier.as_deref(),
            decoder: Decoder::default(),
            last_seen: LastSeen::default(),
            published: HashMap::new(),
            signed_command: false,
            argument: None,
            require_signatures: enforce && !settings.disable_chat_reporting,
            login_enforces_secure_chat: enforce || settings.disable_chat_reporting,
            events: settings.chat_events.as_ref(),
            operators: settings.operators.as_deref(),
            messages: TickThrottler::new(settings.chat_spam_threshold_seconds),
            commands: TickThrottler::new(settings.command_spam_threshold_seconds),
        }
    }
}

impl Chat<'_> {
    fn read_packet<'p>(
        &mut self,
        data: &'p [u8],
        command: bool,
    ) -> io::Result<Option<(Envelope<'p>, Vec<wire::Signature>)>> {
        let packet = Envelope::read(data, command)?;
        let seen = if self.disable_reporting {
            Some(Vec::new())
        } else {
            self.last_seen.acknowledge(&packet.update)
        };
        Ok(seen.map(|seen| (packet, seen)))
    }

    pub(super) fn clear_command(&mut self) {
        self.signed_command = false;
        self.argument = None;
    }

    pub(super) fn rewritten(&mut self) {
        self.argument = None;
    }

    pub(super) fn show_key(
        &mut self,
        conn: &mut Socket,
        id: [u8; 16],
        key: &Arc<SessionKey>,
    ) -> io::Result<()> {
        if self
            .published
            .get(&id)
            .is_none_or(|old| !Arc::ptr_eq(old, key))
        {
            conn.send(71, &key.packet(id))?;
            self.published.insert(id, key.clone());
        }
        Ok(())
    }

    pub(super) fn forget(&mut self, id: [u8; 16]) {
        self.published.remove(&id);
    }
}

struct TickThrottler {
    last_tick: i64,
    count: i32,
    threshold: i32,
}

impl TickThrottler {
    fn new(seconds: i32) -> Self {
        Self {
            last_tick: 0,
            count: 0,
            threshold: seconds.wrapping_mul(20),
        }
    }

    // TickThrottler decrements a positive count once per player tick.
    fn under_threshold(&mut self, now: i64) -> bool {
        if self.threshold <= 0 {
            return true;
        }
        let ticks = now
            .saturating_sub(self.last_tick)
            .clamp(0, i64::from(i32::MAX));
        self.last_tick = now;
        if self.count > 0 {
            self.count = (self.count - ticks as i32).max(0);
        }
        self.count = self.count.wrapping_add(20);
        self.count < self.threshold
    }
}

fn allowed_text(message: &str) -> bool {
    message.chars().all(|c| c >= ' ' && c != '§' && c != '\x7f')
}

/// ChatType.Bound with a registry-backed type or a direct decoration for
/// plugin output that already includes the complete sender and formatting.
pub(super) fn bound(
    registry: &RegistrySnapshot,
    kind: Option<&str>,
    name: &Tag,
    target: Option<&Tag>,
) -> io::Result<Arc<wire::Bound>> {
    let mut out = Vec::new();
    if let Some(kind) = kind {
        let id = registry
            .id("minecraft:chat_type", kind)
            .ok_or_else(|| invalid("missing chat type"))?;
        put_varint(&mut out, id as usize + 1);
    } else {
        out.push(0);
        for _ in 0..2 {
            put_string(&mut out, "%s");
            out.extend([1, 2]); // CONTENT
            out.extend(
                crate::nbt::write_network(&Tag::Compound(Compound::new()))
                    .map_err(io::Error::other)?,
            );
        }
    }
    out.extend(crate::nbt::write_network(name).map_err(io::Error::other)?);
    out.push(target.is_some() as u8);
    if let Some(target) = target {
        out.extend(crate::nbt::write_network(target).map_err(io::Error::other)?);
    }
    let whisper = matches!(
        kind,
        Some("minecraft:msg_command_incoming" | "minecraft:msg_command_outgoing")
    );
    let translation = match kind {
        Some("minecraft:chat") => Some("chat.type.text"),
        Some("minecraft:say_command") => Some("chat.type.announcement"),
        Some("minecraft:emote_command") => Some("chat.type.emote"),
        Some("minecraft:msg_command_outgoing") => Some("commands.message.display.outgoing"),
        Some("minecraft:msg_command_incoming") => Some("commands.message.display.incoming"),
        Some("minecraft:team_msg_command_incoming") => Some("chat.type.team.text"),
        Some("minecraft:team_msg_command_outgoing") => Some("chat.type.team.sent"),
        _ => None,
    };
    let prefix = match (target, whisper) {
        (Some(target), true) => vec![target.clone()],
        (Some(target), false) => vec![target.clone(), name.clone()],
        _ => vec![name.clone()],
    };
    Ok(Arc::new(wire::Bound {
        wire: out,
        translation,
        prefix,
        whisper,
    }))
}

pub(super) fn translated(key: &str, red: bool) -> io::Result<Vec<u8>> {
    let mut component = Compound::new();
    component.insert("translate", Tag::String(key.into()));
    if red {
        component.insert("color", Tag::String("red".into()));
    }
    crate::nbt::write_network(&Tag::Compound(component)).map_err(io::Error::other)
}

impl Session<'_> {
    pub(super) fn disconnect_player(&mut self, cause: &str, reason: &[u8]) -> io::Result<bool> {
        let reply = if self.controls.is_some() {
            self.control(PlayerControl::Kick {
                cause: cause.into(),
                reason: reason.to_vec(),
            })?
        } else {
            ControlReply::default()
        };
        if reply.cancelled {
            return Ok(false);
        }
        self.conn
            .send(32, reply.kick_reason.as_deref().unwrap_or(reason))?;
        self.conn.flush_packets()?;
        Ok(true)
    }

    fn chat_disconnect<T: Default>(&mut self, key: &'static str) -> io::Result<T> {
        let cause = match key {
            BAD_CHAR => "ILLEGAL_CHARACTERS",
            BAD_ACK => "CHAT_VALIDATION_FAILED",
            "multiplayer.disconnect.too_many_pending_chats" => "TOO_MANY_PENDING_CHATS",
            "disconnect.spam" => "SPAM",
            "multiplayer.disconnect.expired_public_key" => "EXPIRED_PROFILE_PUBLIC_KEY",
            _ => "INVALID_PUBLIC_KEY_SIGNATURE",
        };
        if self.disconnect_player(cause, &translated(key, false)?)? {
            return Err(invalid(key));
        }
        // A veto keeps the connection, never the invalid input.
        Ok(T::default())
    }

    fn feedback(&mut self, key: &str) -> io::Result<()> {
        let mut message = translated(key, true)?;
        message.push(0);
        self.conn.send(124, &message)
    }

    pub(super) fn validate_chat_text(&mut self, message: &str) -> io::Result<bool> {
        if !allowed_text(message) {
            return self.chat_disconnect(BAD_CHAR);
        }
        Ok(true)
    }

    pub(super) fn chat_session(&mut self, data: &[u8]) -> io::Result<()> {
        let id = self.slot.profile_id;
        match self.chat.decoder.initialize(
            id,
            data,
            self.chat.authority,
            !self.chat.disable_reporting,
        )? {
            KeyUpdate::Disconnect(key) => self.chat_disconnect(key),
            KeyUpdate::Ignore => Ok(()),
            KeyUpdate::Publish(key) => {
                self.chat.show_key(self.conn, id, &key)?;
                self.slot.set_chat_key(key);
                Ok(())
            }
        }
    }

    pub(super) fn chat_ack(&mut self, mut data: &[u8]) -> io::Result<()> {
        let offset = varint(&mut data, 5)?;
        end(data)?;
        if !self.chat.disable_reporting && !self.chat.last_seen.offset(offset) {
            return self.chat_disconnect(BAD_ACK);
        }
        Ok(())
    }

    pub(super) fn deliver_chat(&mut self, delivery: &Delivery) -> io::Result<()> {
        if self.slot.chat_visibility() != ChatVisibility::Full {
            return Ok(());
        }
        if self.chat.disable_reporting {
            return self.system_message(delivery.decorated());
        }
        let message = &delivery.message;
        if !self.slot.sees_sender(message.sender) {
            // Paper sends hidden authors as disguised chat. No key or
            // signature enters this recipient's last-seen acknowledgements.
            return self.conn.send(33, &delivery.disguised_packet()?);
        }
        if let Some(key) = &message.key {
            self.chat.show_key(self.conn, message.sender, key)?;
        }
        self.conn
            .send(66, &delivery.packet(&self.chat.last_seen)?)?;
        if !self.chat.last_seen.sent(message) {
            return self.chat_disconnect("multiplayer.disconnect.too_many_pending_chats");
        }
        Ok(())
    }

    fn unpack_chat(&mut self, body: Body<'_>) -> Result<Arc<Message>, &'static str> {
        if self.chat.disable_reporting {
            return Ok(Arc::new(Message::unsigned(self.slot.profile_id, body.text)));
        }
        let allow = self.world.reload.get(self.chat.disable_order, |s| {
            s.disable_chat_verification_order
        });
        self.chat.decoder.unpack(
            self.slot.profile_id,
            body,
            self.chat.require_signatures,
            allow,
        )
    }

    pub(super) fn player_chat(&mut self, data: &[u8]) -> io::Result<()> {
        let Some((packet, seen)) = self.chat.read_packet(data, false)? else {
            return self.chat_disconnect(BAD_ACK);
        };
        let text = packet.text;
        if !self.validate_chat_text(text)? {
            return Ok(());
        }
        let visibility = self.slot.chat_visibility();
        if visibility == ChatVisibility::Hidden {
            return self.feedback("chat.disabled.options");
        }
        let message = match self.unpack_chat(Body {
            text,
            timestamp: packet.timestamp,
            salt: packet.salt,
            signature: packet.signatures.into_iter().next().map(|(_, s)| s),
            seen: &seen,
        }) {
            Ok(message) => message,
            Err(key) => return self.feedback(key),
        };
        match visibility {
            _ if text.is_empty() => (),
            ChatVisibility::Hidden => (),
            ChatVisibility::System => self.feedback("chat.cannotSend")?,
            ChatVisibility::Full => {
                let name = command::team::player_label(
                    &self.slot.name,
                    self.time.teams().by_member(&self.slot.name),
                )
                .0;
                if let Some(callback) = self.chat.events {
                    let rendered = callback(self.slot.id, text);
                    let bound = bound(self.registry, None, &name, None)?;
                    for (target, text) in rendered {
                        let limit = if text.starts_with(PlayerEntities::CHAT_NBT_PREFIX)
                            || text.starts_with(PlayerEntities::CHAT_COMPONENT_PREFIX)
                        {
                            PlayerEntities::MAX_ENCODED_CHAT_BYTES
                        } else {
                            8192
                        };
                        if text.len() > limit {
                            continue;
                        }
                        let unsigned = Tag::String(text.into());
                        self.slot.queue_chat(
                            Some(target),
                            Delivery {
                                message: message.clone(),
                                unsigned: Some(unsigned.into()),
                                bound: bound.clone(),
                            },
                        );
                    }
                } else {
                    let bound = bound(self.registry, Some("minecraft:chat"), &name, None)?;
                    self.slot.queue_chat(
                        None,
                        Delivery {
                            message,
                            bound,
                            unsigned: None,
                        },
                    );
                }
            }
        }
        if !self.chat.messages.under_threshold(self.slot.tick()) && !self.spam_exempt() {
            return self.chat_disconnect("disconnect.spam");
        }
        Ok(())
    }

    pub(super) fn signed_command<'p>(&mut self, data: &'p [u8]) -> io::Result<Option<&'p str>> {
        self.chat.clear_command();
        let Some((packet, seen)) = self.chat.read_packet(data, true)? else {
            return self.chat_disconnect(BAD_ACK);
        };
        if !self.validate_chat_text(packet.text)? {
            return Ok(None);
        }
        let expected = self.input_commands(true)?.signable_message(packet.text);
        let mut signatures = packet.signatures;
        if self.chat.disable_reporting {
            signatures.clear();
        }
        if signatures.is_empty() {
            if let Some((_, text)) = expected {
                let body = Body {
                    text,
                    timestamp: 0,
                    salt: 0,
                    signature: None,
                    seen: &[],
                };
                match self.unpack_chat(body) {
                    Ok(message) => self.chat.argument = Some(message),
                    Err(key) => {
                        self.feedback(key)?;
                        return Ok(None);
                    }
                }
            }
        } else {
            for (name, signature) in signatures {
                let Some((_, text)) = expected.filter(|(argument, _)| name == *argument) else {
                    self.chat.decoder.break_chain();
                    self.feedback(wire::MISMATCH)?;
                    return Ok(None);
                };
                let body = Body {
                    text,
                    timestamp: packet.timestamp,
                    salt: packet.salt,
                    signature: Some(signature),
                    seen: &seen,
                };
                match self.unpack_chat(body) {
                    Ok(message) => self.chat.argument = Some(message),
                    Err(key) => {
                        self.feedback(key)?;
                        return Ok(None);
                    }
                }
            }
        }
        self.chat.signed_command = true;
        Ok(Some(packet.text))
    }

    pub(super) fn command_message(&mut self, text: &str) -> io::Result<Option<Arc<Message>>> {
        if !self.chat.signed_command && self.chat.require_signatures {
            self.feedback(wire::MISMATCH)?;
            return Ok(None);
        }
        let message = self
            .chat
            .argument
            .take()
            .filter(|message| message.text == text)
            .unwrap_or_else(|| Arc::new(Message::unsigned(self.slot.profile_id, text)));
        Ok(Some(message))
    }

    // Both counters increment before Java tests UUID membership. Permission
    // level zero still counts as an operator when the UUID is in ops.json.
    fn spam_exempt(&self) -> bool {
        self.chat
            .operators
            .is_some_and(|ops| ops.level(self.slot.profile_id).is_some())
    }

    pub(super) fn check_command_spam(&mut self) -> io::Result<()> {
        // The lab without an operator table grants unrestricted commands.
        if !self.chat.commands.under_threshold(self.slot.tick())
            && self.chat.operators.is_some()
            && !self.spam_exempt()
        {
            return self.chat_disconnect("disconnect.spam");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(message: &str, offset: u8, bits: [u8; 3], checksum: u8) -> Vec<u8> {
        let mut data = Vec::new();
        put_string(&mut data, message);
        data.extend([0; 17]);
        data.push(offset);
        data.extend(bits);
        data.push(checksum);
        data
    }

    #[test]
    fn secure_profile_policy_distinguishes_authentication_reporting_and_key_availability()
    -> io::Result<()> {
        struct KeyService(bool);
        impl SessionVerifier for KeyService {
            fn can_validate_profile_keys(&self) -> bool {
                self.0
            }

            fn verify(&self, _: &str, _: &str, _: std::net::IpAddr) -> io::Result<Option<Profile>> {
                panic!("chat policy must not authenticate the login");
            }
        }

        let properties = crate::properties::ServerProperties::from_bytes(b"")?;
        for (direct_login, effective_online_mode) in [(false, false), (false, true), (true, true)] {
            for keys_available in [false, true] {
                for enforce_secure_profile in [false, true] {
                    for disable_chat_reporting in [false, true] {
                        let settings = PlaySettings {
                            verifier: direct_login.then(|| Arc::new(KeyService(false)) as Arc<_>),
                            profile_key_verifier: Some(Arc::new(KeyService(keys_available))),
                            effective_online_mode,
                            enforce_secure_profile,
                            disable_chat_reporting,
                            ..Default::default()
                        };
                        let enforce =
                            effective_online_mode && keys_available && enforce_secure_profile;
                        let chat = Chat::new(&settings);
                        assert!(chat.authority.is_some());
                        assert_eq!(chat.require_signatures, enforce && !disable_chat_reporting);
                        assert_eq!(
                            chat.login_enforces_secure_chat,
                            enforce || disable_chat_reporting
                        );
                        let status = crate::status::StatusResponse::for_population(
                            &properties,
                            0,
                            None,
                            None,
                            disable_chat_reporting,
                            settings.secure_profile_enforcement(),
                        )?;
                        let json: serde_json::Value = serde_json::from_str(status.json().unwrap())?;
                        assert_eq!(json["enforcesSecureChat"], enforce);
                        assert_eq!(
                            json.get("preventsChatReports").is_some(),
                            disable_chat_reporting
                        );
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn signed_command_checks_packet_bounds_in_both_reporting_modes() {
        let signed = |count: u8, name: &str| {
            let mut data = Vec::new();
            put_string(&mut data, "time query day");
            data.extend([0; 16]);
            data.push(count);
            for _ in 0..count {
                put_string(&mut data, name);
                data.extend([0xab; 256]);
            }
            data.extend([0, 0, 0, 0, 1]);
            data
        };
        let reporting = PlaySettings {
            disable_chat_reporting: false,
            ..Default::default()
        };
        let no_reporting = PlaySettings {
            disable_chat_reporting: true,
            ..Default::default()
        };
        let name = "🪴".repeat(8);
        let mut data = signed(8, &name);
        for settings in [&reporting, &no_reporting] {
            let mut chat = Chat::new(settings);
            let (packet, _) = chat.read_packet(&data, true).unwrap().unwrap();
            assert_eq!(packet.text, "time query day");
            assert!(chat.read_packet(&signed(9, "arg"), true).is_err());
            assert!(
                chat.read_packet(&signed(1, &format!("{name}x")), true)
                    .is_err()
            );
            assert!(chat.read_packet(&data[..data.len() - 6], true).is_err());
        }
        *data.last_mut().unwrap() = 2; // Invalid checksum for the empty window.
        assert!(
            Chat::new(&reporting)
                .read_packet(&data, true)
                .unwrap()
                .is_none()
        );
        assert!(
            Chat::new(&no_reporting)
                .read_packet(&data, true)
                .unwrap()
                .is_some()
        );
        data.push(0);
        assert!(Chat::new(&no_reporting).read_packet(&data, true).is_err());
    }

    #[test]
    fn chat_packet_checks_utf16_bound_and_empty_last_seen_window() {
        let settings = PlaySettings {
            disable_chat_reporting: false,
            ..Default::default()
        };
        let no_reporting = PlaySettings {
            disable_chat_reporting: true,
            ..Default::default()
        };
        let mut chat = Chat::new(&settings);
        let mut unsigned = Chat::new(&no_reporting);
        assert!(allowed_text("  hello 🪴  "));
        for text in ["a\nb", "line\t", "§r", "bad\x7f"] {
            assert!(!allowed_text(text));
        }
        for checksum in [0, 1] {
            let text = "🪴".repeat(128);
            let bytes = packet(&text, 0, [0; 3], checksum);
            let (parsed, _) = chat.read_packet(&bytes, false).unwrap().unwrap();
            assert_eq!(parsed.text, text);
            assert!(chat.read_packet(&bytes[..bytes.len() - 1], false).is_err());
            assert!(
                chat.read_packet(&packet(&(text + "a"), 0, [0; 3], checksum), false)
                    .is_err()
            );
        }
        for bytes in [
            packet("m", 1, [0; 3], 1),
            packet("m", 0, [1, 0, 0], 1),
            packet("m", 0, [0, 0, 128], 1),
            packet("m", 0, [0; 3], 2),
        ] {
            assert!(chat.read_packet(&bytes, false).unwrap().is_none());
            let (packet, seen) = unsigned.read_packet(&bytes, false).unwrap().unwrap();
            assert_eq!(packet.text, "m");
            assert!(seen.is_empty());
            assert!(
                unsigned
                    .read_packet(&bytes[..bytes.len() - 1], false)
                    .is_err()
            );
        }
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn reporting_disabled_dispatches_unsigned_chat_with_unused_acknowledgments() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let settings = PlaySettings {
            disable_chat_reporting: true,
            ..Default::default()
        };
        let roster = Roster::default();
        let profile = Profile {
            name: "Speaker".into(),
            id: [7; 16],
            properties: vec![],
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        slot.set_client_info(0, true);
        let (view, _) = world.watch(world.spawn().chunk())?;
        let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);

        // The session update is well framed but has no usable public key.
        session.chat_session(&[0; 26])?;
        session.chat_ack(&[20])?;
        session.player_chat(&packet("hello", 20, [1, 0, 0], 73))?;
        let delivery = slot.chat_inbox.try_recv().unwrap();
        assert_eq!(delivery.message.text, "hello");
        assert!(delivery.message.key.is_none());
        session.deliver_chat(&delivery)?;
        session.conn.flush_packets()?;
        let transport::Transport::Memory(stream) = session.conn.stream() else {
            unreachable!()
        };
        let mut client = Connection::new(io::Cursor::new(stream.get_ref().clone()));
        assert_eq!(client.receive()?.id, 124);
        assert_eq!(client.stream().position(), stream.get_ref().len() as u64);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn throttle_uses_entity_ticks_and_java_threshold_boundary() {
        let settings = PlaySettings::default();
        let mut state = Chat::new(&settings).messages;
        for _ in 0..9 {
            assert!(state.under_threshold(42));
        }
        assert!(!state.under_threshold(42));
        assert!(state.under_threshold(63));
        assert!(state.under_threshold(500));
        state.threshold = 0;
        for _ in 0..50 {
            assert!(state.under_threshold(500));
        }
    }
}
