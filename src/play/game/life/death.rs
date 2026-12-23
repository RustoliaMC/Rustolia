//! Prepare all changes before committing a death. In particular a cancelled
//! PlayerDeathEvent must leave the open menu, drops and load timer alone.

use super::*;
use crate::chat::{ClickEvent, Component, ComponentSerialization, HoverEvent};
use crate::experience::OrbOrigin;
use crate::gamerules::GameRules;
use crate::menu::Inventory;
use crate::player_data::RespawnExperience;
use std::collections::HashSet;
use time::teams::Teams;

pub(super) struct DeathMessages {
    pub broadcast: Option<Component>,
    pub screen: Component,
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

pub(super) fn translated(
    key: impl Into<String>,
    fallback: &str,
    args: impl IntoIterator<Item = Component>,
) -> Component {
    Component::translatable_with_fallback(
        key,
        Some(fallback.into()),
        args.into_iter().map(Into::into).collect(),
    )
}

pub(super) fn entity_name(id: &str) -> Component {
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    let fallback = path
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
            })
        })
        .collect::<Vec<_>>()
        .join(" ");
    translated(format!("entity.{namespace}.{path}"), &fallback, [])
}

pub(super) fn attributed(
    key: &str,
    fallback: &str,
    item_fallback: &str,
    victim: Component,
    (attacker, item): (Component, Option<Component>),
) -> Component {
    if let Some(item) = item {
        translated(
            format!("{key}.item"),
            item_fallback,
            [victim, attacker, item],
        )
    } else {
        translated(key, fallback, [victim, attacker])
    }
}

