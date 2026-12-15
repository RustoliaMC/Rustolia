use std::io;

use super::*;

wire_enum!(AdvancementType { Task = 0, Challenge = 1, Goal = 2 });

#[derive(Clone, Debug, PartialEq)]
pub struct AdvancementDisplay {
    pub title: Component,
    pub description: Component,
    pub icon: ItemStackTemplate,
    pub frame: AdvancementType,
    pub background: Option<Identifier>,
    pub show_toast: bool,
    pub hidden: bool,
}

impl WireCodec for AdvancementDisplay {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        let title = super::types::read_trusted_component(input)?;
        let description = super::types::read_trusted_component(input)?;
        let icon = WireCodec::read(input)?;
        let frame = WireCodec::read(input)?;
        let flags = i32::read(input)?;
        let background = (flags & 1 != 0)
            .then(|| Identifier::read(input))
            .transpose()?;
        Ok(Self {
            title,
            description,
            icon,
            frame,
            background,
            show_toast: flags & 2 != 0,
            hidden: flags & 4 != 0,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        self.title.write(output)?;
        self.description.write(output)?;
        self.icon.write(output)?;
        self.frame.write(output)?;
        let flags = i32::from(self.background.is_some())
            | (i32::from(self.show_toast) << 1)
            | (i32::from(self.hidden) << 2);
        flags.write(output)?;
        if let Some(background) = &self.background {
            background.write(output)?;
        }
        Ok(())
    }
}

wire_struct!(Advancement {
    parent: Option<Identifier>,
    display: Option<AdvancementDisplay>,
    requirements: Vec<Vec<String>>,
    sends_telemetry_event: bool,
});

wire_struct!(PositionedAdvancement {
    id: Identifier,
    advancement: Advancement,
    x: f32,
    y: f32
});
wire_struct!(CriterionProgress { name: String, obtained_at_epoch_ms: Option<i64> });
wire_struct!(AdvancementProgress { id: Identifier, criteria: Vec<CriterionProgress> });

wire_struct!(ClientboundUpdateAdvancementsPacket {
    reset: bool,
    added: Vec<PositionedAdvancement>,
    removed: Vec<Identifier>,
    progress: Vec<AdvancementProgress>,
    show_advancements: bool,
});
