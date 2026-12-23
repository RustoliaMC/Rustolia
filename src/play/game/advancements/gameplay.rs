//! Snapshots cross the region/connection boundary after gameplay commits.
use super::*;
use crate::{
    loot::CriterionActor,
    mobs::{DamageActor, LootPlayer, Mob},
    predicates::{damage::DamageSourceView, entity::EntityView},
    triggers::combat::Hurt,
};

#[derive(Clone)]
pub(in crate::play) enum Entity {
    Mob(Arc<Mob>),
    Player(Arc<LootPlayer>),
    Other(DamageActor),
}

impl Entity {
    pub(in crate::play) fn mob(mob: &Mob) -> Self {
        Self::Mob(Arc::new(mob.clone()))
    }

    pub(in crate::play) fn identity(id: i32, kind: &'static str, pos: [f64; 3]) -> Self {
        Self::Other(DamageActor { id, kind, pos })
    }

    fn view(&self) -> CriterionActor<'_> {
        match self {
            Self::Mob(mob) => CriterionActor::from_mob(mob),
            Self::Player(player) => CriterionActor::from_player(player),
            Self::Other(actor) => CriterionActor::new(*actor),
        }
    }
}

#[derive(Clone)]
pub(in crate::play) struct Source {
    pub cause: &'static str,
    pub attacker: Option<Entity>,
    pub projectile: Option<Entity>,
    pub direct: bool,
}

impl Source {
    fn with_view<T>(&self, run: impl FnOnce(DamageSourceView<'_>) -> T) -> T {
        let attacker = self.attacker.as_ref().map(Entity::view);
        let projectile = self.projectile.as_ref().map(Entity::view);
        let source_entity = attacker.as_ref().map(|actor| actor as &dyn EntityView);
        let cause = if self.cause.contains(':') {
            std::borrow::Cow::Borrowed(self.cause)
        } else {
            std::borrow::Cow::Owned(format!("minecraft:{}", self.cause))
        };
        run(DamageSourceView {
            damage_type: &cause,
            source_entity,
            direct_entity: if self.direct {
                source_entity
            } else {
                projectile.as_ref().map(|actor| actor as &dyn EntityView)
            },
            is_direct: self.direct,
        })
    }
}

#[derive(Clone, Copy)]
pub(in crate::play) struct Damage {
    pub dealt: f32,
    pub taken: f32,
    pub blocked: bool,
}

pub(in crate::play) enum OwnerEvent {
    Bred {
        parent: Entity,
        partner: Entity,
        child: Option<Entity>,
    },
    Hurt {
        victim: Entity,
        source: Source,
        damage: Damage,
    },
    Killed {
        victim: Entity,
        source: Source,
        near_catalyst: bool,
    },
    ArrowKilled {
        victims: Vec<Entity>,
        weapon: Option<Box<crate::player_data::Item>>,
    },
}

impl Player {
    pub(super) fn advance_gameplay(
        &mut self,
        session: &mut Session<'_>,
        event: OwnerEvent,
    ) -> io::Result<()> {
        match event {
            OwnerEvent::Bred {
                parent,
                partner,
                child,
            } => {
                let child = child.as_ref().map(Entity::view);
                self.advance_trigger(
                    session,
                    TriggerEvent::BredAnimals {
                        parent: &parent.view(),
                        partner: &partner.view(),
                        child: child.as_ref().map(|actor| actor as &dyn EntityView),
                    },
                )
            }
            OwnerEvent::Hurt {
                victim,
                source,
                damage,
            } => self.advance_hurt(session, Some(&victim), &source, damage),
            OwnerEvent::Killed {
                victim,
                source,
                near_catalyst,
            } => source.with_view(|source| {
                let entity = &victim.view();
                let event = if near_catalyst {
                    TriggerEvent::KillMobNearSculkCatalyst {
                        entity,
                        source: &source,
                    }
                } else {
                    TriggerEvent::PlayerKilledEntity {
                        entity,
                        source: &source,
                    }
                };
                self.advance_trigger(session, event)
            }),
            OwnerEvent::ArrowKilled { victims, weapon } => {
                let actors: Vec<_> = victims.iter().map(Entity::view).collect();
                let victims: Vec<&dyn EntityView> = actors
                    .iter()
                    .map(|actor| actor as &dyn EntityView)
                    .collect();
                if let Some(weapon) = weapon {
                    let prototype =
                        crate::loot::LootTables::item_components(session.registry, &weapon.id);
                    let components =
                        crate::components::SavedComponents::new(weapon.components(), &prototype);
                    self.advance_trigger(
                        session,
                        TriggerEvent::KilledByArrow {
                            victims: &victims,
                            weapon: Some(crate::predicates::item::ItemView {
                                id: &weapon.id,
                                count: i32::from(weapon.count),
                                components: &components,
                            }),
                        },
                    )
                } else {
                    self.advance_trigger(
                        session,
                        TriggerEvent::KilledByArrow {
                            victims: &victims,
                            weapon: None,
                        },
                    )
                }
            }
        }
    }

