//! Live dispatch for the operator editor and common play packets.
use super::command::canvas::help;
use super::{GameMode, Player, Session, invalid, world::OperatorUpdate};
use crate::chunk::operator::Edit;
use crate::nbt::Tag;
use crate::paper_server_runtime::connection::Phase;
use crate::protocol::custom::ClickHandler;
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
}

enum Action {
    Debug(ServerboundDebugSubscriptionRequestPacket),
    Edit(Edit),
    Minecart(ServerboundSetCommandMinecartPacket),
    Generate(ServerboundJigsawGeneratePacket),
    Pong,
    ConfigurationAcknowledged,
}

impl Action {
    fn decode(id: u32, body: &[u8]) -> io::Result<Option<Self>> {
        let action = match id {
            16 => {
                ServerboundConfigurationAcknowledgedPacket::decode(body)?;
                Self::ConfigurationAcknowledged
            }
            23 => Self::Debug(ServerboundDebugSubscriptionRequestPacket::decode(body)?),
            27 => Self::Generate(ServerboundJigsawGeneratePacket::decode(body)?),
            45 => {
                ServerboundPongPacket::decode(body)?;
                Self::Pong
            }
            55 => Self::Edit(Edit::CommandBlock(
                ServerboundSetCommandBlockPacket::decode(body)?,
            )),
            56 => Self::Minecart(ServerboundSetCommandMinecartPacket::decode(body)?),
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

pub(in crate::play) fn acknowledge_configuration(
    connection: &mut crate::paper_server_runtime::connection::Connection,
    packet: &crate::protocol::Packet,
) -> io::Result<()> {
    if !matches!(
        Action::decode(packet.id, &packet.payload)?,
        Some(Action::ConfigurationAcknowledged)
    ) {
        return Err(invalid("expected configuration acknowledgement"));
    }
    connection
        .acknowledge_configuration()
        .map_err(|_| unexpected_ack())
}

fn unexpected_ack() -> io::Error {
    invalid("Client acknowledged reconfiguration when not reconfiguring")
}

fn can_edit(mode: GameMode, operator_level: Option<u8>) -> bool {
    mode == GameMode::Creative && operator_level.is_some_and(|level| level >= 2)
}

type PlayCallback = fn(&mut Session<'_>) -> io::Result<()>;
const PLAY_CLICKS: &[(&str, PlayCallback)] = &[(help::BACK, help::click)];

fn play_click(handler: &ClickHandler, body: &[u8]) -> io::Result<Option<PlayCallback>> {
    let click = handler.dispatch(Phase::Play, body)?;
    Ok(PLAY_CLICKS.iter().find_map(|&(name, callback)| {
        (click.key.as_str() == name && click.payload.is_none()).then_some(callback)
    }))
}

impl Player {
    pub(super) fn operator_packet(
        &mut self,
        session: &mut Session<'_>,
        id: u32,
        body: &[u8],
    ) -> io::Result<()> {
        if id == 68 {
            if let Some(callback) = play_click(&session.clicks, body)? {
                callback(session)?;
            }
            return Ok(());
        }
        let Some(action) = Action::decode(id, body)? else {
            return Ok(());
        };
        let feedback = match action {
            Action::ConfigurationAcknowledged => return Err(unexpected_ack()),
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
            Action::Edit(_) | Action::Minecart(_) | Action::Generate(_) => {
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
                    Action::Minecart(packet) => {
                        let mut eye = self.pose.pos;
                        eye[1] += self.geometry().eye();
                        session
                            .world
                            .edit_command_cart(&session.view, eye, packet)?
                    }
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
    }
}

#[cfg(test)]
mod tests;