fn damage_message(
    cause: &str,
    victim: Component,
    attacker: Option<(Component, Option<Component>)>,
    credit: Option<Component>,
) -> Component {
    if cause == "bad_respawn_point" {
        let mut link = Component::literal("[");
        link.append(translated(
            "death.attack.badRespawnPoint.link",
            "Intentional Game Design",
            [],
        ));
        link.append_text("]");
        link.style.click_event = Some(ClickEvent::OpenUrl(
            "https://bugs.mojang.com/browse/MCPE-28723".into(),
        ));
        link.style.hover_event = Some(Box::new(HoverEvent::ShowText(Component::literal(
            "MCPE-28723",
        ))));
        return translated(
            "death.attack.badRespawnPoint.message",
            "%s was killed by %s",
            [victim, link],
        );
    }

    let direct = match cause {
        "player_attack" => Some(("player", "was slain by", "using", "minecraft:player")),
        "mob_attack" | "mob_attack_no_aggro" | "mob_projectile" | "wind_charge" | "ram" => {
            Some(("mob", "was slain by", "using", "minecraft:zombie"))
        }
        "arrow" => Some(("arrow", "was shot by", "using", "minecraft:arrow")),
        "trident" => Some(("trident", "was impaled by", "with", "minecraft:trident")),
        "fireball" => Some((
            "fireball",
            "was fireballed by",
            "using",
            "minecraft:fireball",
        )),
        "wither_skull" => Some((
            "witherSkull",
            "was shot by a skull from",
            "using",
            "minecraft:wither_skull",
        )),
        "thrown" => Some(("thrown", "was pummeled by", "using", "minecraft:snowball")),
        "indirect_magic" => Some(("indirectMagic", "was killed by", "using", "minecraft:witch")),
        "thorns" => Some((
            "thorns",
            "was killed while trying to hurt",
            "using",
            "minecraft:guardian",
        )),
        "mace_smash" => Some(("mace_smash", "was smashed by", "with", "minecraft:player")),
        "spear" => Some(("spear", "was speared by", "using", "minecraft:player")),
        _ => None,
    };
    if let Some((id, action, using, default_actor)) = direct {
        let killer = attacker.unwrap_or_else(|| (entity_name(default_actor), None));
        let fallback = match cause {
            "indirect_magic" => "%s was killed by %s using magic".into(),
            _ => format!("%s {action} %s"),
        };
        let item_fallback = if cause == "thorns" {
            "%1$s was killed by %3$s while trying to hurt %2$s".into()
        } else {
            format!("%s {action} %s {using} %s")
        };
        return attributed(
            &format!("death.attack.{id}"),
            &fallback,
            &item_fallback,
            victim,
            killer,
        );
    }

    let (id, fallback, with_credit) = match cause {
        "explosion" | "player_explosion" => ("explosion", "blew up", "was blown up by %s"),
        "fireworks" => (
            "fireworks",
            "went off with a bang",
            "went off with a bang while fighting %s",
        ),
        "sonic_boom" => (
            "sonic_boom",
            "was obliterated by a sonically-charged shriek",
            "was obliterated by a sonically-charged shriek while trying to escape %s",
        ),
        "magic" => (
            "magic",
            "was killed by magic",
            "was killed by magic while trying to escape %s",
        ),
        "in_fire" | "campfire" => (
            "inFire",
            "went up in flames",
            "walked into fire while fighting %s",
        ),
        "on_fire" | "unattributed_fireball" => (
            "onFire",
            "burned to death",
            "was burned to a crisp while fighting %s",
        ),
        "lava" => (
            "lava",
            "tried to swim in lava",
            "tried to swim in lava to escape %s",
        ),
        "hot_floor" => (
            "hotFloor",
            "discovered the floor was lava",
            "walked into the danger zone due to %s",
        ),
        "cactus" => (
            "cactus",
            "was pricked to death",
            "walked into a cactus while trying to escape %s",
        ),
        "sweet_berry_bush" => (
            "sweetBerryBush",
            "was poked to death by a sweet berry bush",
            "was poked to death by a sweet berry bush while trying to escape %s",
        ),
        "in_wall" => (
            "inWall",
            "suffocated in a wall",
            "suffocated in a wall while fighting %s",
        ),
        "drown" => ("drown", "drowned", "drowned while trying to escape %s"),
        "freeze" => ("freeze", "froze to death", "was frozen to death by %s"),
        "starve" => (
            "starve",
            "starved to death",
            "starved to death while fighting %s",
        ),
        "out_of_world" => (
            "outOfWorld",
            "fell out of the world",
            "didn't want to live in the same world as %s",
        ),
        "cramming" => ("cramming", "was squished too much", "was squashed by %s"),
        "lightning_bolt" => (
            "lightningBolt",
            "was struck by lightning",
            "was struck by lightning while fighting %s",
        ),
        "wither" => ("wither", "withered away", "withered away while fighting %s"),
        "falling_anvil" => (
            "anvil",
            "was squashed by a falling anvil",
            "was squashed by a falling anvil while fighting %s",
        ),
        "falling_block" => (
            "fallingBlock",
            "was squashed by a falling block",
            "was squashed by a falling block while fighting %s",
        ),
        "falling_stalactite" => (
            "fallingStalactite",
            "was skewered by a falling stalactite",
            "was skewered by a falling stalactite while fighting %s",
        ),
        "stalagmite" => (
            "stalagmite",
            "was impaled on a stalagmite",
            "was impaled on a stalagmite while fighting %s",
        ),
        "dragon_breath" => (
            "dragonBreath",
            "was roasted in dragon's breath",
            "was roasted in dragon's breath by %s",
        ),
        "fly_into_wall" => (
            "flyIntoWall",
            "experienced kinetic energy",
            "experienced kinetic energy while trying to escape %s",
        ),
        "outside_border" => (
            "outsideBorder",
            "left the confines of this world",
            "left the confines of this world while fighting %s",
        ),
        "generic_kill" => ("genericKill", "was killed", "was killed while fighting %s"),
        "dry_out" => (
            "dryout",
            "died from dehydration",
            "died from dehydration while trying to escape %s",
        ),
        "ender_pearl" | "fall" => (
            "fall",
            "hit the ground too hard",
            "hit the ground too hard while trying to escape %s",
        ),
        "sting" => ("sting", "was stung to death", "was stung to death by %s"),
        _ => ("generic", "died", "died because of %s"),
    };
    let key = format!("death.attack.{id}");
    if matches!(cause, "sonic_boom" | "dragon_breath")
        && attacker.as_ref().is_some_and(|actor| actor.1.is_none())
    {
        return translated(key, &format!("%s {fallback}"), [victim]);
    }
    let attacker = attacker.or_else(|| credit.map(|name| (name, None)));
    if let Some(killer) = attacker {
        let player_key = format!("{key}.player");
        let fallback = format!("%s {with_credit}");
        if id == "explosion" {
            return attributed(
                &player_key,
                &fallback,
                "%s was blown up by %s using %s",
                victim,
                killer,
            );
        }
        if killer.1.is_some() {
            let item_fallback = match id {
                "onFire" => Some("%s was burned to a crisp while fighting %s wielding %s"),
                "sonic_boom" => Some(
                    "%s was obliterated by a sonically-charged shriek while trying to escape %s wielding %s",
                ),
                "fireworks" => {
                    Some("%1$s went off with a bang due to a firework fired from %3$s by %2$s")
                }
                "sting" => Some("%s was stung to death by %s using %s"),
                _ => None,
            };
            if let Some(item_fallback) = item_fallback {
                return attributed(&key, &fallback, item_fallback, victim, killer);
            }
        }
        return translated(player_key, &fallback, [victim, killer.0]);
    }
    translated(key, &format!("%s {fallback}"), [victim])
}

