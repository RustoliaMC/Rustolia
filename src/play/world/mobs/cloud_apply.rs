//! Filter the current five-tick application before changing the radius
//! or recording reapplication delays. Release the chunk lock before dispatch.
use super::*;

impl Simulation {
    pub(super) fn approve_cloud_targets(
        &self,
        chunks: &Chunks,
        pulse: CloudPulse<'_>,
        shooter: Option<[u8; 16]>,
        potion: Option<&str>,
        custom: Option<&[crate::brewing::Effect]>,
        targets: &mut Vec<i32>,
    ) {
        let Some(callback) = &self.cloud_apply_events else {
            return;
        };
        let cloud = pulse.source;
        let [x, _, z] = cloud.pos;
        let pos = ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4);
        let (Some(owner), Some(cell)) = (self.owner.upgrade(), chunks.get(&pos)) else {
            targets.clear();
            return;
        };
        if !owner.owns(pos)
            || !cell.editable
            || cell.copied
            || (potion.is_none() && custom.is_none())
        {
            targets.clear();
            return;
        }
        let chunk = cell.chunk.read().unwrap().clone();
        let approved = callback(CloudApplyEvent {
            cloud: CloudProposal {
                id: cloud.id,
                uuid: cloud.uuid,
                pos: cloud.pos,
            },
            age: cloud.age,
            radius: cloud.radius,
            shooter,
            dragon_breath: cloud.color == CloudSnapshot::DRAGON_BREATH,
            creeper: custom.is_some() && !pulse.custom_effects,
            custom_color: pulse.custom_color,
            potion: potion.unwrap_or_default().to_owned(),
            custom_effects: custom.unwrap_or_default().to_vec(),
            players: targets
                .iter()
                .copied()
                .filter(|&id| id < FIRST_ID)
                .collect(),
            chunk,
            owner,
        });
        filter_targets(targets, approved);
    }
}

fn filter_targets(targets: &mut Vec<i32>, approved: Option<Vec<i32>>) {
    let Some(mut approved) = approved else {
        targets.clear();
        return;
    };
    // Reject additions and duplicates. Leave mobs in their original relative
    // order and put the retained players back into the remaining player slots.
    let mut original: HashSet<_> = targets
        .iter()
        .copied()
        .filter(|&id| id < FIRST_ID)
        .collect();
    approved.retain(|id| original.remove(id));
    targets.retain(|id| !original.contains(id));
    for (slot, player) in targets
        .iter_mut()
        .filter(|id| **id < FIRST_ID)
        .zip(approved)
    {
        *slot = player;
    }
}

#[test]
fn cloud_target_edits_keep_mobs_and_never_duplicate_a_player() {
    let mut targets = vec![1, FIRST_ID, 2, 3, FIRST_ID + 1];
    filter_targets(&mut targets, Some(vec![3, 5, 3, FIRST_ID, 2]));
    assert_eq!(targets, [FIRST_ID, 3, 2, FIRST_ID + 1]);
    filter_targets(&mut targets, Some(vec![]));
    assert_eq!(targets, [FIRST_ID, FIRST_ID + 1]);
    filter_targets(&mut targets, None);
    assert!(targets.is_empty());
}
