use super::{FRAME, Frame, LiveAccess, ScopedFrame, animals::write_mob, dimensions, live_access};
use crate::commands::Dispatch;
use rustolia::play::{HitMob, WitchAction, WitchEvents};
use rustolia::player_data::Item;
use rustolia::registry::RegistrySnapshot;
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> WitchEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let mob = event.mob;
        if mob.kind != "minecraft:witch" || event.chunk.pos() != mob.pose.chunk() {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut data = vec![match event.action {
            WitchAction::Ready => 0,
            WitchAction::Consume => 1,
            WitchAction::Throw => 2,
        }];
        data.extend(event.entity.to_be_bytes());
        write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
        let item = event.potion;
        rustolia::menu::write_stack(&mut data, &live.registry, Some(&item)).ok()?;
        if let Some((id, target)) = event.target {
            data.extend(id.to_be_bytes());
            if let Some(other) = target {
                if !event.owner.owns(other.pose.chunk()) {
                    return None;
                }
                write_mob(
                    &live,
                    &mut data,
                    other.uuid,
                    other.kind,
                    other.pose,
                    other.health,
                )?;
            } else if !live.players.owns_entity(id)
                || i32::from(dimensions::code(live.players.dimension(id)?)) != frame.dimension()
            {
                return None;
            }
        }
        FRAME.set(Some(frame));
        let _frame = ScopedFrame;
        let reply = crate::commands::binary_exchange(callback, -1, 174, data)?;
        decode(&live.registry, item, &reply)
    })
}

fn decode(registry: &RegistrySnapshot, original: Item, reply: &[u8]) -> Option<Item> {
    // A nonempty delimited stack always includes the count, item ID and
    // two patch lengths. A lone byte is reserved for the unchanged case.
    if reply == [1] {
        return Some(original);
    }
    rustolia::menu::read_plugin_stacks(reply, 1, registry).ok()?.pop()?
}

/// Bit 2 in the impact header denotes a live ranged mob immediately following
/// the owner UUID. A retired shooter retains the normal UUID-only encoding.
pub(super) fn shooter(
    live: &LiveAccess,
    data: &mut Vec<u8>,
    owner: Option<[u8; 16]>,
    (id, mob): (i32, HitMob),
) -> Option<()> {
    if id <= 0
        || !matches!(
            mob.kind,
            "minecraft:witch"
                | "minecraft:snow_golem"
                | "minecraft:llama"
                | "minecraft:trader_llama"
        )
        || owner != Some(mob.uuid)
    {
        return None;
    }
    let flags = data.len().checked_sub(17)?;
    data[flags] |= 4;
    if matches!(mob.kind, "minecraft:llama" | "minecraft:trader_llama") {
        data[flags] |= 8;
    }
    data.extend(id.to_be_bytes());
    write_mob(live, data, mob.uuid, mob.kind, mob.pose, mob.health)
}

#[test]
fn witch_binary_reply_preserves_custom_only_bottles_and_rejects_trailing_bytes() -> std::io::Result<()> {
    use rustolia::nbt::Tag;
    let registry = RegistrySnapshot::load(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rustolia::registry::VANILLA_SNAPSHOT),
    )?;
    let byte_id = |table: &str, name: &str| {
        let id = registry.id(table, name).unwrap();
        assert!(id < 128);
        id as u8
    };
    let contents = byte_id("minecraft:data_component_type", "minecraft:potion_contents");
    let custom_name = byte_id("minecraft:data_component_type", "minecraft:custom_name");
    let speed = byte_id("minecraft:mob_effect", "minecraft:speed");
    for id in ["minecraft:potion", "minecraft:splash_potion"] {
        let mut original = Item::new(id, 1)?;
        original.set_potion("healing", &registry)?;
        assert_eq!(decode(&registry, original.clone(), &[1]), Some(original.clone()));
        assert!(decode(&registry, original.clone(), &[1, 0]).is_none());

        // PlayerInventoryView.stackPayload prefixes the whole body, then
        // delimits each added component separately. Start with the item ID.
        let mut bytes = vec![0];
        let plain = Item::new(id, 1)?;
        rustolia::menu::write_stack(&mut bytes, &registry, Some(&plain))?;
        bytes[0] = (bytes.len() - 1) as u8;
        assert_eq!(decode(&registry, original.clone(), &bytes), Some(plain));
        bytes.truncate(bytes.len() - 2);
        let bottle = [0, 1, 0, 1, 2, 3, 1, speed, 2, 90, 0, 1, 1, 0, 0];
        bytes.extend([2, 0, contents, bottle.len() as u8]);
        bytes.extend(bottle);
        bytes.extend([custom_name, 6, 8, 0, 3, b'K', b'e', b'y']);
        bytes[0] = (bytes.len() - 1) as u8;
        let edited = decode(&registry, original.clone(), &bytes).unwrap();
        assert_eq!(edited.id, id);
        assert_eq!(edited.custom_name().as_deref(), Some("Key"));
        let Some(Tag::Compound(fields)) = edited.components().get("minecraft:potion_contents") else {
            panic!("missing potion contents")
        };
        assert_eq!(fields.get("custom_color"), Some(&Tag::Int(0x010203)));
        let Some(Tag::List(effects)) = fields.get("custom_effects") else {
            panic!("missing custom effects")
        };
        assert_eq!(effects.len(), 1);
        bytes.push(0);
        assert!(decode(&registry, original, &bytes).is_none());
    }
    Ok(())
}
