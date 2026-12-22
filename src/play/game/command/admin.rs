//! Dedicated moderation commands. Resolve selectors before crossing the
//! global queue, then use the captured profile rather than reselecting by name.
use super::{
    Roster, Session, World,
    execute::Source,
    mailbox, message, targets,
    team::{self, Arg, Reply, argument_error, failure, string, translated},
};
use crate::commands::{
    CommandKind, CommandSet,
    admin::{Action, Request},
    data::Selector,
};
use crate::play::roster::transfer_payload;
use crate::play::{dimensions::Worlds, time::Time};
use std::io;

struct Profile {
    id: Option<i32>,
    uuid: Option<[u8; 16]>,
    name: String,
}

fn text(s: &str) -> Arg {
    Arg(string(s), s.to_owned())
}
fn error(key: &str, reason: &str) -> Reply {
    argument_error(key, vec![], reason.into())
}

pub(super) fn suggestions(set: CommandSet, roster: &Roster, body: &str) -> Option<Vec<String>> {
    use CommandKind::*;
    let (root, rest) = body.split_once(' ')?;
    let online = || {
        roster
            .snapshots()
            .into_iter()
            .map(|p| p.name)
            .collect::<Vec<_>>()
    };
    let ops = || {
        roster
            .operators
            .as_ref()
            .map_or_else(Vec::new, |ops| ops.names())
    };
    let except = |names: Vec<String>| {
        online()
            .into_iter()
            .filter(|n| !names.iter().any(|s| n.eq_ignore_ascii_case(s)))
            .collect()
    };
    let values = match root {
        "op" if set.contains(Op) && !rest.contains(' ') => except(ops()),
        "deop" if set.contains(Deop) && !rest.contains(' ') => ops(),
        "kick" if set.contains(Kick) && !rest.contains(' ') => online(),
        "ban-ip" if set.contains(BanIp) && !rest.contains(' ') => online(),
        "pardon-ip" if set.contains(PardonIp) && !rest.contains(' ') => roster.banned_addresses(),
        "ban" if set.contains(Ban) && !rest.contains(' ') => online(),
        "pardon" if set.contains(Pardon) && !rest.contains(' ') => roster.banned_names(),
        "transfer" if set.contains(Transfer) => {
            let (_, tail) = crate::commands::admin::hostname(rest).ok()?;
            let (port, arg) = tail.split_once(' ')?;
            if port.parse::<u16>().ok()? == 0 || arg.contains(' ') {
                return None;
            }
            online()
        }
        "whitelist" if set.contains(Whitelist) => match rest.split_once(' ')? {
            ("add", name) if !name.contains(' ') => except(roster.whitelist_names()),
            ("remove", name) if !name.contains(' ') => roster.whitelist_names(),
            _ => return None,
        },
        _ => return None,
    };
    Some(values)
}

fn selected(
    roster: &Roster,
    resolve: impl FnOnce(&Selector) -> Vec<targets::Target>,
    request: &Request,
) -> io::Result<Vec<Profile>> {
    let selector = match &request.targets {
        Some(selector) => &selector.0,
        None if matches!(&request.action, Action::Transfer { .. }) => &Selector::SelfPlayer,
        None => return Ok(Vec::new()),
    };
    let mut players: Vec<_> = resolve(selector)
        .into_iter()
        .filter_map(|t| {
            Some(Profile {
                id: Some(t.actor.id),
                uuid: Some(t.actor.uuid),
                name: t.player?,
            })
        })
        .collect();
    if players.is_empty() && !matches!(&request.action, Action::Transfer { .. } | Action::Kick(_)) {
        match selector {
            Selector::Player(name) => {
                let removal = matches!(
                    request.action,
                    Action::Operator(false) | Action::Pardon | Action::Whitelist("remove")
                );
                let resolved = if removal && !roster.verified {
                    None
                } else {
                    match roster.administrative_profile(name, None) {
                        Ok(profile) => Some(profile),
                        Err(_) if removal => None,
                        Err(error) => return Err(error),
                    }
                };
                let (name, uuid) = resolved.map_or_else(
                    || (name.clone(), None),
                    |profile| (profile.name, Some(profile.id)),
                );
                players.push(Profile {
                    id: None,
                    uuid,
                    name,
                });
            }
            Selector::Uuid(id) if matches!(&request.action, Action::Operator(false)) => {
                if let Some((_, name)) = roster
                    .operators
                    .as_ref()
                    .and_then(|o| o.profiles().into_iter().find(|(u, _)| u == id))
                {
                    players.push(Profile {
                        id: None,
                        uuid: Some(*id),
                        name,
                    })
                }
            }
            Selector::Uuid(id) if matches!(&request.action, Action::Pardon) => {
                players.push(Profile {
                    id: None,
                    uuid: None,
                    name: crate::play::operators::format_uuid(*id),
                });
            }
            _ => {}
        }
    }
    Ok(players)
}

