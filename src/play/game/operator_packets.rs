//! Live dispatch for the operator editor and common play packets.
use super::{GameMode, Player, Session, invalid, world::OperatorUpdate};
use crate::chunk::operator::Edit;
use crate::nbt::Tag;
use crate::protocol_game::{
    ClientboundGamePacket, ServerboundConfigurationAcknowledgedPacket,
    ServerboundDebugSubscriptionRequestPacket, ServerboundJigsawGeneratePacket,
    ServerboundPongPacket, ServerboundSetCommandBlockPacket, ServerboundSetCommandMinecartPacket,
    ServerboundSetJigsawBlockPacket, ServerboundSetStructureBlockPacket,
    ServerboundSetTestBlockPacket, ServerboundTestInstanceBlockActionPacket, WireCodec,
};
use std::io;

enum Feedback {
    Translated(&'static str, Option<String>),
    Literal(&'static str),
}

enum Action {
    Debug(ServerboundDebugSubscriptionRequestPacket),
    Edit(Edit),
    Disabled(&'static str),
    Generate(ServerboundJigsawGeneratePacket),
    Pong,
}

impl Action {
    fn decode(id: u32, body: &[u8]) -> io::Result<Option<Self>> {
        let action = match id {
            16 => {
                ServerboundConfigurationAcknowledgedPacket::decode(body)?;
                // The live server enters configuration during login, before play.
                return Err(invalid(
                    "Client acknowledged reconfiguration when not reconfiguring",
                ));
            }
            23 => Self::Debug(ServerboundDebugSubscriptionRequestPacket::decode(body)?),
            27 => Self::Generate(ServerboundJigsawGeneratePacket::decode(body)?),
            45 => {
                ServerboundPongPacket::decode(body)?;
                Self::Pong
            }
            55 => {
                ServerboundSetCommandBlockPacket::decode(body)?;
                Self::Disabled("Command blocks are not enabled with region threading")
            }
            56 => {
                ServerboundSetCommandMinecartPacket::decode(body)?;
                Self::Disabled("Command block minecarts are not enabled with region threading")
            }
            59 => Self::Edit(Edit::Jigsaw(ServerboundSetJigsawBlockPacket::decode(body)?)),
            60 => Self::Edit(Edit::Structure(ServerboundSetStructureBlockPacket::decode(
                body,
            )?)),
            61 => Self::Edit(Edit::Test(ServerboundSetTestBlockPacket::decode(body)?)),
            65 => Self::Edit(Edit::TestInstance(Box::new(
                ServerboundTestInstanceBlockActionPacket::decode(body)?,
            ))),
            _ => return Ok(None),
        };
        Ok(Some(action))
    }
}

fn can_edit(mode: GameMode, operator_level: Option<u8>) -> bool {
    mode == GameMode::Creative && operator_level.is_some_and(|level| level >= 2)
}

impl Player {
    pub(super) fn operator_packet(
        &mut self,
        session: &mut Session<'_>,
        id: u32,
        body: &[u8],
    ) -> io::Result<()> {
        let Some(action) = Action::decode(id, body)? else {
            return Ok(());
        };
        let feedback = match action {
            Action::Pong => None,
            Action::Disabled(message) => Some(Feedback::Literal(message)),
            Action::Debug(packet) => {
                self.debug_subscriptions.clear();
                if session.slot.is_operator() {
                    const REGISTRY: &str = "minecraft:debug_subscription";
                    if session.registry.entries(REGISTRY).is_some()
                        && packet.subscriptions.iter().any(|subscription| {
                            session.registry.name(REGISTRY, subscription.id()).is_none()
                        })
                    {
                        return Err(invalid("unknown debug subscription"));
                    }
                    self.debug_subscriptions = packet.subscriptions;
                }
                None
            }
            Action::Edit(_) | Action::Generate(_) => {
                if self.waiting
                    || !self.client_load.ready()
                    || self.watching_credits()
                    || self.dead()
                    || self.life.sleeping.is_some()
                    || !can_edit(self.abilities.mode, session.slot.operator_level())
                {
                    return Ok(());
                }
                let update = match action {
                    Action::Edit(edit) => session.world.edit_operator_block(&session.view, edit)?,
                    Action::Generate(packet) => {
                        session.world.generate_jigsaw(&session.view, packet)?;
                        OperatorUpdate::None
                    }
                    _ => unreachable!(),
                };
                match update {
                    OperatorUpdate::None => None,
                    OperatorUpdate::Message(key, argument) => {
                        Some(Feedback::Translated(key, argument))
                    }
                    OperatorUpdate::TestStatus(status) => {
                        session
                            .conn
                            .send_game(&ClientboundGamePacket::TestInstanceBlockStatus(*status))?;
                        None
                    }
                }
            }
        };
        if let Some(feedback) = feedback {
            send_feedback(session, feedback)?;
        }
        Ok(())
    }
}

fn send_feedback(session: &mut Session<'_>, feedback: Feedback) -> io::Result<()> {
    match feedback {
        Feedback::Translated(key, argument) => {
            let mut tag = crate::nbt::Compound::new();
            tag.insert("translate", Tag::String(key.into()));
            if let Some(argument) = argument {
                tag.insert("with", Tag::List(vec![Tag::String(argument.into())]));
            }
            session.system_message(Tag::Compound(tag))
        }
        Feedback::Literal(text) => session.message(text),
    }
}

#[cfg(test)]
mod tests;
