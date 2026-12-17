//! Player activation over two downward columns. The frozen reference
//! comes from four stock squares including chunk (1026,1023).

use super::{Arrival, Tag, io, player_round_trip};
use rustolia::chunk::ChunkData;

#[test]
#[ignore = "requires local 26.3 registry and structure-free terrain inputs"]
fn frozen_bubble_columns_survive_player_edit_and_reload() -> io::Result<()> {
    let output = std::env::var_os("CRABGEN_BUBBLE_CAPTURE_263").map(std::path::PathBuf::from);
    player_round_trip(Arrival::Bubbles, output.as_deref())
}

pub(super) fn verify(chunk: &ChunkData) {
    let pos = Arrival::Bubbles.center();
    assert_eq!(chunk.pos(), pos);
    for (z, top) in [(16373, 33), (16374, 32)] {
        for y in 31..=top {
            let actual = chunk.block(16419, y, z).unwrap();
            assert_eq!(*actual.name(), "minecraft:bubble_column");
            // Named palette entries resolve to the stock default drag=true.
            assert!(actual.property("drag").is_none_or(|value| *value == "true"));
        }
    }
    let fields = chunk.to_nbt();
    assert_eq!(
        fields.get("PostProcessing"),
        Some(&Tag::List(vec![Tag::List(vec![]); 24]))
    );
    assert_eq!(chunk.block_ticks().unwrap(), []);
    let expected = [
        [2, 31, 5],
        [4, 31, 5],
        [3, 31, 6],
        [3, 32, 5],
        [2, 32, 5],
        [4, 32, 5],
        [3, 32, 4],
        [3, 32, 6],
        [3, 31, 5],
        [3, 33, 5],
        [2, 33, 5],
        [4, 33, 5],
        [3, 33, 4],
        [2, 31, 6],
        [4, 31, 6],
        [3, 31, 7],
        [2, 32, 6],
        [4, 32, 6],
        [3, 32, 7],
    ]
    .map(|[x, y, z]| {
        Tag::Compound(
            [
                ("i", Tag::String("minecraft:water".into())),
                ("x", Tag::Int(pos.x * 16 + x)),
                ("y", Tag::Int(y)),
                ("z", Tag::Int(pos.z * 16 + z)),
                ("t", Tag::Int(5)),
                ("p", Tag::Int(0)),
            ]
            .into_iter()
            .collect(),
        )
    });
    assert_eq!(chunk.fluid_ticks().unwrap(), expected);
}