fn transfer(roster: &Roster, players: &[Profile], hostname: &str, port: u16) -> Reply {
    let Some(data) = transfer_payload(hostname, port) else {
        return failure("Invalid transfer destination");
    };
    let sent: Vec<_> = players
        .iter()
        .filter(|p| match (p.id, p.uuid) {
            (Some(id), Some(uuid)) => roster.transfer_login(id, uuid, data.clone()),
            _ => false,
        })
        .collect();
    let host = text(hostname);
    let port = Arg(crate::nbt::Tag::Int(i32::from(port)), port.to_string());
    let mut reply = match sent.as_slice() {
        [] => {
            return error(
                "commands.transfer.error.no_players",
                "Must specify at least one player to transfer",
            );
        }
        [one] => translated(
            "commands.transfer.success.single",
            "Transferring %s to %s:%s",
            [text(&one.name), host, port],
        ),
        _ => translated(
            "commands.transfer.success.multiple",
            "Transferring %s players to %s:%s",
            [team::count(sent.len()), host, port],
        ),
    };
    reply.value = sent.len() as i32;
    reply
}

fn edit(roster: &Roster, source: &str, action: &Action, p: &Profile) -> io::Result<Option<Reply>> {
    let name = p.name.as_str();
    let uuid = p.uuid.map(crate::play::operators::format_uuid);
    let reply = match action {
        Action::Operator(grant) => {
            let ops = roster.operators.as_ref().ok_or_else(|| {
                io::Error::other("Operator management requires a configured server")
            })?;
            let Some(changed) = ops.update(name, *grant, roster.verified, p.uuid)? else {
                return Ok(None);
            };
            if *grant {
                translated(
                    "commands.op.success",
                    "Made %s a server operator",
                    [text(&changed)],
                )
            } else {
                translated(
                    "commands.deop.success",
                    "Made %s no longer a server operator",
                    [text(&changed)],
                )
            }
        }
        Action::Whitelist(op) => {
            let mut args = vec![*op, name];
            if let Some(id) = uuid.as_deref() {
                args.push(id);
            }
            let add = *op == "add";
            if let Err(err) = roster.edit_whitelist(&args) {
                if matches!(
                    err.to_string().as_str(),
                    "player is already whitelisted" | "player is not whitelisted"
                ) {
                    return Ok(None);
                }
                return Err(err);
            }
            if add {
                translated(
                    "commands.whitelist.add.success",
                    "Added %s to the whitelist",
                    [text(name)],
                )
            } else {
                translated(
                    "commands.whitelist.remove.success",
                    "Removed %s from the whitelist",
                    [text(name)],
                )
            }
        }
        Action::Ban(reason) => {
            let reason = reason.as_deref().unwrap_or("Banned by an operator.");
            let mut args = vec!["ban", name];
            if let Some(id) = uuid.as_deref() {
                args.push(id);
            }
            args.push(reason);
            if let Err(err) = roster.edit_bans(source, &args) {
                if err.to_string() == "player is already banned" {
                    return Ok(None);
                }
                return Err(err);
            }
            translated(
                "commands.ban.success",
                "Banned %s: %s",
                [text(name), text(reason)],
            )
        }
        Action::Pardon => {
            let mut args = vec!["pardon", name];
            if let Some(id) = uuid.as_deref() {
                args.push(id);
            }
            if let Err(err) = roster.edit_bans(source, &args) {
                if err.to_string() == "player is not banned" {
                    return Ok(None);
                }
                return Err(err);
            }
            translated("commands.pardon.success", "Unbanned %s", [text(name)])
        }
        Action::Kick(reason) => {
            let reason = reason.as_deref().unwrap_or("Kicked by an operator");
            if !roster.kick_matching(reason, |peer| {
                Some(peer.profile.id) == p.uuid
                    && peer.pose.is_some()
                    && peer.profile.name == p.name
            })? {
                return Ok(None);
            }
            translated(
                "commands.kick.success",
                "Kicked %s: %s",
                [text(name), text(reason)],
            )
        }
        _ => unreachable!(),
    };
    Ok(Some(reply))
}

