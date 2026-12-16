//! Live potion snapshots and owner-checked plugin edits.
use rustolia::{
    effects::{Details, Kind},
    play::PluginBlockError,
    registry::RegistrySnapshot,
};

const REGISTRY: &str = "minecraft:mob_effect";
pub(crate) type Visit = extern "C" fn(i32, i32, i32);
pub(crate) type Decide = extern "C" fn(i32, i32) -> i32;

fn kind(registry: &RegistrySnapshot, id: i32) -> Option<Kind> {
    Kind::lookup(registry.name(REGISTRY, id.try_into().ok()?)?)
}

fn pack(details: Details) -> i32 {
    i32::from(details.amplifier)
        | (i32::from(details.ambient) << 8)
        | (i32::from(details.visible) << 9)
        | (i32::from(details.icon) << 10)
}

pub(crate) fn read(id: i32, effect_id: i32, visit: Visit) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let effects = live.players.plugin_effects(id)?;
    if effect_id == -1 {
        for effect in effects.iter() {
            let effect_id = live.registry.id(REGISTRY, effect.kind.name())?;
            for &details in effect.layers().iter().rev() {
                visit(effect_id as i32, details.duration, pack(details));
            }
        }
    } else if let Some(effect) = effects.get(kind(&live.registry, effect_id)?) {
        for &details in effect.layers().iter().rev() {
            visit(effect_id, details.duration, pack(details));
        }
    }
    Some(0)
}

#[derive(Clone, Copy)]
enum Edit {
    Add(Details),
    Remove,
    Clear,
}

impl Edit {
    fn decode(op: i32, effect_id: i32, duration: i32, packed: i32) -> Option<Self> {
        match (op, effect_id, duration, packed) {
            (0, 0.., -1 | 1.., 0..=0x7ff) => Some(Self::Add(Details {
                duration,
                amplifier: packed as u8,
                ambient: packed & 0x100 != 0,
                visible: packed & 0x200 != 0,
                icon: packed & 0x400 != 0,
            })),
            (1, 0.., 0, 0) => Some(Self::Remove),
            (2, -1, 0, 0) => Some(Self::Clear),
            _ => None,
        }
    }
}

pub(crate) fn edit(
    id: i32,
    op: i32,
    effect_id: i32,
    duration: i32,
    packed: i32,
    decide: Decide,
) -> Option<i32> {
    let edit = Edit::decode(op, effect_id, duration, packed)?;
    let live = crate::plugins::live_access()?;
    let result = (|| {
        use PluginBlockError::Unavailable;
        live.players.check_plugin_owner(id)?;
        let change = |kind: Kind, effect_id, next, removal_action| {
            live.players
                .plugin_change_effect(id, kind, next, |old, will_override| {
                    let action = match (old, next) {
                        (_, None) => removal_action,
                        (Some(_), Some(_)) => 1,
                        (None, Some(_)) => 0,
                    };
                    match decide(effect_id, action | (i32::from(will_override) << 2)) {
                        0 => Some(false),
                        1 => Some(true),
                        _ => None,
                    }
                })
        };
        match edit {
            Edit::Add(details) => change(
                kind(&live.registry, effect_id).ok_or(Unavailable)?,
                effect_id,
                Some(details),
                0,
            ),
            Edit::Remove => change(
                kind(&live.registry, effect_id).ok_or(Unavailable)?,
                effect_id,
                None,
                2,
            ),
            Edit::Clear => {
                let effects = live.players.plugin_effects(id).ok_or(Unavailable)?;
                let mut removed = false;
                for effect in effects.iter() {
                    let effect_id = live
                        .registry
                        .id(REGISTRY, effect.kind.name())
                        .ok_or(Unavailable)?;
                    removed |= change(effect.kind, effect_id as i32, None, 3)?;
                }
                Ok(removed)
            }
        }
    })();
    match result {
        Ok(changed) => Some(i32::from(changed)),
        Err(PluginBlockError::WrongOwner) => Some(-2),
        Err(PluginBlockError::Unavailable) => None,
    }
}
