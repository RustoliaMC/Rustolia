use std::io::{self, Write};

use super::wire::invalid;
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PacketFlow {
    Clientbound,
    Serverbound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PacketType {
    pub flow: PacketFlow,
    pub location: &'static str,
}

impl PacketType {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            game_packet_types::CLIENTBOUND_START_CONFIGURATION
                | game_packet_types::SERVERBOUND_CONFIGURATION_ACKNOWLEDGED
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodecModifier {
    None,
    CommandSuggestions,
    HasInfiniteMaterials,
    IsGameMaster,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PacketRegistration {
    pub packet_type: PacketType,
    pub modifier: CodecModifier,
}

#[derive(Clone, Copy, Debug)]
pub struct GameProtocol {
    pub flow: PacketFlow,
    pub registrations: &'static [PacketRegistration],
}

impl GameProtocol {
    pub fn by_id(self, id: i32) -> Option<&'static PacketRegistration> {
        self.registrations.get(usize::try_from(id).ok()?)
    }

    pub fn id(self, packet_type: PacketType) -> Option<i32> {
        self.registrations
            .iter()
            .position(|entry| entry.packet_type == packet_type)
            .map(|id| id as i32)
    }
}

pub const CLIENTBOUND_BUNDLE_TYPES: (PacketType, PacketType) = (
    game_packet_types::CLIENTBOUND_BUNDLE,
    game_packet_types::CLIENTBOUND_BUNDLE_DELIMITER,
);

/// A packet body whose codec is supplied by another protocol family or subsystem.
#[derive(Clone, Copy, Debug)]
pub struct ExternalGamePacket<'a> {
    pub registration: &'static PacketRegistration,
    pub body: &'a [u8],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameProtocolContext {
    pub has_infinite_materials: bool,
    pub can_use_command_blocks: bool,
}

impl CodecModifier {
    fn check(self, context: GameProtocolContext) -> io::Result<()> {
        let reason = match self {
            Self::HasInfiniteMaterials if !context.has_infinite_materials => "not in creative mode",
            Self::IsGameMaster if !context.can_use_command_blocks => "not a game master",
            _ => return Ok(()),
        };
        Err(io::Error::new(io::ErrorKind::PermissionDenied, reason))
    }
}

pub trait GamePacket: WireCodec {
    const TYPE: PacketType;
    const ID: i32;
}

/// Canvas logs handler failures and suppresses them on the serverbound path.
pub trait ServerPacketListener {
    fn on_packet_error(&mut self, packet_type: PacketType, error: io::Error) {
        let _ = writeln!(
            io::stderr().lock(),
            "Failed to handle packet {}: {error}",
            packet_type.location
        );
    }
}

fn registered(protocol: GameProtocol, id: i32) -> io::Result<&'static PacketRegistration> {
    protocol
        .by_id(id)
        .ok_or_else(|| invalid("unknown game packet ID"))
}

fn external_packet() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "registered packet is owned by another subsystem",
    )
}

