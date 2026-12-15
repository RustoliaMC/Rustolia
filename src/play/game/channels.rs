use super::*;
use crate::protocol::custom;

impl Session<'_> {
    pub(super) fn start_channels(&mut self) -> io::Result<()> {
        self.channels_ready = true;
        for payload in std::mem::take(&mut self.payloads) {
            self.deliver_payload(payload)?;
        }
        Ok(())
    }

    fn deliver_payload(&mut self, payload: custom::Payload) -> io::Result<()> {
        let reply = self.control(PlayerControl::PluginPayload {
            channel: payload.channel,
            data: payload.data,
        })?;
        if reply.cancelled {
            return self.reject_payload();
        }
        Ok(())
    }

    fn reject_payload(&mut self) -> io::Result<()> {
        let reason = crate::nbt::write_network(&crate::nbt::Tag::String(
            "Invalid custom payload payload!".into(),
        ))
        .map_err(io::Error::other)?;
        if self.disconnect_player("INVALID_PAYLOAD", &reason)? {
            return Err(invalid("invalid custom payload"));
        }
        Ok(())
    }

    pub(super) fn handle_channel(&mut self, packet: Packet) -> io::Result<()> {
        match packet.id {
            21 => {
                let (key, data) = custom::cookie(&packet.payload)?;
                if self.slot.take_cookie(&key)
                    && !self
                        .control(PlayerControl::CookieResponse { key, data })?
                        .cancelled
                {
                    return Ok(());
                }
                if self.disconnect_player(
                    "INVALID_COOKIE",
                    &chat::translated("multiplayer.disconnect.unexpected_query_response", false)?,
                )? {
                    return Err(invalid("unexpected cookie response"));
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
                let (uuid, status) = custom::pack_status(&packet.payload)?;
                // The rejection policy is a server property. The per-packet
                // required flag only controls the remote client's prompt.
                let rejected = status == 1
                    && self.pack_required
                    && self.disconnect_player(
                        "RESOURCE_PACK_REJECTION",
                        &chat::translated("multiplayer.requiredTexturePrompt.disconnect", false)?,
                    )?;
                let previous = self.slot.set_pack_status(Some(status));
                self.control(PlayerControl::ResourcePackStatus {
                    uuid,
                    status,
                    previous,
                })?;
                if rejected {
                    return Err(invalid("required resource pack declined"));
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }
}