fn unchanged(action: &Action) -> Reply {
    let (key, reason) = match action {
        Action::Operator(true) => (
            "commands.op.failed",
            "Nothing changed. The player is already an operator",
        ),
        Action::Operator(false) => (
            "commands.deop.failed",
            "Nothing changed. The player is not an operator",
        ),
        Action::Ban(_) => (
            "commands.ban.failed",
            "Nothing changed. The player is already banned",
        ),
        Action::Pardon => (
            "commands.pardon.failed",
            "Nothing changed. The player isn't banned",
        ),
        Action::Whitelist("add") => (
            "commands.whitelist.add.failed",
            "Player is already whitelisted",
        ),
        Action::Whitelist("remove") => (
            "commands.whitelist.remove.failed",
            "Player is not whitelisted",
        ),
        _ => return mailbox::missing_player(),
    };
    error(key, reason)
}

fn apply(
    roster: &Roster,
    source: &str,
    action: &Action,
    players: &[Profile],
) -> io::Result<Vec<Reply>> {
    match action {
        Action::BanList(kind) => {
            let bans = roster.ban_list(kind)?;
            if bans.is_empty() {
                let mut reply = translated("commands.banlist.none", "There are no bans", []);
                reply.value = 0;
                return Ok(vec![reply]);
            }
            let mut heading = translated(
                "commands.banlist.list",
                "There are %s ban(s):",
                [team::count(bans.len())],
            );
            heading.value = bans.len() as i32;
            let mut replies = vec![heading];
            replies.extend(bans.into_iter().map(|(label, by, reason)| {
                translated(
                    "commands.banlist.entry",
                    "%s was banned by %s: %s",
                    [text(&label), text(&by), text(&reason)],
                )
            }));
            return Ok(replies);
        }
        Action::IpBan(target, reason) => {
            let Some(ip) = target
                .parse()
                .ok()
                .or_else(|| roster.player_address(target))
            else {
                return Ok(vec![error(
                    "commands.banip.invalid",
                    "Invalid IP address or unknown player",
                )]);
            };
            let reason = reason.as_deref().unwrap_or("Banned by an operator.");
            let Some(names) = roster.edit_ip_ban(source, ip, Some(reason))? else {
                return Ok(vec![error(
                    "commands.banip.failed",
                    "Nothing changed. That IP is already banned",
                )]);
            };
            let mut reply = translated(
                "commands.banip.success",
                "Banned IP %s: %s",
                [text(&ip.to_string()), text(reason)],
            );
            reply.value = names.len() as i32;
            let mut replies = vec![reply];
            if !names.is_empty() {
                replies.push(translated(
                    "commands.banip.info",
                    "This ban affects %s player(s): %s",
                    [
                        team::count(names.len()),
                        team::list(names.iter().map(|n| text(n)).collect()),
                    ],
                ));
            }
            return Ok(replies);
        }
        Action::IpPardon(target) => {
            let Ok(ip) = target.parse() else {
                return Ok(vec![error(
                    "commands.pardonip.invalid",
                    "Invalid IP address",
                )]);
            };
            if roster.edit_ip_ban(source, ip, None)?.is_none() {
                return Ok(vec![error(
                    "commands.pardonip.failed",
                    "Nothing changed. That IP isn't banned",
                )]);
            }
            return Ok(vec![translated(
                "commands.pardonip.success",
                "Unbanned IP %s",
                [text(target)],
            )]);
        }
        Action::Whitelist(verb @ ("on" | "off" | "list" | "reload")) => {
            let answer = roster.edit_whitelist(&[*verb])?;
            let reply = match *verb {
                "on" => translated(
                    "commands.whitelist.enabled",
                    "Whitelist is now turned on",
                    [],
                ),
                "off" => translated(
                    "commands.whitelist.disabled",
                    "Whitelist is now turned off",
                    [],
                ),
                "reload" => translated("commands.whitelist.reloaded", "Reloaded the whitelist", []),
                _ => Reply::plain(answer),
            };
            return Ok(vec![reply]);
        }
        _ => {}
    }
    let mut replies = vec![];
    for p in players {
        match edit(roster, source, action, p) {
            Ok(Some(reply)) => replies.push(reply),
            Ok(None) => {}
            Err(e) => replies.push(failure(e.to_string())),
        }
    }
    if matches!(action, Action::Operator(false)) {
        roster.kick_unlisted_players()?
    }
    if replies.is_empty() {
        replies.push(unchanged(action))
    }
    Ok(replies)
}