pub(super) fn message(
    session: &Session<'_>,
    combat: &combat_tracker::Tracker,
    cause: &str,
    strike: Option<Impact<'_>>,
    attacker: Option<(i32, &str)>,
    player: Option<[u8; 16]>,
    credit: Option<Component>,
) -> Component {
    let definition = crate::armor::tags::DamageTags::new(session.registry, cause)
        .id
        .and_then(|id| session.registry.damage_definition(id));
    if definition.map_or(cause == "fall", |ty| ty.fall_message) {
        return combat.fall_message(session);
    }
    let source = combat_tracker::Source::of(strike, player);
    let live = source.and_then(|source| source.display(session));
    let actor = match strike {
        Some(Impact::Player(_, weapon)) => attacker.map(|(_, name)| {
            (
                Component::literal(name),
                weapon
                    .name
                    .clone()
                    .or_else(|| live.and_then(|actor| actor.1)),
            )
        }),
        _ => live.or_else(|| {
            let kind = match strike {
                Some(Impact::Mob(mob, _) | Impact::Fangs(mob, _)) if mob.source > 0 => {
                    Some(mob.kind.id())
                }
                Some(Impact::Arrow(arrow, _)) => arrow.shooter_mob.as_ref().map(|mob| mob.kind),
                Some(Impact::Fireball(fireball)) => {
                    fireball.shooter_mob.as_ref().map(|mob| mob.kind)
                }
                Some(Impact::Creeper(_)) => Some("minecraft:creeper"),
                Some(Impact::Bullet(_)) => Some("minecraft:shulker"),
                Some(Impact::Command(hit)) => hit.cause.as_ref().map(|target| target.actor.kind),
                _ => None,
            };
            attacker
                .map(|(_, name)| Component::literal(name))
                .or_else(|| kind.map(entity_name))
                .map(|name| (name, None))
        }),
    };
    let victim = Component::literal(&session.slot.name);
    if cause.contains(':')
        && let Some(ty) = definition
    {
        let key = format!("death.attack.{}", ty.message_id);
        if let Some(actor) = actor {
            return attributed(
                &key,
                "%s was killed by %s",
                "%s was killed by %s using %s",
                victim,
                actor,
            );
        }
        if let Some(name) = credit {
            return translated(
                format!("{key}.player"),
                "%s died because of %s",
                [victim, name],
            );
        }
        return translated(key, "%s died", [victim]);
    }
    damage_message(cause, victim, actor, credit)
}

pub(super) fn broadcast(
    slot: &Slot,
    message: &Component,
    visible: impl Fn(&str) -> bool,
) -> io::Result<()> {
    let packet = system_message(message)?;

    // Ask the system-chat audience to select names, then enqueue components
    // after it releases the roster lock.
    let names = std::cell::RefCell::new(HashSet::new());
    slot.notify_death("", |name| {
        if visible(name) {
            names.borrow_mut().insert(name.to_owned());
        }
        false
    });
    let names = names.into_inner();
    let players = slot.roster.entities();
    for (id, name) in slot.roster.chat_targets(slot.id, "@a") {
        if id != slot.id && names.contains(&name) {
            players.send_virtual_packet(id, &packet);
        }
    }
    Ok(())
}

fn system_message(message: &Component) -> io::Result<Vec<u8>> {
    let mut packet = Vec::new();
    put_varint(&mut packet, 124);
    packet.extend(ComponentSerialization::write_network(message)?);
    packet.push(0);
    Ok(packet)
}

