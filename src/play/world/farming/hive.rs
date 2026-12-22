//! BeehiveBlock.useItemOn and the two dispenser harvest paths. Keep the
//! resident list untouched until the approved level reset is published.
use super::*;
use crate::registry::CollisionBox;
use actions::Decision;

pub(super) struct Harvest {
    pos: Pos,
    player: Option<i32>,
    smoked: bool,
}

impl Harvest {
    pub(super) fn release(self, sim: &mobs::Simulation, chunks: &mut Chunks) {
        // The block and drops are already committed. A failed release must
        // never report a failed harvest and allow a second bottle or tool use.
        if let Err(error) = sim.harvest_hive(chunks, self.pos, self.player, self.smoked) {
            eprintln!("Bee release at {:?} failed with {error}", self.pos);
        }
    }
}

fn lit(state: &BlockState) -> bool {
    (*state.name() == "minecraft:campfire" || *state.name() == "minecraft:soul_campfire")
        && state.property("lit").is_none_or(|v| *v == "true")
}

impl Patch<'_> {
    // CampfireBlock.isSmokeyPos uses a four-pixel-wide central post.
    // At the first obstruction only, even the next block can supply smoke.
    fn smokey(&self, [x, y, z]: Pos) -> bool {
        let post = CollisionBox {
            min: [0.375, 0., 0.375],
            max: [0.625, 1., 0.625],
        };
        for depth in 1..=5 {
            let Some(state) = self.block([x, y - depth, z]) else {
                return false;
            };
            if lit(&state) {
                return true;
            }
            let Some(meta) = self.registry.chunk_metadata(&state) else {
                return false;
            };
            if meta.collision.iter().any(|shape| post.intersects(shape)) {
                return self.block([x, y - depth - 1, z]).as_ref().is_some_and(lit);
            }
        }
        false
    }

    pub(super) fn take_honey(
        &mut self,
        pos @ [x, y, z]: Pos,
        old: &BlockState,
        actor: Option<i32>,
        drops: Vec<Item>,
    ) -> io::Result<bool> {
        let key = cell(pos);
        if !crate::chunk::Hive::is_hive(&old.name().to_string_lossy())
            || !old.property("honey_level").is_some_and(|v| *v == "5")
            || self.writing.contains(&key)
            || !self.sim.dimension.build_range().contains(&y)
            || self.block(pos).as_ref() != Some(old)
            || drops.iter().any(|s| {
                crate::menu::metadata(self.registry, s).is_err()
                    || s.map_post_processing().is_some()
            })
        {
            return Ok(false);
        }
        let smoked = actor.is_some() && self.smokey(pos);
        let next = old.clone().with_property("honey_level", "0");
        let Some(data) = self.terrain.get_mut(&key) else {
            return Ok(false);
        };
        if data.hive(x, y, z).is_err() || self.registry.block_id(&next).is_none() {
            return Ok(false);
        }
        let data = Arc::make_mut(data);
        let prior = data
            .set_block(x, y, z, next.clone())
            .map_err(io::Error::other)?;
        self.batch.notify_neighbors.push(self.batch.edits.len());
        self.batch.edits.push(Edit {
            pos,
            old: prior,
            new: next,
            revision: data.block_revision(),
            fire_delay: None,
            thawed: false,
        });
        self.drops.extend(
            drops
                .into_iter()
                .map(|item| (ground::Source::Block(pos), item)),
        );
        self.batch.harvest = Some(Harvest {
            pos,
            player: actor,
            smoked,
        });
        Ok(true)
    }
}

impl World {
    pub(in crate::play) fn harvest_hive(
        &self,
        view: &View,
        player: &roster::Slot,
        pos: Pos,
        expected: BlockState,
        hand: u32,
        tool: Item,
    ) -> io::Result<bool> {
        let key = cell(pos);
        if (self.copied() && !self.in_place_java())
            || !visible(view.center, key)
            || hand > 1
            || !matches!(
                tool.id.as_str(),
                "minecraft:shears" | "minecraft:glass_bottle"
            )
            || self
                .spawn_protection
                .as_ref()
                .is_some_and(|p| p.applies(pos, player.profile_id))
        {
            return Ok(false);
        }
        let uuid = player.profile_id;
        let id = player.id;
        let events = self.shear_block_events.clone();
        let owner = self.live.clone();
        self.apply_player_patch(view.center, vec![key], false, move |patch, chunks| {
            let Some(chunk) = patch.terrain.get(&key) else {
                return Ok(Decision::Return(false));
            };
            let [x, y, z] = pos;
            if patch.writing.contains(&key)
                || !owner.owns(key)
                || chunk.block(x, y, z) != Some(&expected)
                || chunk.hive(x, y, z).is_err()
                || !expected.property("honey_level").is_some_and(|v| *v == "5")
                || crate::menu::metadata(patch.registry, &tool).is_err()
                || !chunks[&key]
                    .effects
                    .recipients
                    .get()
                    .and_then(|p| p.get(uuid))
                    .is_some_and(|p| {
                        p.id() as i32 == id
                            && !p.is_retired()
                            && p.attached_chunk().is_some_and(|k| owner.owns(k))
                    })
            {
                return Ok(Decision::Return(false));
            }
            let mut drops = Vec::new();
            let shearing = tool.id == "minecraft:shears";
            if shearing {
                // minecraft:harvest/beehive is one unconditional set_count(3).
                drops.push(Item::new("honeycomb", 3)?);
                if let Some(callback) = events {
                    let Some(approved) = callback(ShearBlockEvent {
                        uuid,
                        pos,
                        hand,
                        tool,
                        drops,
                        chunk: chunk.clone(),
                        owner,
                    }) else {
                        return Ok(Decision::Return(false));
                    };
                    drops = approved;
                }
            }
            Ok(if patch.take_honey(pos, &expected, Some(id), drops)? {
                if shearing {
                    patch.batch.shearing.push((pos, Some(id)));
                }
                Decision::Publish(true)
            } else {
                Decision::Return(false)
            })
        })
    }
}