macro_rules! game_packets {
    (
        $aggregate:ident, $listener:ident $( : $base:ident )?, $template:ident;
        $movement:ident, $movement_variant:ident, $movement_handler:ident {
            $($move_kind:ident($move_ty:ident) = $move_constant:ident @ $move_id:literal),+
        };
        $($variant:ident($ty:ident) = $constant:ident @ $id:literal => $method:ident),+ $(,)?;
        $(
            $external_id:literal => $external_method:ident;
        )*
    ) => {
        $(impl GamePacket for $ty {
            const TYPE: PacketType = game_packet_types::$constant;
            const ID: i32 = $id;
        })+
        $(impl GamePacket for $move_ty {
            const TYPE: PacketType = game_packet_types::$move_constant;
            const ID: i32 = $move_id;
        })+

        #[derive(Clone, Debug, PartialEq)]
        #[allow(clippy::large_enum_variant, reason = "Preserve the public variant payloads and match patterns")]
        pub enum $aggregate {
            $movement_variant($movement),
            $($variant($ty)),+
        }

        pub trait $listener $( : $base )? {
            fn $movement_handler(&mut self, _packet: &$movement) -> io::Result<()> { Ok(()) }
            $(fn $method(&mut self, _packet: &$ty) -> io::Result<()> { Ok(()) })+
            $(fn $external_method(&mut self, _packet: ExternalGamePacket<'_>) -> io::Result<()> { Ok(()) })*
            bundle_listener!($listener);
        }

        impl $aggregate {
            pub const fn id(&self) -> i32 {
                match self {
                    $(Self::$movement_variant($movement::$move_kind(_)) => $move_id,)+
                    $(Self::$variant(_) => $id),+
                }
            }

            pub const fn packet_type(&self) -> PacketType {
                match self {
                    $(Self::$movement_variant($movement::$move_kind(_)) => <$move_ty>::TYPE,)+
                    $(Self::$variant(_) => <$ty>::TYPE),+
                }
            }

            fn read_registered(id: i32, input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
                Ok(match id {
                    $($move_id => Self::$movement_variant($movement::$move_kind(WireCodec::read(input)?)),)+
                    $($id => Self::$variant(WireCodec::read(input)?),)+
                    _ => return Err(external_packet()),
                })
            }

            fn write_registered(&self, output: &mut PacketWriter) -> io::Result<()> {
                match self {
                    $(Self::$movement_variant($movement::$move_kind(packet)) => packet.write(output),)+
                    $(Self::$variant(packet) => packet.write(output)),+
                }
            }

            pub fn handle(&self, listener: &mut dyn $listener) -> io::Result<()> {
                match self {
                    Self::$movement_variant(packet) => listener.$movement_handler(packet),
                    $(Self::$variant(packet) => listener.$method(packet)),+
                }
            }

            /// Route a body to the listener that owns its codec.
            pub fn handle_external(id: i32, body: &[u8], listener: &mut dyn $listener) -> io::Result<()> {
                let registration = registered($template, id)?;
                PacketReader::new(body, None)?;
                if registration.packet_type == CLIENTBOUND_BUNDLE_TYPES.1 && !body.is_empty() {
                    return Err(invalid("bundle delimiter body must be empty"));
                }
                let packet = ExternalGamePacket { registration, body };
                match id {
                    $($external_id => listener.$external_method(packet),)*
                    _ => Err(external_packet()),
                }
            }

            pub fn registration(&self) -> &'static PacketRegistration {
                &$template.registrations[self.id() as usize]
            }

            pub const IMPLEMENTED_IDS: &'static [i32] = &[$($move_id,)+ $($id),+];
        }
    };
}

macro_rules! bundle_listener {
    (ClientGamePacketListener) => {
        /// Handle the ordered bodies collected between bundle delimiters.
        fn handle_bundle_packet(&mut self, _packets: &[ExternalGamePacket<'_>]) -> io::Result<()> {
            Ok(())
        }
    };
    (ServerGamePacketListener) => {};
}

impl ClientboundGamePacket {
    pub fn decode(id: i32, body: &[u8]) -> io::Result<Self> {
        registered(CLIENTBOUND_TEMPLATE, id)?;
        let mut input = PacketReader::new(body, None)?;
        let packet = Self::read_registered(id, &mut input)?;
        input.finish()?;
        Ok(packet)
    }

    pub fn encode(&self) -> io::Result<Vec<u8>> {
        let mut output = PacketWriter::new();
        self.write_registered(&mut output)?;
        Ok(output.finish())
    }
}

impl ServerboundGamePacket {
    pub fn decode(
        id: i32,
        body: &[u8],
        context: GameProtocolContext,
        creative_validator: Option<&dyn CreativeStackValidator>,
    ) -> io::Result<Self> {
        let registration = registered(SERVERBOUND_TEMPLATE, id)?;
        registration.modifier.check(context)?;
        let mut input = PacketReader::new(body, creative_validator)?;
        let packet = if registration.modifier == CodecModifier::CommandSuggestions
            && !context.can_use_command_blocks
        {
            Self::CommandSuggestion(ServerboundCommandSuggestionPacket::read_chat_only(
                &mut input,
            )?)
        } else {
            Self::read_registered(id, &mut input)?
        };
        input.finish()?;
        Ok(packet)
    }

    pub fn encode(&self, context: GameProtocolContext) -> io::Result<Vec<u8>> {
        self.registration().modifier.check(context)?;
        let mut output = PacketWriter::new();
        self.write_registered(&mut output)?;
        Ok(output.finish())
    }

    pub fn dispatch(&self, listener: &mut dyn ServerGamePacketListener) {
        if let Err(error) = self.handle(listener) {
            listener.on_packet_error(self.packet_type(), error);
        }
    }
}

macro_rules! packet_types {
    ($flow:ident; $($constant:ident = $location:literal),+ $(,)?) => {
        $(pub const $constant: PacketType = PacketType {
            flow: PacketFlow::$flow,
            location: concat!("minecraft:", $location),
        };)+
    };
}

macro_rules! protocol_entries {
    ($flow:ident; $($module:ident::$name:ident => $modifier:ident),+ $(,)?) => {
        GameProtocol {
            flow: PacketFlow::$flow,
            registrations: &[$(PacketRegistration {
                packet_type: $module::$name,
                modifier: CodecModifier::$modifier,
            }),+],
        }
    };
}

include!("registrations.rs");