fn execute(
    world: &World,
    roster: &Roster,
    time: &Time,
    sender: Option<&str>,
    resolve: impl FnOnce(&Selector) -> Vec<targets::Target>,
    request: Request,
) -> Vec<Reply> {
    let players = match selected(roster, resolve, &request) {
        Ok(players) => players,
        Err(error) => return vec![failure(error.to_string())],
    };
    if players.is_empty() && request.targets.is_some() {
        return vec![mailbox::missing_player()];
    }
    let action = request.action;
    if let Action::Transfer { hostname, port } = &action {
        return vec![transfer(roster, &players, hostname, *port)];
    }
    let roster = roster.clone();
    let source = sender.unwrap_or("Server").to_owned();
    let result = if matches!(&action, Action::Kick(_)) {
        apply(&roster, &source, &action, &players)
    } else if world.live.on_tick_owner() {
        Err(io::Error::other(
            "Cannot wait for a global command on a tick owner",
        ))
    } else {
        time.on_global(world, move |_| apply(&roster, &source, &action, &players))
    };
    result.unwrap_or_else(|e| vec![failure(e.to_string())])
}

pub(super) fn player(
    session: &mut Session<'_>,
    source: &Source,
    mut request: Request,
) -> io::Result<()> {
    let Some(world) = source.world(session) else {
        return session.command_reply(mailbox::missing_player());
    };
    if let Some(reason) = request.reason() {
        if session.command_message(reason)?.is_none() {
            return Ok(());
        }
        if reason.contains('@') && message::selectors(session)? {
            let teams = session.time.teams();
            let label = |name: &str| team::member(name, true, teams.by_member(name));
            let Some(Arg(_, plain)) =
                message::content(reason, source.name(), &session.slot.roster, &label)
            else {
                return session.command_reply(failure("Too many players in message"));
            };
            match &mut request.action {
                Action::Kick(s) | Action::Ban(s) | Action::IpBan(_, s) => *s = Some(plain),
                _ => {}
            }
        }
    }
    let responses = execute(
        world,
        &session.slot.roster,
        session.time,
        source.name(),
        |selector| source.select_arg(session, selector, true),
        request,
    );
    for reply in responses {
        session.command_reply(reply)?
    }
    Ok(())
}

pub(in crate::play) fn console(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    time: &Time,
    origin: [f64; 3],
    request: Request,
) -> io::Result<String> {
    Ok(execute(
        world,
        roster,
        time,
        None,
        |selector| targets::select_in(Some(worlds), world, roster, None, origin, selector, true),
        request,
    )
    .into_iter()
    .map(Reply::console)
    .collect::<io::Result<Vec<_>>>()?
    .join("\n"))
}

