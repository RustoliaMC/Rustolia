use super::*;
use crate::protocol::custom;

impl Session<'_> {
    pub(super) fn start_channels(&mut self) -> Result<(), SessionError> {
        self.channels_ready = true;
        for payload in std::mem::take(&mut self.payloads) {
            self.deliver_payload(payload)?;
        }
        Ok(())
    }

    fn deliver_payload(&mut self, payload: custom::Payload) -> Result<(), SessionError> {
        let reply = self.control(PlayerControl::PluginPayload {
            channel: payload.channel,
            data: payload.data,
        })?;
        if reply.cancelled {
            return self.reject_payload();
        }
        Ok(())
    }

    fn reject_payload(&mut self) -> Result<(), SessionError> {
        let reason = crate::nbt::write_network(&crate::nbt::Tag::String(
            "Invalid custom payload payload!".into(),
        ))
        .map_err(io::Error::other)?;
        if self.disconnect_player("INVALID_PAYLOAD", &reason)? {
            return Err(SessionError::Disconnect("invalid custom payload".into()));
        }
        Ok(())
    }

    pub(super) fn handle_channel(&mut self, packet: Packet) -> Result<(), SessionError> {
        match packet.id {
            21 => {
                let (key, data) = custom::cookie(&packet.payload)?;
                if !self.slot.take_cookie(&key) {
                    self.packet_diagnostics
                        .rejected(PacketOutcome::Ignored, "unmatched cookie response");
                    return Ok(());
                }
                if !self
                    .control(PlayerControl::CookieResponse { key, data })?
                    .cancelled
                {
                    return Ok(());
                }
                if self.disconnect_player(
                    "INVALID_COOKIE",
                    &chat::translated("multiplayer.disconnect.unexpected_query_response", false)?,
                )? {
                    return Err(SessionError::Disconnect("cookie response rejected".into()));
                }
            }
            22 => {
                let payload = custom::Payload::read(&packet.payload)?;
                match payload.brand() {
                    Ok(Some(brand)) => self.slot.set_brand(brand),
                    Ok(None) => (),
                    Err(_) => return self.reject_payload(),
                }
                if self.channels_ready {
                    return self.deliver_payload(payload);
                }
                if self.payloads.len() >= 256 {
                    return self.reject_payload();
                }
                self.payloads.push(payload);
            }
            50 => {
                let Some((uuid, status)) = ConfigurationTasks::pack_response(&packet.payload)?
                else {
                    self.packet_diagnostics
                        .rejected(PacketOutcome::Ignored, "unknown resource pack status");
                    return Ok(());
                };
                if !ConfigurationTasks::accept_pack_response(&mut self.pending_packs, uuid, status)
                {
                    self.packet_diagnostics.rejected(
                        PacketOutcome::Ignored,
                        "unmatched or duplicate resource pack response",
                    );
                    return Ok(());
                }
                // The server-property offer completes in configuration.
                let previous = self.slot.set_pack_status(Some(status));
                self.control(PlayerControl::ResourcePackStatus {
                    uuid,
                    status,
                    previous,
                })?;
            }
            _ => unreachable!(),
        }
        Ok(())
    }
}
