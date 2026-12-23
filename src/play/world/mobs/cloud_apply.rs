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
        tuning: CloudTuning,
        particle: Option<Vec<u8>>,
        targets: &mut Vec<i32>,
    ) -> Option<CloudApplyReply> {
        let Some(callback) = &self.cloud_apply_events else {
            return None;
        };
        let cloud = pulse.source;
        let [x, _, z] = cloud.pos;
        let pos = ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4);
        let (Some(owner), Some(cell)) = (self.owner.upgrade(), chunks.get(&pos)) else {
            targets.clear();
            return None;
        };
        if !owner.owns(pos)
            || !cell.editable
            || cell.copied
            || (potion.is_none() && custom.is_none())
        {
            targets.clear();
            return None;
        }
        let chunk = cell.chunk.read().unwrap().clone();
        let approved = callback(CloudApplyEvent {
            cloud: CloudProposal {
                id: cloud.id,
                uuid: cloud.uuid,
                pos: cloud.pos,
            },
            age: cloud.age,
            tuning,
            particle,
            shooter,
            dragon_breath: cloud.color == CloudSnapshot::DRAGON_BREATH,
            creeper: custom.is_some() && !pulse.custom_effects,
            custom_color: pulse.custom_color,
            potion: potion.unwrap_or_default().to_owned(),
            custom_effects: custom.unwrap_or_default().to_vec(),
            targets: targets.iter().copied().take(256).collect(),
            chunk,
            owner,
        });
        targets.clear();
        if let Some(reply) = &approved
            && !reply.cancelled && !reply.removed
        {
            targets.extend(unique_cloud_targets(&reply.targets));
        }
        approved
    }
}

fn unique_cloud_targets(targets: &[i32]) -> impl Iterator<Item = i32> {
    let mut seen = HashSet::new();
    targets.iter().copied().take(256).filter(move |id| *id > 0 && seen.insert(*id))
}

#[test]
fn cloud_target_edits_reorder_and_accept_additions_once() {
    let targets = [3, FIRST_ID, 2, FIRST_ID + 1, 3, 0];
    assert_eq!(
        unique_cloud_targets(&targets).collect::<Vec<_>>(),
        [3, FIRST_ID, 2, FIRST_ID + 1]
    );
}