pub(super) fn list(session: &Session<'_>, uuids: bool) -> Reply {
    let roster = session.slot.roster.clone();
    let viewer = session.slot.id;
    session
        .time
        .on_global(session.world, move |clock| {
            let profiles = roster.visible_profiles(viewer);
            let teams = clock.teams();
            let names = profiles
                .iter()
                .map(|player| {
                    let name = player.name.as_str();
                    if uuids {
                        let uuid = crate::play::operators::format_uuid(player.id);
                        Arg(
                            crate::nbt::Tag::Compound(team::translation(
                                "commands.list.nameAndId",
                                vec![string(name), string(&uuid)],
                            )),
                            format!("{name} ({uuid})"),
                        )
                    } else {
                        team::member(name, true, teams.by_member(name))
                    }
                })
                .collect();
            let mut reply = translated(
                "commands.list.players",
                "There are %s of a max of %s players online: %s",
                [
                    team::count(profiles.len()),
                    team::count(roster.limits.maximum()),
                    team::list(names),
                ],
            );
            reply.value = profiles.len() as i32;
            Ok(reply)
        })
        .unwrap_or_else(|e| failure(e.to_string()))
}

#[test]
fn administrative_mutations_resolve_verified_cached_profiles() -> io::Result<()> {
    use crate::play::{Admission, Operators};
    use std::sync::Arc;

    let root = tempfile::tempdir()?;
    let cache_file = root.path().join("usercache.json");
    let cached = [0x44; 16];
    let offline = crate::protocol::Profile::offline("Offline")?.id;
    let uuid = crate::play::operators::format_uuid;
    std::fs::write(
        &cache_file,
        serde_json::to_vec(&serde_json::json!([
            {"name": "Alex", "uuid": uuid(cached)},
            {"name": "Offline", "uuid": uuid(offline)},
            {"name": "Expired", "uuid": uuid([0x45; 16]), "expiresOn": "2000-01-01 00:00:00 +0000"}
        ]))?,
    )?;

    let mut roster = Roster::default();
    roster.admission = Some(Arc::new(Admission::load(root.path(), false)?));
    roster.operators = Some(Arc::new(Operators::load(root.path(), 3)?));
    roster.verified = true;
    let cache = Arc::new(super::vanilla::Runtime::default());
    cache.load_profiles(&cache_file);
    assert!(roster.command_profiles.set(cache.clone()).is_ok());
    assert!(roster.snapshots().is_empty());

    let request = |name: &str, action| Request {
        action,
        targets: Some(crate::commands::PlayerSelector(Selector::Player(
            name.into(),
        ))),
    };
    for action in [
        Action::Operator(true),
        Action::Whitelist("add"),
        Action::Ban(None),
    ] {
        for unresolved in ["Unknown", "Offline", "Expired"] {
            let error = selected(
                &roster,
                |_| Vec::new(),
                &request(unresolved, action.clone()),
            );
            assert!(
                matches!(error, Err(e) if e.to_string() == "No verified profile was found for that name")
            );
        }
        let request = request("aLeX", action);
        let profiles = selected(&roster, |_| Vec::new(), &request)?;
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].name, "Alex");
        assert_eq!(profiles[0].uuid, Some(cached));
        assert!(
            !edit(&roster, "Server", &request.action, &profiles[0])?
                .unwrap()
                .failed
        );
    }
    assert_eq!(roster.operators.as_ref().unwrap().level(cached), Some(3));
    for file in ["ops.json", "whitelist.json", "banned-players.json"] {
        let rows: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.path().join(file))?)?;
        assert_eq!(rows[0]["uuid"], uuid(cached));
        assert_eq!(rows[0]["name"], "Alex");
    }

    cache.remember(&crate::play::Profile {
        id: cached,
        name: "Renamed".into(),
        properties: Vec::new(),
    });
    for action in [
        Action::Operator(false),
        Action::Whitelist("remove"),
        Action::Pardon,
    ] {
        let request = request("Renamed", action);
        let profiles = selected(&roster, |_| Vec::new(), &request)?;
        assert!(
            !edit(&roster, "Server", &request.action, &profiles[0])?
                .unwrap()
                .failed
        );
    }
    assert_eq!(roster.operators.as_ref().unwrap().level(cached), None);

    roster.verified = false;
    let derived = crate::protocol::Profile::offline("Alex")?;
    assert_eq!(roster.administrative_profile("Alex", None)?.id, derived.id);
    Ok(())
}
