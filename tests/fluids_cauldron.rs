use rustolia::chunk::BlockState;
use rustolia::chunk_wire::ChunkIds;
use rustolia::fluids::containers::{self, CauldronUse, Reason};
use rustolia::menu::{Inventory, read_patch};
use rustolia::player_data::Item;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::process::Command;

struct Trace<'a> {
    data: &'a [u8],
    registry: &'a RegistrySnapshot,
}

impl Trace<'_> {
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let (head, rest) = self.data.split_at(N);
        self.data = rest;
        head.try_into().unwrap()
    }

    fn int(&mut self) -> i32 {
        i32::from_be_bytes(self.bytes())
    }

    fn block(&mut self) -> BlockState {
        let state = self.registry.block_state(self.int() as u32).unwrap();
        state
            .pairs()
            .fold(BlockState::new(state.name.as_str()), |block, (k, v)| {
                block.with_property(k, v)
            })
    }

    fn stack(&mut self) -> Option<Item> {
        let id = self.int();
        if id == -1 {
            return None;
        }
        let name = self.registry.name("minecraft:item", id as u32).unwrap();
        let mut item = Item::new(name, self.int().try_into().unwrap()).unwrap();
        let size = self.int() as usize;
        let (patch, rest) = self.data.split_at(size);
        self.data = rest;
        assert!(
            read_patch(patch, self.registry, &mut item).unwrap(),
            "unsupported Java stack {name}"
        );
        Some(item)
    }

    fn inventory(&mut self) -> Inventory {
        std::array::from_fn(|_| self.stack())
    }

    fn status(&mut self) -> &str {
        let size = u16::from_be_bytes(self.bytes()) as usize;
        let (head, rest) = self.data.split_at(size);
        self.data = rest;
        std::str::from_utf8(head).unwrap()
    }
}

#[test]
#[ignore = "requires vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_cauldron_bucket_and_bottle_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cauldron");
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/fluids/trace.gradle",
        ":canvas-server:rustoliaCauldronTrace",
    ])
    .arg(format!("-PrustoliaCauldronPath={}", path.display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "cauldron trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let bytes = std::fs::read(path).unwrap();
    let mut java = Trace {
        data: &bytes,
        registry: &registry,
    };
    let count = java.int();
    // All eight states and six inventory layouts. Only buckets and
    // bottles need the extra combinations of five overhead blocks.
    // Each banner color has one- and three-layer designs, plus one plain control.
    assert_eq!(count, 8 * (5 * 9 + 25 + 16 * 2 + 1) * 6);
    let mut exchanges = 0;
    let mut armor_washes = 0;
    let mut box_washes = 0;
    let mut banner_washes = [[0; 2]; 2];
    let mut banner_merges = 0;
    let mut consumed = 0;
    let mut drops = 0;
    for index in 0..count {
        let clicked = java.block();
        let above = java.block();
        let creative = java.bytes::<1>() == [1];
        let selected = java.int() as usize;
        let slot = java.int() as usize;
        let mut inventory = java.inventory();
        let held = inventory[slot].as_ref().unwrap();
        let action = containers::cauldron(&registry, &clicked, held, Some(&above)).unwrap();
        let mut overflow = None;
        let (state, status, sound) = match action {
            CauldronUse::Pass => (clicked, "PASS", -1),
            CauldronUse::Consume => {
                consumed += 1;
                (clicked, "CONSUME", -1)
            }
            CauldronUse::Wash {
                reason,
                block,
                result,
            } => {
                let status = match reason {
                    Reason::ArmorWash => {
                        armor_washes += 1;
                        assert!(held.components().get("minecraft:dyed_color").is_some());
                        assert!(result.components().get("minecraft:dyed_color").is_none());
                        "ARMOR_WASH"
                    }
                    Reason::ShulkerWash => {
                        box_washes += 1;
                        "SHULKER_WASH"
                    }
                    Reason::BannerWash => {
                        let layers = held.banner_patterns().unwrap();
                        assert!(matches!(layers.len(), 1 | 3));
                        assert_eq!(layers[0].pattern, "minecraft:stripe_center");
                        assert_eq!(layers[0].color, "light_blue");
                        assert_eq!(result.id, held.id);
                        assert_eq!(result.count, 1);
                        assert_eq!(
                            result.banner_patterns().unwrap(),
                            layers[..layers.len() - 1]
                        );
                        banner_washes[usize::from(creative)][usize::from(layers.len() == 3)] += 1;
                        "BANNER_WASH"
                    }
                    _ => panic!("unexpected washing reason in case {index}"),
                };
                let merge = reason == Reason::BannerWash
                    && inventory[15]
                        .as_ref()
                        .is_some_and(|item| item.id == held.id);
                overflow = containers::wash_inventory(
                    &mut inventory,
                    slot,
                    selected,
                    reason,
                    result,
                    creative,
                    &registry,
                )
                .unwrap();
                if merge {
                    assert_eq!(inventory[15].as_ref().unwrap().count, 16, "case {index}");
                    banner_merges += 1;
                }
                (block, status, -1)
            }
            CauldronUse::Exchange {
                reason,
                sound,
                block,
                result,
            } => {
                exchanges += 1;
                overflow = containers::exchange(
                    &mut inventory,
                    slot,
                    selected,
                    Some(result),
                    creative,
                    &registry,
                )
                .unwrap();
                let status = match reason {
                    Reason::BucketFill => "BUCKET_FILL",
                    Reason::BucketEmpty => "BUCKET_EMPTY",
                    Reason::BottleFill => "BOTTLE_FILL",
                    Reason::BottleEmpty => "BOTTLE_EMPTY",
                    Reason::ArmorWash | Reason::ShulkerWash | Reason::BannerWash => {
                        panic!("wash emitted a sound")
                    }
                    Reason::NaturalFill | Reason::Extinguish => {
                        panic!("non-item cauldron exchange")
                    }
                };
                (block, status, sound as i32)
            }
        };
        assert_eq!(status, java.status(), "case {index} interaction");
        assert_eq!(sound, java.int(), "case {index} sound");
        assert_eq!(
            registry.block_id(&state).unwrap(),
            java.int() as u32,
            "case {index} state"
        );
        assert_eq!(inventory, java.inventory(), "case {index} slots");
        assert_eq!(overflow, java.stack(), "case {index} overflow");
        drops += usize::from(overflow.is_some());
    }
    assert!(java.data.is_empty());
    assert_eq!((exchanges, consumed, drops), (702, 288, 126));
    assert_eq!((armor_washes, box_washes), (108, 288));
    assert_eq!(banner_washes, [[144; 2]; 2]);
    assert_eq!(banner_merges, 192);
}