fn pet_message(
    pet: &crate::mobs::Mob,
    attacker: Option<(Component, Option<Component>)>,
) -> Component {
    let victim = pet.custom_name.as_ref().map_or_else(
        || entity_name(pet.kind.id()),
        |name| {
            pet.custom_name_component
                .as_ref()
                .filter(|(plain, _)| plain == name)
                .and_then(|(_, tag)| ComponentSerialization::from_nbt(tag).ok())
                .unwrap_or_else(|| Component::literal(name))
        },
    );
    let cause = pet.damage_type.trim_start_matches("minecraft:");
    if cause == "fall" {
        translated(
            "death.fell.accident.generic",
            "%s fell from a high place",
            [victim],
        )
    } else {
        damage_message(cause, victim, attacker, None)
    }
}

impl crate::play::PlayerEntities {
    pub(in crate::play) fn notify_pet_death(
        &self,
        pet: &crate::mobs::Mob,
        rules: &GameRules,
        mob_attacker: Option<&crate::mobs::Mob>,
    ) {
        if !rules.show_death_messages || pet.health > 0. {
            return;
        }
        let Some(owner) = pet.pet_owner() else { return };
        let Some(id) = self
            .current_id(owner)
            .or_else(|| self.pearl_owners().get(&owner).copied())
        else {
            return;
        };
        let attacker = pet.attacker.and_then(|id| {
            if let Some(mob) = mob_attacker.filter(|mob| mob.id == id) {
                let name = mob
                    .custom_name
                    .as_ref()
                    .map_or_else(|| entity_name(mob.kind.id()), Component::literal);
                let weapon = mob
                    .equipped_item(0)
                    .as_ref()
                    .and_then(attack::weapon::custom_name);
                return Some((name, weapon));
            }
            let uuid = self.plugin_player_uuid(id)?;
            let name = self.operator_name(id, uuid)?;
            let weapon = self.details(id).and_then(|details| {
                attack::weapon::custom_name(details.inventory.get(details.selected)?.as_ref()?)
            });
            Some((Component::literal(name), weapon))
        });
        if let Ok(packet) = system_message(&pet_message(pet, attacker)) {
            self.send_virtual_packet(id, &packet);
        }
    }
}

fn collect_death_drops(
    inventory: &Inventory,
    hidden: &[Option<Item>; 2],
    keep: bool,
    drops: &mut Vec<Item>,
) {
    if !keep {
        drops.extend(inventory.iter().chain(hidden).flatten().cloned());
        drops.retain(|item| item.enchantment("vanishing_curse") == 0);
    }
}

#[test]
fn hidden_equipment_death_drops_and_retention() {
    let inventory: Inventory = std::array::from_fn(|_| None);
    let mut hidden = [
        Some(Item::new("wolf_armor", 1).unwrap()),
        Some(Item::new("saddle", 1).unwrap()),
    ];
    let mut drops = Vec::new();
    collect_death_drops(&inventory, &hidden, true, &mut drops);
    assert!(drops.is_empty());
    collect_death_drops(&inventory, &hidden, false, &mut drops);
    assert_eq!(drops, hidden.iter().flatten().cloned().collect::<Vec<_>>());
    let mut keep = vec![drops.pop().unwrap()];
    retain_slots(&mut hidden, &mut keep);
    assert!(keep.is_empty());
    assert!(hidden[0].is_none() && hidden[1].is_some());
    retain_slots(&mut hidden, &mut keep);
    assert_eq!(hidden, [None, None]);
}

