use super::{containers::VisitWord, visit_bytes};
use rustolia::{play::PluginBlockError, protocol_game::PacketWriter};

pub(crate) fn definitions(key: Option<&str>, visit: VisitWord) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let Some(tree) = &live.advancements else {
        return key.is_none().then_some(0);
    };
    if let Some(key) = key {
        let node = tree.get(key)?;
        let mut header = PacketWriter::new();
        header.put(&[u8::from(node.announces())]).ok()?;
        header.var_int(node.criteria.len() as i32).ok()?;
        for name in &node.criteria {
            header.string(name, 32767).ok()?;
        }
        let mut bytes = header.finish();
        bytes.extend_from_slice(node.wire_definition());
        visit_bytes(&bytes, visit)
    } else {
        let keys = tree
            .definitions()
            .map(|node| node.id.as_str())
            .collect::<Vec<_>>();
        visit_bytes(keys.join("\n").as_bytes(), visit)
    }
}

pub(crate) fn progress(id: i32, key: &str, visit: VisitWord) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    match live.players.plugin_advancement_progress(id, key) {
        Ok((done, times)) => {
            let mut bytes = Vec::with_capacity(1 + times.len() * 8);
            bytes.push(u8::from(done));
            for time in times {
                bytes.extend(time.unwrap_or(-1).to_be_bytes());
            }
            visit_bytes(&bytes, visit)
        }
        Err(PluginBlockError::WrongOwner) => Some(-2),
        Err(PluginBlockError::Unavailable) => None,
    }
}

pub(crate) fn change(id: i32, key: &str, criterion: &str, grant: bool) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    match live
        .players
        .plugin_change_advancement(id, key, criterion, grant)
    {
        Ok(changed) => Some(i32::from(changed)),
        Err(PluginBlockError::WrongOwner) => Some(-2),
        Err(PluginBlockError::Unavailable) => None,
    }
}
