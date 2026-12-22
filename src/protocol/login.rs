use super::*;
use std::net::TcpStream;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub id: [u8; 16],
}

impl Profile {
    /// UUIDUtil.createOfflinePlayerUUID. The client-supplied UUID is not
    /// authoritative for an offline world.
    pub fn offline(name: &str) -> io::Result<Self> {
        if name.is_empty()
            || name.len() > 16
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(invalid("invalid player name"));
        }
        let id = name_uuid(format!("OfflinePlayer:{name}").as_bytes());
        Ok(Self {
            name: name.to_owned(),
            id,
        })
    }
}

/// A shared session ID, allocated once per listening server.
pub struct LoginSession {
    id: [u8; 16],
    threshold: i32,
}

impl LoginSession {
    pub fn new(threshold: i32) -> io::Result<Self> {
        let mut id = [0u8; 16];
        getrandom::fill(&mut id).map_err(|_| io::Error::other("cannot generate session ID"))?;
        id[6] = id[6] & 15 | 0x40;
        id[8] = id[8] & 63 | 0x80;
        Ok(Self { id, threshold })
    }

    pub(crate) fn accept_handled(
        &self,
        stream: TcpStream,
        replacement: online::HandshakeOverride,
    ) -> io::Result<(Connection<TcpStream>, online::AuthenticatedProfile)> {
        online::accept_handled(stream, replacement, self.threshold, &self.id)
    }

    /// Only the local disposable world uses this route. A regular listener
    /// must validate the profile with the session service before login.
    pub fn accept_local(&self, connection: &mut Connection<TcpStream>) -> io::Result<Profile> {
        let stream = connection.stream();
        if !stream.peer_addr()?.ip().is_loopback() || !stream.local_addr()?.ip().is_loopback() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.accept_offline(connection)
    }

    /// Accept an offline login on any configured listener address.
    pub fn accept_offline(&self, connection: &mut Connection<TcpStream>) -> io::Result<Profile> {
        let stream = connection.stream();
        stream.set_read_timeout(Some(Duration::from_secs(15)))?;
        stream.set_write_timeout(Some(Duration::from_secs(15)))?;
        stream.set_nodelay(true)?;
        self.login(connection)
    }

    fn login(&self, connection: &mut Connection<impl Read + Write>) -> io::Result<Profile> {
        let hello = connection.receive()?;
        if hello.id != 0 {
            return Err(invalid("expected login hello"));
        }
        let mut data = hello.payload.as_slice();
        let name = read_string(&mut data, 16)?;
        if data.len() != 16 {
            return Err(invalid("invalid login profile UUID"));
        }
        let profile = match Profile::offline(name) {
            Ok(value) => value,
            Err(error) => {
                let mut reason = Vec::new();
                put_string(&mut reason, r#"{"text":"Invalid player name"}"#);
                connection.send(0, &reason)?;
                return Err(error);
            }
        };
        if self.threshold >= 0 {
            let mut data = Vec::new();
            put_varint(&mut data, self.threshold as usize);
            connection.send(3, &data)?;
            connection.set_compression(self.threshold);
        }
        let mut success = profile.id.to_vec();
        put_string(&mut success, &profile.name);
        success.push(0); // empty properties
        success.extend_from_slice(&self.id);
        connection.send(2, &success)?;
        let ack = connection.receive()?;
        if ack.id != 3 || !ack.payload.is_empty() {
            return Err(invalid("expected login acknowledgement"));
        }
        Ok(profile)
    }
}
