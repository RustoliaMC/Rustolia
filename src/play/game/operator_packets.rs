//! Live dispatch for the operator editor and common play packets.
use super::{GameMode, Player, Session, invalid, world::OperatorUpdate};
use crate::chunk::operator::Edit;
use crate::nbt::Tag;
use crate::protocol_game::{
    Identifier, ServerboundConfigurationAcknowledgedPacket,
    ServerboundDebugSubscriptionRequestPacket, ServerboundJigsawGeneratePacket,
    ServerboundPongPacket, ServerboundSetCommandBlockPacket, ServerboundSetCommandMinecartPacket,
    ServerboundSetJigsawBlockPacket, ServerboundSetStructureBlockPacket,
    ServerboundSetTestBlockPacket, ServerboundTestInstanceBlockActionPacket, StructureUpdateType,
    WireCodec,
};
use std::io;

enum Feedback {
    Translated(&'static str, Option<String>),
    Literal(&'static str),
}

enum Action {
    Debug(ServerboundDebugSubscriptionRequestPacket),
    Edit(Edit, Option<Feedback>),
    CommandMinecart,
    Unsupported,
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
            27 => {
                ServerboundJigsawGeneratePacket::decode(body)?;
                Self::Unsupported
            }
            45 => {
                ServerboundPongPacket::decode(body)?;
                Self::Pong
            }
            55 => {
                let packet = ServerboundSetCommandBlockPacket::decode(body)?;
                let feedback = (!packet.command.is_empty()).then(|| {
                    Feedback::Translated("advMode.setCommand.success", Some(packet.command.clone()))
                });
                Self::Edit(Edit::Command(packet), feedback)
            }
            56 => {
                ServerboundSetCommandMinecartPacket::decode(body)?;
                Self::CommandMinecart
            }
            59 => Self::Edit(
                Edit::Jigsaw(ServerboundSetJigsawBlockPacket::decode(body)?),
                None,
            ),
            60 => {
                let mut packet = ServerboundSetStructureBlockPacket::decode(body)?;
                let name = (!packet.name.is_empty())
                    .then(|| packet.name.parse::<Identifier>().ok())
                    .flatten();
                let feedback = if let Some(name) = name {
                    packet.name = name.to_string();
                    match packet.update_type {
                        StructureUpdateType::UpdateData => None,
                        StructureUpdateType::SaveArea => Some(Feedback::Translated(
                            "structure_block.save_failure",
                            Some(packet.name.clone()),
                        )),
                        StructureUpdateType::LoadArea => Some(Feedback::Translated(
                            "structure_block.load_not_found",
                            Some(packet.name.clone()),
                        )),
                        StructureUpdateType::ScanArea => {
                            Some(Feedback::Translated("structure_block.size_failure", None))
                        }
                    }
                } else {
                    let name = std::mem::take(&mut packet.name);
                    Some(Feedback::Translated(
                        "structure_block.invalid_structure_name",
                        Some(name),
                    ))
                };
                Self::Edit(Edit::Structure(packet), feedback)
            }
            61 => Self::Edit(
                Edit::Test(ServerboundSetTestBlockPacket::decode(body)?),
                None,
            ),
            65 => {
                ServerboundTestInstanceBlockActionPacket::decode(body)?;
                Self::Unsupported
            }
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
    ) -> io::Result<bool> {
        let Some(action) = Action::decode(id, body)? else {
            return Ok(false);
        };
        let feedback = match action {
            Action::Pong => None,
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
            action => {
                if self.waiting
                    || !self.client_load.ready()
                    || self.watching_credits()
                    || self.dead()
                    || self.life.sleeping.is_some()
                {
                    return Ok(true);
                }
                if !can_edit(self.abilities.mode, session.slot.operator_level()) {
                    if matches!(
                        action,
                        Action::Edit(Edit::Command(_), _) | Action::CommandMinecart
                    ) {
                        send_feedback(session, Feedback::Translated("advMode.notAllowed", None))?;
                    }
                    return Ok(true);
                }
                match action {
                    Action::Edit(edit, feedback) => {
                        let structure_name = match &edit {
                            Edit::Structure(packet) => Some(packet.name.clone()),
                            _ => None,
                        };
                        match session.world.edit_operator_block(&session.view, edit)? {
                            OperatorUpdate::Ignored => None,
                            OperatorUpdate::Updated => feedback,
                            OperatorUpdate::SizeDetected => Some(Feedback::Translated(
                                "structure_block.size_success",
                                structure_name,
                            )),
                        }
                    }
                    Action::CommandMinecart => Some(Feedback::Literal(
                        "Command block minecarts are not enabled with region threading",
                    )),
                    _ => None,
                }
            }
        };
        if let Some(feedback) = feedback {
            send_feedback(session, feedback)?;
        }
        Ok(true)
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
