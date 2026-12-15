//! An attachment can be a picked object, a collision target, or a
//! break-event victim. Use the same image of the entity in every path.
use super::{Frame, LiveAccess, dimensions, live_access};
use crate::commands::Dispatch;
use rustolia::play::{DecorationEvents, DecorationTarget};
use std::sync::Arc;

pub(super) fn target(
    data: &mut Vec<u8>,
    live: &LiveAccess,
    target: &DecorationTarget,
) -> Option<()> {
    if target.entity <= 0 || target.face > 5 || target.rotation > 7 {
        return None;
    }
    data.extend(target.entity.to_be_bytes());
    // Same UUID and type prefix as write_mob lets ProjectileHitEvent
    // select the correct adapter before parsing variable-length items.
    data.extend(target.uuid);
    data.extend(
        live.registry
            .id("minecraft:entity_type", target.kind)?
            .to_be_bytes(),
    );
    for value in target.pose.pos.into_iter().chain(target.pose.motion) {
        data.extend(value.to_be_bytes());
    }
    for angle in target.pose.rotation {
        data.extend(angle.to_be_bytes());
    }
    for axis in target.pos {
        data.extend(axis.to_be_bytes());
    }
    data.extend([target.face, target.rotation]);
    let variant = target.variant.as_deref().unwrap_or_default();
    if !variant.is_ascii() || variant.len() > 32767 {
        return None;
    }
    data.extend((variant.len() as u16).to_be_bytes());
    data.extend(variant.as_bytes());
    rustolia::menu::write_stack(data, &live.registry, target.displayed.as_ref()).ok()?;
    rustolia::menu::write_stack(data, &live.registry, Some(&target.stack)).ok()
}

pub(super) fn provider(callback: Dispatch) -> DecorationEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !event.owner.owns(event.pose.chunk())
            || !frame.captures(event.pos)
            || event.hand > 1
            || !event.damage.is_finite()
            || !matches!(event.action, 0..=4 | 6 | 7)
            || (event.action == 4) != event.projectile.is_some()
        {
            return None;
        }
        if event.action <= 1
            && (!live.players.owns_entity(event.player)
                || i32::from(dimensions::code(live.players.dimension(event.player)?))
                    != frame.dimension())
        {
            return None;
        }
        let mut attachment = DecorationTarget {
            entity: event.entity,
            uuid: event.uuid,
            kind: event.kind,
            pos: event.pos,
            face: event.face,
            pose: event.pose,
            stack: event.stack,
            displayed: event.displayed,
            rotation: event.rotation,
            variant: event.variant,
        };
        let (sender, mut data, tag) = if let Some(shot) = event.projectile {
            if !Arc::ptr_eq(&event.owner, &shot.owner) {
                return None;
            }
            let (shooter, data, tag) = super::environment::projectile(&live, *shot)?;
            (shooter, data, Some(tag))
        } else {
            (
                if event.action < 2 { event.player } else { -1 },
                Vec::new(),
                None,
            )
        };
        data.extend([event.action, event.hand]);
        data.extend(event.damage.to_be_bytes());
        target(&mut data, &live, &attachment)?;
        let action = if let Some(tag) = tag {
            data.push(tag);
            199
        } else {
            198
        };
        let answer = frame.event_reply(&live.players, callback, sender, action, data)?;
        if answer == "allow" {
            return Some(attachment.displayed);
        }
        if event.action != 4 || attachment.displayed.is_none() {
            return None;
        }
        live.apply_item(
            &mut attachment.displayed,
            answer.strip_prefix("item ")?.parse().ok()?,
        )?;
        if let Some(stack) = attachment.displayed.as_mut() {
            stack.count = 1;
        }
        Some(attachment.displayed)
    })
}