// Consume exactly one equal stack per retained slot. The list is independent
// of the drops list, matching ServerPlayer.shouldKeepDeathEventItem.
fn retain_slots(inventory: &mut [Option<Item>], keep: &mut Vec<Item>) {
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
        credit: Option<&credit::Killer>,
        catalyst_criterion: Option<OwnerEvent>,
        message: Component,
    ) -> io::Result<Option<DeathMessages>> {
        let (mut inventory, mut drops) = self.death_inventory(session.registry)?;
        let keep = rules.keep_inventory || self.abilities.mode == GameMode::Spectator;
        let mut hidden = self.hidden_equipment.clone();
        collect_death_drops(&inventory, &hidden, keep, &mut drops);
        let max_health = self.max_health();
        let default_text = message.get_string();
        let mut death = PlayerDeath {
            command,
            cause,
            attacker: attacker.map(|(id, _)| id),
            credited_player: match credit {
                Some(credit::Killer::Player(uuid, _)) => Some(*uuid),
                _ => None,
            },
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
            message: default_text.clone(),
            message_component: crate::chat::ComponentSerialization::to_nbt(&message).ok(),
            screen_override: None,
        };
        let mut screen_component = None;
        if session.controls.is_some() {
            let reply = self.life_event(session, PlayerControl::Death(Box::new(death.clone())))?;
            if reply.cancelled {
                self.life.state.health = reply
                    .death
                    .as_ref()
                    .map(|edited| edited.revive_health)
                    .filter(|&health| health > 0. && health <= max_health)
                    .unwrap_or(max_health);
                session.refresh(self)?;
                return Ok(None);
            }
            if let Some(edited) = reply.death {
                death = *edited;
            }
            screen_component = reply
                .death_screen_component
                .as_ref()
                .and_then(|tag| crate::chat::ComponentSerialization::from_nbt(tag).ok());
        }

        // ServerPlayer.die emits this only after Paper's cancellation check
        // and before retiring the player as an active entity on the owner.
        session
            .world
            .player_game_event(session.slot.id, self.pose.pos, "minecraft:entity_die")?;
        if !death.keep_inventory {
            retain_slots(&mut inventory, &mut death.items_to_keep);
            retain_slots(&mut hidden, &mut death.items_to_keep);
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
        self.update_frost(session)?;
        self.mining = None;
        self.life.previous_death = Some((
            session.world.dimension().id().into(),
            self.pose.pos.map(|n| n.floor() as i32),
        ));
        self.inventory = inventory;
        self.hidden_equipment = hidden;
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
            match credit {
                Some(credit::Killer::Player(uuid, _)) => {
                    catalyst_criterion.map(|criterion| (*uuid, criterion))
                }
                _ => None,
            },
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
        if matches!(credit, Some(credit::Killer::Mob("minecraft:wither", _))) {
            session.world.player_wither_rose(
                &session.view,
                session.slot,
                self.pose.pos,
                session.controls,
            )?;
        }
        session.refresh(self)?;
        let messages = if death.show_death_messages {
            let broadcast = if death.message == default_text {
                message
            } else {
                Component::literal(death.message)
            };
            DeathMessages {
                screen: screen_component.unwrap_or_else(|| {
                    death
                        .screen_override
                        .map_or_else(|| broadcast.clone(), Component::literal)
                }),
                broadcast: (!broadcast.get_string().is_empty()).then_some(broadcast),
            }
        } else {
            DeathMessages {
                screen: Component::empty(),
                broadcast: None,
            }
        };
        Ok(Some(messages))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_types_emit_vanilla_keys_and_argument_counts() {
        for (cause, id, count) in [
            ("player_attack", "player", 2),
            ("mob_attack", "mob", 2),
            ("arrow", "arrow", 2),
            ("trident", "trident", 2),
            ("fireball", "fireball", 2),
            ("wither_skull", "witherSkull", 2),
            ("thrown", "thrown", 2),
            ("magic", "magic", 1),
            ("indirect_magic", "indirectMagic", 2),
            ("sonic_boom", "sonic_boom", 1),
            ("explosion", "explosion", 1),
            ("bad_respawn_point", "badRespawnPoint.message", 2),
            ("in_fire", "inFire", 1),
            ("on_fire", "onFire", 1),
            ("lava", "lava", 1),
            ("hot_floor", "hotFloor", 1),
            ("cactus", "cactus", 1),
            ("sweet_berry_bush", "sweetBerryBush", 1),
            ("in_wall", "inWall", 1),
            ("drown", "drown", 1),
            ("freeze", "freeze", 1),
            ("starve", "starve", 1),
            ("out_of_world", "outOfWorld", 1),
            ("cramming", "cramming", 1),
            ("lightning_bolt", "lightningBolt", 1),
            ("wither", "wither", 1),
            ("thorns", "thorns", 2),
            ("falling_anvil", "anvil", 1),
            ("falling_block", "fallingBlock", 1),
            ("falling_stalactite", "fallingStalactite", 1),
            ("stalagmite", "stalagmite", 1),
            ("dragon_breath", "dragonBreath", 1),
            ("fly_into_wall", "flyIntoWall", 1),
            ("outside_border", "outsideBorder", 1),
            ("mace_smash", "mace_smash", 2),
            ("spear", "spear", 2),
            ("generic", "generic", 1),
        ] {
            let message = damage_message(cause, Component::literal("Alex"), None, None);
            let json = ComponentSerialization::to_json(&message).unwrap();
            assert_eq!(
                json["translate"].as_str().unwrap(),
                format!("death.attack.{id}")
            );
            assert_eq!(json["with"].as_array().unwrap().len(), count);
            assert!(message.get_string().starts_with("Alex "));
        }
    }

    #[test]
    fn named_killers_and_weapons_fill_translation_arguments() {
        for (cause, key, weapon, plain) in [
            (
                "player_attack",
                "player.item",
                Some("[Edge]"),
                "Alex was slain by Pat using [Edge]",
            ),
            (
                "mob_attack",
                "mob.item",
                Some("[Edge]"),
                "Alex was slain by Pat using [Edge]",
            ),
            (
                "player_explosion",
                "explosion.player",
                None,
                "Alex was blown up by Pat",
            ),
        ] {
            let message = damage_message(
                cause,
                Component::literal("Alex"),
                Some((Component::literal("Pat"), weapon.map(Component::literal))),
                None,
            );
            let json = ComponentSerialization::to_json(&message).unwrap();
            assert_eq!(
                json["translate"].as_str().unwrap(),
                format!("death.attack.{key}")
            );
            assert_eq!(
                json["with"].as_array().unwrap().len(),
                if weapon.is_some() { 3 } else { 2 }
            );
            assert_eq!(message.get_string(), plain);
        }
    }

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
    fn pet_death_uses_the_custom_name_or_translated_species() -> io::Result<()> {
        use crate::mobs::{Kind, Mob};
        let mut pet = Mob::new(1, Kind::Wolf, Default::default(), false)?;
        pet.damage_type = "minecraft:trident";
        let killer = Some((Component::literal("Alex"), None));
        let json = ComponentSerialization::to_json(&pet_message(&pet, killer)).unwrap();
        assert_eq!(json["translate"], "death.attack.trident");
        assert_eq!(json["with"][0]["translate"], "entity.minecraft.wolf");
        assert_eq!(pet.pet_owner(), None);
        pet.custom_name = Some("Rex".into());
        pet.damage_type = "minecraft:fall";
        let message = pet_message(&pet, None);
        assert_eq!(
            ComponentSerialization::to_json(&message).unwrap()["translate"],
            "death.fell.accident.generic"
        );
        assert_eq!(message.get_string(), "Rex fell from a high place");
        Ok(())
    }

    #[test]
    fn pet_death_routes_to_the_online_owner_only() -> io::Result<()> {
        use crate::mobs::{Kind, Mob};
        use crate::play::roster::Roster;
        use crate::protocol::online::AuthenticatedProfile;
        let directory = tempfile::tempdir()?;
        let (world, executor) =
            World::open(directory.path(), crate::tick::TickRate::new(100.).unwrap())?;
        let roster = Roster::default();
        let login = |id, name: &str| -> io::Result<_> {
            Ok(roster
                .reserve(
                    &world,
                    &AuthenticatedProfile {
                        id,
                        name: name.into(),
                        properties: Vec::new(),
                    },
                )?
                .unwrap())
        };
        let owner = login([1; 16], "Owner")?;
        let bystander = login([2; 16], "Bystander")?;
        let players = roster.entities();
        let mut pet = Mob::new(1, Kind::Llama, Default::default(), false)?;
        pet.health = 0.;
        pet.damage_type = "minecraft:drown";
        pet.horse.tamed = true;
        pet.horse.owner = Some(owner.profile_id);

        let mut rules = GameRules {
            show_death_messages: false,
            ..Default::default()
        };
        players.notify_pet_death(&pet, &rules, None);
        assert!(owner.take_channel_packets().is_empty());
        rules.show_death_messages = true;
        players.notify_pet_death(&pet, &rules, None);
        let messages = owner.take_channel_packets();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].0.id, 124);
        assert!(bystander.take_channel_packets().is_empty());

        drop(owner);
        players.notify_pet_death(&pet, &rules, None);
        assert!(bystander.take_channel_packets().is_empty());
        drop(bystander);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn retained_items_match_an_entire_stack_once() {
        let mut inventory: Inventory = std::array::from_fn(|_| None);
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
