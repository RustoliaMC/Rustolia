//! Prepare all changes before committing a death. In particular a cancelled
//! PlayerDeathEvent must leave the open menu, drops and load timer alone.

use super::*;
use crate::experience::OrbOrigin;
use crate::gamerules::GameRules;
use crate::menu::Inventory;
use crate::player_data::RespawnExperience;
use std::collections::HashSet;
use time::teams::Teams;

pub(super) struct DeathMessages {
    pub broadcast: String,
    pub screen: String,
}

/// ServerPlayer.die chooses a system-chat audience after PlayerDeathEvent.
/// PlayerList.broadcastSystemToTeam uses a case-insensitive login lookup,
/// while broadcastSystemToAllExceptTeam compares exact scoreboard teams.
pub(super) fn recipients<'a>(teams: &'a Teams, victim: &str) -> impl Fn(&str) -> bool + 'a {
    let team = teams.by_member(victim);
    let teammates: HashSet<_> = team
        .filter(|t| t.death_message == 2)
        .into_iter()
        .flat_map(|t| t.players.iter().map(|name| name.to_lowercase()))
        .collect();
    move |name| {
        let Some(team) = team else { return true };
        match team.death_message {
            0 => true,
            2 => teammates.contains(&name.to_lowercase()),
            3 => teams
                .by_member(name)
                .is_none_or(|other| other.name != team.name),
            _ => false,
        }
    }
}

fn description(cause: &str) -> &'static str {
    match cause {
        "lightning_bolt" => "was struck by lightning",
        "explosion" => "blew up",
        "fireworks" => "went off with a bang",
        "fireball" => "was fireballed by Blaze",
        "wind_charge" => "was slain by Wind Charge",
        "unattributed_fireball" => "was burned by a projectile",
        "bad_respawn_point" => "was killed by [Intentional Game Design]",
        "starve" => "starved to death",
        "wither" => "withered away",
        "magic" | "indirect_magic" => "was killed by magic",
        "mob_attack" => "was slain by Zombie",
        "sting" => "was stung to death by Bee",
        "mob_projectile" => "was slain by Shulker",
        "freeze" => "froze to death",
        "sweet_berry_bush" => "was poked to death by a sweet berry bush",
        "fall" => "fell from a high place",
        "fly_into_wall" => "experienced kinetic energy",
        "falling_stalactite" => "was skewered by a falling stalactite",
        "ender_pearl" => "hit the ground too hard",
        "drown" => "drowned",
        "lava" => "tried to swim in lava",
        "on_fire" => "burned to death",
        "in_fire" | "campfire" => "went up in flames",
        "hot_floor" => "discovered the floor was lava",
        "in_wall" => "suffocated in a wall",
        "out_of_world" => "fell out of the world",
        "generic_kill" => "was killed",
        "cramming" => "was squished too much",
        "outside_border" => "left the confines of this world",
        "dry_out" => "died from dehydration",
        "stalagmite" => "was impaled on a stalagmite",
        "falling_anvil" => "was squashed by a falling anvil",
        "falling_block" => "was squashed by a falling block",
        "cactus" => "was pricked to death",
        _ => "died",
    }
}

// Consume exactly one equal stack per retained slot. The list is independent
// of the drops list, matching ServerPlayer.shouldKeepDeathEventItem.
fn retain_slots(inventory: &mut Inventory, keep: &mut Vec<Item>) {
    for slot in inventory {
        let Some(item) = slot else { continue };
        if item.enchantment("vanishing_curse") == 0
            && let Some(i) = keep.iter().position(|other| other == item)
        {
            keep.remove(i);
        } else {
            *slot = None;
        }
    }
}