    pub(in crate::play::game) fn advance_hurt(
        &mut self,
        session: &mut Session<'_>,
        victim: Option<&Entity>,
        source: &Source,
        damage: Damage,
    ) -> io::Result<()> {
        source.with_view(|source| {
            let hurt = Hurt {
                source,
                original_damage: damage.dealt,
                actual_damage: damage.taken,
                blocked: damage.blocked,
            };
            if let Some(victim) = victim {
                self.advance_trigger(
                    session,
                    TriggerEvent::PlayerHurtEntity {
                        victim: &victim.view(),
                        hurt: &hurt,
                    },
                )
            } else {
                self.advance_trigger(session, TriggerEvent::EntityHurtPlayer { hurt: &hurt })
            }
        })
    }

    pub(in crate::play::game) fn advance_killed_by(
        &mut self,
        session: &mut Session<'_>,
        attacker: &Entity,
        source: &Source,
    ) -> io::Result<()> {
        source.with_view(|source| {
            self.advance_trigger(
                session,
                TriggerEvent::EntityKilledPlayer {
                    entity: &attacker.view(),
                    source: &source,
                },
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entity(kind: &str) -> serde_json::Value {
        json!({"type": "minecraft:entity_properties", "entity": "this",
            "predicate": {"minecraft:entity_type": kind}})
    }

    fn install(
        player: &mut Player,
        session: &Session<'_>,
        criteria: &[(&str, serde_json::Value)],
    ) -> io::Result<Arc<LiveProgress>> {
        let root = tempfile::tempdir()?;
        let pack = root.path().join("datapacks/criteria");
        let definitions = pack.join("data/test/advancement");
        std::fs::create_dir_all(&definitions)?;
        std::fs::write(
            pack.join("pack.mcmeta"),
            r#"{"pack":{"description":"Gameplay criteria","min_format":[121,0],"max_format":[121,1]}}"#,
        )?;
        for (name, criterion) in criteria {
            std::fs::write(
                definitions.join(format!("{name}.json")),
                serde_json::to_vec(&json!({"criteria": {"test": criterion}}))?,
            )?;
        }
        let packs = crate::datapack::DataPackOverlay::discover(root.path(), &[], &[])?;
        let tree =
            Arc::new(Advancements::default().with_datapacks(&packs.overlay, session.registry));
        assert_eq!(tree.definitions().count(), criteria.len());
        let live = Arc::new(LiveProgress {
            tree: tree.clone(),
            state: Default::default(),
            events: None,
            revoke_events: None,
        });
        player.advancements = Some(Progress {
            tree,
            live: live.clone(),
            selected: None,
            entered_nether: None,
            structure: None,
        });
        Ok(live)
    }

    #[test]
    fn breeding_credit_preserves_unordered_parents_and_requires_a_predicated_child()
    -> io::Result<()> {
        use crate::mobs::Kind;
        crate::play::game::containers::with_menu_session(
            &PlaySettings::default(),
            |player, session| {
                let horse = entity("minecraft:horse");
                let donkey = entity("minecraft:donkey");
                let live = install(
                    player,
                    session,
                    &[
                        (
                            "parents",
                            json!({"trigger": "minecraft:bred_animals",
                    "conditions": {"parent": donkey, "partner": horse}}),
                        ),
                        (
                            "child",
                            json!({"trigger": "minecraft:bred_animals",
                    "conditions": {"child": entity("minecraft:mule")}}),
                        ),
                        (
                            "wrong_child",
                            json!({"trigger": "minecraft:bred_animals",
                    "conditions": {"child": entity("minecraft:horse")}}),
                        ),
                    ],
                )?;
                let make = |id, kind| Mob::new(id, kind, Default::default(), false);
                let (horse, donkey, mule) = (
                    make(2, Kind::Horse)?,
                    make(3, Kind::Donkey)?,
                    make(4, Kind::Mule)?,
                );
                let players = session.slot.roster.entities_for(session.world.dimension());
                let id = session.slot.id;
                let uuid = session.slot.profile_id;
                players.credit_breeding(id, [0; 16], &horse, &donkey, Some(&mule));
                player.advance_owner_events(session)?;
                assert!(!live.snapshot("test:child").unwrap().0);

                players.credit_breeding(id, uuid, &horse, &donkey, None);
                player.advance_owner_events(session)?;
                assert!(live.snapshot("test:parents").unwrap().0);
                assert!(!live.snapshot("test:child").unwrap().0);

                players.credit_breeding(id, uuid, &horse, &donkey, Some(&mule));
                player.advance_owner_events(session)?;
                assert!(live.snapshot("test:child").unwrap().0);
                assert!(!live.snapshot("test:wrong_child").unwrap().0);
                Ok(())
            },
        )
    }

    #[test]
    fn mob_damage_veto_and_lethal_hit_gate_player_combat_criteria() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::assets_path::resolve(
            crate::registry::VANILLA_SNAPSHOT,
        ))?);
        let settings = PlaySettings {
            mob_damage_events: Some(Arc::new(|hit| (hit.amount > 1.).then_some(hit.amount))),
            ..Default::default()
        };
        let (mut world, executor) = World::configured(root.path(), &settings)?;
        world.registry = Some(registry.clone());
        let roster = Roster::default();
        world.effects.attach(roster.entities())?;
        world.install_ground(
            root.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        let time = time::Time::start(root.path(), &registry, &world, None)?;
        world.time = Some(time.clone());
        world.install_mobs(
            root.path(),
            registry.clone(),
            roster.entities(),
            &settings,
            false,
        )?;
        let profile = Profile {
            id: [17; 16],
            name: "CombatTest".into(),
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let (view, _) = world.watch(CENTER)?;
        world
            .live
            .control(CENTER)
            .unwrap()
            .post(crate::tick::Action::Pause)
            .unwrap();
        slot.move_to(CENTER)?;
        let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        let mut player = Player::default();
        player.pose.pos = [47.5, 64., 40.5];
        session.publish(&player);
        let live = install(
            &mut player,
            &session,
            &[
                (
                    "hit_cow",
                    json!({"trigger": "minecraft:player_hurt_entity", "conditions": {
                        "entity": entity("minecraft:cow"),
                        "damage": {"type": {"source_entity": {"minecraft:entity_type": "minecraft:player"}}}
                    }}),
                ),
                (
                    "kill_cow",
                    json!({"trigger": "minecraft:player_killed_entity", "conditions": {
                        "entity": entity("minecraft:cow"),
                        "killing_blow": {"is_direct": true}
                    }}),
                ),
                (
                    "kill_pig",
                    json!({"trigger": "minecraft:player_killed_entity", "conditions": {
                        "entity": entity("minecraft:pig")
                    }}),
                ),
            ],
        )?;
        let cow = world.summon(&session.view, "minecraft:cow", [47.5, 64., 42.5])?;
        let hit = |damage| world::Hit {
            player: slot.id,
            uuid: slot.profile_id,
            entity: cow,
            eye: [47.5, 65.62, 40.5],
            damage,
            reach: 3.,
            knockback: [0.; 2],
            sweep: None,
            critical: false,
            cooled: 1.,
            disable_shield: false,
        };
        assert!(
            world
                .hit_mob_with_weapon(&session.view, hit(1.), "minecraft:player_attack", 0, 0)?
                .is_none()
        );
        player.advance_owner_events(&mut session)?;
        assert!(!live.snapshot("test:hit_cow").unwrap().0);
        assert!(
            world
                .hit_mob_with_weapon(&session.view, hit(30.), "minecraft:player_attack", 0, 0)?
                .unwrap()
                .0
                .hurt
        );
        player.advance_owner_events(&mut session)?;
        assert!(live.snapshot("test:hit_cow").unwrap().0);
        assert!(live.snapshot("test:kill_cow").unwrap().0);
        assert!(!live.snapshot("test:kill_pig").unwrap().0);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn accepted_player_damage_checks_amount_and_direct_source() -> io::Result<()> {
        crate::play::game::containers::with_menu_session(
            &PlaySettings::default(),
            |player, session| {
                let live = install(
                    player,
                    session,
                    &[
                        (
                            "matching",
                            json!({"trigger": "minecraft:entity_hurt_player",
                    "conditions": {"damage": {"dealt": {"min": 2}, "taken": {"min": 2},
                        "blocked": false, "type": {"is_direct": true}}}}),
                        ),
                        (
                            "projectile",
                            json!({"trigger": "minecraft:entity_hurt_player",
                    "conditions": {"damage": {"type": {"is_direct": false}}}}),
                        ),
                    ],
                )?;
                player.client_load.confirm();
                player.abilities.change_mode(GameMode::Survival, true);
                let health = player.life.state.health;
                player.hurt(session, "generic", 1.)?;
                assert_eq!(player.life.state.health, health - 1.);
                assert!(!live.snapshot("test:matching").unwrap().0);
                player.hurt(session, "generic", 3.)?;
                assert_eq!(player.life.state.health, health - 3.);
                assert!(live.snapshot("test:matching").unwrap().0);
                assert!(!live.snapshot("test:projectile").unwrap().0);
                Ok(())
            },
        )
    }
}
