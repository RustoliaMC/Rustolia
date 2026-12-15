//! Translation keys for world optimizer progress messages.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpgradeStatus {
    Failed,
    Counting,
    Upgrading,
    Finished,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataFixKind {
    Chunk,
    EntityChunk,
    PoiChunk,
    Other,
}

pub struct UpgradeStatusTranslator;
impl UpgradeStatusTranslator {
    pub fn translate(status: UpgradeStatus, kind: Option<DataFixKind>) -> &'static str {
        use DataFixKind::*;
        use UpgradeStatus::*;
        match (status, kind) {
            (Failed, _) => "optimizeWorld.stage.failed",
            (Counting, _) | (_, None) => "optimizeWorld.stage.counting",
            (_, Some(Other)) => "optimizeWorld.stage.upgrading",
            (Upgrading, Some(Chunk)) => "optimizeWorld.stage.upgrading.chunks",
            (Upgrading, Some(EntityChunk)) => "optimizeWorld.stage.upgrading.entities",
            (Upgrading, Some(PoiChunk)) => "optimizeWorld.stage.upgrading.poi",
            (Finished, Some(Chunk)) => "optimizeWorld.stage.finished.chunks",
            (Finished, Some(EntityChunk)) => "optimizeWorld.stage.finished.entities",
            (Finished, Some(PoiChunk)) => "optimizeWorld.stage.finished.poi",
        }
    }
}