impl Player {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_death(
        &mut self,
        session: &mut Session<'_>,
        cause: &'static str,
        rules: GameRules,
        attacker: Option<(i32, &str)>,
        anchor: Option<([i32; 3], u32)>,
        falling: Option<controls::FallingSource>,
        crystal: Option<controls::CrystalSource>,
        creeper: Option<controls::CreeperSource>,
        tnt: Option<crate::play::TntSource>,
        firework: Option<&FireworkSource>,
        fireball: Option<&world::FireballHit>,
        wind: Option<&crate::play::WindContact>,
        fangs: Option<(i32, [u8; 16], crate::auxiliary::EntityPose)>,
        spit: Option<(i32, [u8; 16], crate::auxiliary::EntityPose)>,
        arrow: Option<&crate::play::ArrowSource>,
        lightning: Option<crate::play::LightningSource>,
        bee: Option<(i32, crate::play::HitMob)>,
        command: Option<crate::play::CommandDamageSource>,
    ) -> io::Result<Option<DeathMessages>> {
        let (mut inventory, mut drops) = self.death_inventory(session.registry)?;
        let keep = rules.keep_inventory || self.abilities.mode == GameMode::Spectator;
        if !keep {
            drops.extend(inventory.iter().flatten().cloned());
            drops.retain(|item| item.enchantment("vanishing_curse") == 0);
        }
        let max_health = self.max_health();
        let guardian = bee.as_ref().and_then(|(_, mob)| match mob.kind {
            "minecraft:guardian" => Some("Guardian"),
            "minecraft:evoker" => Some("Evoker"),
            "minecraft:elder_guardian" => Some("Elder Guardian"),
            "minecraft:warden" => Some("Warden"),
            _ => None,
        });
        let mut death = PlayerDeath {
            command,
            cause,
            attacker: attacker.map(|(id, _)| id),
            anchor,
            falling,
            crystal,
            creeper,
            tnt,
            firework: firework.cloned(),
            fireball: fireball.cloned(),
            wind: wind.cloned(),
            fangs,
            spit,
            arrow: arrow.cloned(),
            bee,
            lightning,
            revive_health: max_health,
            keep_inventory: keep,
            drops,
            items_to_keep: Vec::new(),
            keep_level: keep,
            drop_experience: true,
            dropped_exp: if keep {
                0
            } else {
                self.experience.level.saturating_mul(7).min(100)
            },
            new_level: 0,
            new_total_exp: 0,
            new_exp: 0,
            show_death_messages: rules.show_death_messages,
            message: match attacker {
                _ if cause == "fall" => self
                    .life
                    .combat
                    .fall_message(session, self.life.kill_credit(session.slot, session.world)),
                Some((_, name)) if cause == "fireball" => {
                    format!("{} was fireballed by {name}", session.slot.name)
                }
                Some((_, name)) if cause == "trident" => {
                    format!("{} was impaled by {name}", session.slot.name)
                }
                Some((_, name)) if cause == "arrow" => {
                    format!("{} was shot by {name}", session.slot.name)
                }
                Some((_, name)) if cause == "fireworks" => {
                    format!(
                        "{} went off with a bang while fighting {name}",
                        session.slot.name
                    )
                }
                Some((_, name)) if cause == "player_explosion" => {
                    format!("{} was blown up by {name}", session.slot.name)
                }
                Some((_, name)) if cause == "indirect_magic" => {
                    format!("{} was killed by {name} using magic", session.slot.name)
                }
                Some((_, name)) => format!("{} was slain by {name}", session.slot.name),
                None if let Some(name) = guardian => match cause {
                    "sonic_boom" => format!(
                        "{} was obliterated by a sonically-charged shriek",
                        session.slot.name
                    ),
                    "indirect_magic" => {
                        format!("{} was killed by {name} using magic", session.slot.name)
                    }
                    "thorns" => format!(
                        "{} was killed while trying to hurt {name}",
                        session.slot.name
                    ),
                    _ => format!("{} was slain by {name}", session.slot.name),
                },
                None if cause == "trident" => {
                    let source = if arrow.is_some_and(|shot| shot.shooter_mob.is_some()) {
                        "Drowned"
                    } else {
                        "Trident"
                    };
                    format!("{} was impaled by {source}", session.slot.name)
                }
                None if let Some(hit) = arrow => {
                    let name = if hit.shooter_mob.is_none() {
                        "Arrow"
                    } else if hit.parched {
                        "Parched"
                    } else if hit.bogged {
                        "Bogged"
                    } else if hit.stray {
                        "Stray"
                    } else {
                        "Skeleton"
                    };
                    format!("{} was shot by {name}", session.slot.name)
                }
                None if creeper.is_some() => {
                    format!("{} was blown up by Creeper", session.slot.name)
                }
                None if let Some(hit) = fireball
                    .filter(|h| (h.spawn || h.wither.is_some()) && h.shooter_mob.is_some()) =>
                {
                    let action = if hit.explosion {
                        "blown up"
                    } else {
                        "shot by a skull"
                    };
                    format!("{} was {action} by Wither", session.slot.name)
                }
                None if let Some(hit) =
                    fireball.filter(|h| h.power.is_some() && h.shooter_mob.is_some()) =>
                {
                    let action = if hit.explosion {
                        "blown up"
                    } else {
                        "fireballed"
                    };
                    format!("{} was {action} by Ghast", session.slot.name)
                }
                None => {
                    let mut message = format!("{} {}", session.slot.name, description(cause));
                    // Teleportation reset the fall distance before damage.
                    // DamageSource uses death.attack.fall[.player] here.
                    if cause == "ender_pearl"
                        && let Some(killer) = self.life.kill_credit(session.slot, session.world)
                    {
                        message.push_str(" while trying to escape ");
                        message.push_str(&killer);
                    }
                    message
                }
            },
            screen_override: None,
        };
        if session.controls.is_some() {
            let reply = self.life_event(session, PlayerControl::Death(Box::new(death.clone())))?;
            if let Some(edited) = reply.death {
                death = *edited;
            }
            if reply.cancelled {
                self.life.state.health =
                    if death.revive_health > 0. && death.revive_health <= max_health {
                        death.revive_health
                    } else {
                        max_health
                    };
                session.refresh(self)?;
                return Ok(None);
            }
        }

        // ServerPlayer.die emits this only after Paper's cancellation check
        // and before retiring the player as an active entity on the owner.
        session
            .world
            .player_game_event(session.slot.id, self.pose.pos, "minecraft:entity_die")?;
        if !death.keep_inventory {
            retain_slots(&mut inventory, &mut death.items_to_keep);
            for item in death.items_to_keep {
                // Like Bukkit Inventory.addItem, extra gifts use storage slots.
                crate::drops::give(&item, &mut inventory, self.selected, session.registry)?;
            }
        }
        self.client_load.died();
        session.slot.set_mob_active(false);
        if rules.forgive_dead_players {
            session.world.forgive_neutral_mobs(
                session.view.center,
                self.pose.pos,
                session.slot.profile_id,
            )?;
        }
        self.cancel_use(session)?;
        self.life.exposure.fire = 0;
        self.life.exposure.frozen = 0;
        self.mining = None;
        self.life.previous_death = Some((
            session.world.dimension().id().into(),
            self.pose.pos.map(|n| n.floor() as i32),
        ));
        self.inventory = inventory;
        // CraftPlayer stores these independently from current XP so a
        // death-screen disconnect cannot lose or prematurely apply edits.
        self.life.respawn_experience = RespawnExperience {
            keep_level: death.keep_level,
            new_level: death.new_level,
            new_total_exp: death.new_total_exp,
            new_exp: death.new_exp,
        };
        // ServerPlayer.die emits ENTITY_DIE after cancellation. A catalyst
        // asks for getBaseExperienceReward, independently of event edits to
        // expToDrop, then skipDropExperience clears any pending orb award.
        let captured = session.world.player_bloom(
            &session.view,
            self.pose.pos,
            if keep {
                0
            } else {
                self.experience.level.saturating_mul(7).min(100)
            },
            self.life
                .last_hurt_by_player
                .map(|(uuid, _)| uuid)
                .filter(|uuid| *uuid != session.slot.profile_id),
        )?;
        if !captured && death.drop_experience && death.dropped_exp > 0 && self.pose.pos[1] >= -64. {
            session.world.award_experience(
                &session.view,
                self.pose.pos,
                vec![death.dropped_exp],
                OrbOrigin::PlayerDeath(session.slot.profile_id),
            )?;
        }
        self.release_openers(session)?;
        self.ender.close();
        self.menus = Default::default();
        if !death.drops.is_empty() && self.pose.pos[1] >= -64. {
            session.world.drop_stacks(
                &session.view,
                Some(session.slot),
                world::ground::Source::PlayerDeath(self.thrower(session)),
                death.drops,
            )?;
        }
        if fireball.is_some_and(|hit| {
            (hit.spawn || hit.wither.is_some())
                && hit
                    .shooter_mob
                    .as_ref()
                    .is_some_and(|source| source.kind == "minecraft:wither")
        }) && self.life.kill_credit(session.slot, session.world).is_none()
        {
            session.world.player_wither_rose(
                &session.view,
                session.slot,
                self.pose.pos,
                session.controls,
            )?;
        }
        session.refresh(self)?;
        let messages = if death.show_death_messages {
            DeathMessages {
                screen: death
                    .screen_override
                    .unwrap_or_else(|| death.message.clone()),
                broadcast: death.message,
            }
        } else {
            DeathMessages {
                screen: String::new(),
                broadcast: String::new(),
            }
        };
        Ok(Some(messages))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_death_message_visibility_selects_only_peer_chat() -> io::Result<()> {
        use time::teams::{TeamAction, TeamOption};
        let mut teams = Teams::default();
        for (team, members) in [("Red", &["Pat", "Lee"][..]), ("Blue", &["Ari"][..])] {
            teams.apply(TeamAction::Add(team.into(), None))?;
            for &member in members {
                teams.apply(TeamAction::Join(team.into(), member.into()))?;
            }
        }
        let names = ["Lee", "LEE", "Ari", "Solo"];
        for (visibility, expected) in [
            (1, [false; 4]),
            (2, [true, true, false, false]),
            (3, [false, true, true, true]),
            (0, [true; 4]),
        ] {
            teams.apply(TeamAction::Modify(
                "Red".into(),
                TeamOption::DeathMessage(visibility),
            ))?;
            assert_eq!(names.map(recipients(&teams, "Pat")), expected);
            assert_eq!(names.map(recipients(&teams, "Solo")), [true; 4]);
        }
        Ok(())
    }

    #[test]
    fn retained_items_match_an_entire_stack_once() {
        let mut inventory = std::array::from_fn(|_| None);
        inventory[0] = Some(Item::new("stone", 1).unwrap());
        inventory[1] = Some(Item::new("stone", 2).unwrap());
        inventory[2] = inventory[1].clone();
        let gift = Item::new("apple", 1).unwrap();
        let mut keep = vec![gift.clone(), inventory[1].clone().unwrap()];
        retain_slots(&mut inventory, &mut keep);
        assert!(inventory[0].is_none() && inventory[2].is_none());
        assert_eq!(inventory[1].as_ref().unwrap().count, 2);
        assert_eq!(keep, [gift]);
    }

    #[test]
    fn reset_preserves_seed_and_applies_points_after_new_level() {
        let old = crate::experience::Experience {
            level: 10,
            total: 160,
            score: 12,
            seed: 42,
            ..Default::default()
        };
        let updated = RespawnExperience {
            new_level: 2,
            new_total_exp: 16,
            new_exp: 11,
            keep_level: false,
        }
        .reset(old);
        assert_eq!(
            (updated.level, updated.total, updated.progress),
            (3, 27, 0.)
        );
        assert_eq!((updated.seed, updated.score), (42, 23));
    }
}
