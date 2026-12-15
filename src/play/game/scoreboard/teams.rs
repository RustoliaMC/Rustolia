//! ClientboundSetPlayerTeamPacket. The team model has already restricted
//! saved components to the scoreboard's supported literal/style subset.
use super::time::teams::{Team, TeamChange};
use super::{component, io, put_string, put_varint};
use crate::protocol::invalid;

const SET_PLAYER_TEAM: u32 = 111;

fn name(body: &mut Vec<u8>, value: &str) -> io::Result<()> {
    // Both writeUtf and STRING_UTF8 limit the number of Java char values.
    if value.len() > 32767 && value.encode_utf16().count() > 32767 {
        return Err(invalid(
            "scoreboard team or member name exceeds writeUtf limit",
        ));
    }
    put_string(body, value);
    Ok(())
}

fn parameters(body: &mut Vec<u8>, team: &Team) -> io::Result<()> {
    component(body, &team.display)?;
    component(body, &team.prefix)?;
    component(body, &team.suffix)?;
    // Death message visibility is server-side. This is Paper's default
    // enablePlayerCollisions=true path, which retains the team's own rule.
    put_varint(body, team.name_tag.into());
    put_varint(body, team.collision.into());
    body.push(team.color.is_some() as u8);
    if let Some(color) = team.color {
        put_varint(body, color.into());
    }
    body.push(team.options());
    Ok(())
}

pub(super) fn send(
    change: &TeamChange,
    send: &mut impl FnMut(u32, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    // TeamCommand's supported leave path calls the one-argument
    // Scoreboard.removePlayerFromTeam, which emits no method 4 packet.
    let (team, method, params, members) = match change {
        TeamChange::Add(t) => (&t.name, 0, Some(t), Some(t.players.as_slice())),
        TeamChange::Remove(team) => (team, 1, None, None),
        TeamChange::Modify(t) => (&t.name, 2, Some(t), None),
        TeamChange::Join(team, member) => (team, 3, None, Some(std::slice::from_ref(member))),
    };
    let mut body = Vec::new();
    name(&mut body, team)?;
    body.push(method);
    if let Some(t) = params {
        parameters(&mut body, t)?;
    }
    if let Some(members) = members {
        // Canvas PlayerTeam keeps its CopyOnWriteArraySet insertion order.
        put_varint(&mut body, members.len());
        for member in members {
            name(&mut body, member)?;
        }
    }
    send(SET_PLAYER_TEAM, &body)
}

#[test]
fn team_packets_select_parameters_and_members_by_method() -> io::Result<()> {
    use crate::nbt::Tag;
    fn packet(change: TeamChange) -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        send(&change, &mut |id, body| {
            assert_eq!(id, 111);
            data.extend_from_slice(body);
            Ok(())
        })?;
        Ok(data)
    }

    let mut team = Team {
        name: "T".into(),
        display: Tag::String("X".into()),
        prefix: Tag::String("[".into()),
        suffix: Tag::String("]".into()),
        friendly_fire: false,
        see_invisibles: true,
        name_tag: 3,
        death_message: 1,
        collision: 2,
        color: Some(0),
        players: vec!["Z".into(), "A".into()],
    };
    // Black is an explicit zero, distinct from the absent color in modify.
    let header = b"\x01T\x00\x08\x00\x01X\x08\x00\x01[\x08\x00\x01]";
    let mut add = header.to_vec();
    add.extend([3, 2, 1, 0, 2, 2, 1, b'Z', 1, b'A']);
    assert_eq!(packet(TeamChange::Add(team.clone()))?, add);
    team.color = None;
    team.friendly_fire = true;
    let mut modify = header.to_vec();
    modify[2] = 2;
    modify.extend([3, 2, 0, 3]);
    assert_eq!(packet(TeamChange::Modify(team))?, modify);
    assert_eq!(packet(TeamChange::Remove("T".into()))?, [1, b'T', 1]);
    assert_eq!(
        packet(TeamChange::Join("T".into(), "β".into()))?,
        [1, b'T', 3, 1, 2, 0xce, 0xb2]
    );
    Ok(())
}
