//! Explicit login routes. A verified route cannot fall back to offline mode.
use super::*;
use crate::protocol::online::{EncryptedStream, OnlineSession};
use std::io::{Read, Write};

pub(super) enum Transport {
    Local(TcpStream),
    Encrypted(EncryptedStream),
    #[cfg(test)]
    Memory(io::Cursor<Vec<u8>>),
}

impl Transport {
    pub fn socket(&self) -> &TcpStream {
        match self {
            Self::Local(s) => s,
            Self::Encrypted(s) => s.socket(),
            #[cfg(test)]
            Self::Memory(_) => panic!("in-memory protocol test has no socket"),
        }
    }
}
impl Read for Transport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Local(s) => s.read(buf),
            Self::Encrypted(s) => s.read(buf),
            #[cfg(test)]
            Self::Memory(s) => s.read(buf),
        }
    }
}
impl Write for Transport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Local(s) => s.write(buf),
            Self::Encrypted(s) => s.write(buf),
            #[cfg(test)]
            Self::Memory(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Local(s) => s.flush(),
            Self::Encrypted(s) => s.flush(),
            #[cfg(test)]
            Self::Memory(s) => s.flush(),
        }
    }
}

pub(super) enum Route {
    Local(LoginSession),
    Verified(OnlineSession, Arc<dyn SessionVerifier + Send + Sync>),
}
impl Route {
    pub fn new(settings: &PlaySettings) -> io::Result<Self> {
        Ok(match &settings.verifier {
            Some(authority) => {
                Self::Verified(OnlineSession::new(settings.threshold)?, authority.clone())
            }
            None => Self::Local(LoginSession::new(settings.threshold)?),
        })
    }

    pub fn accept(&self, stream: TcpStream) -> io::Result<(Connection<Transport>, Profile)> {
        match self {
            Self::Local(session) => {
                let mut connection = Connection::new(stream);
                let profile = session.accept_offline(&mut connection)?;
                Ok((
                    connection.map_stream(Transport::Local),
                    Profile {
                        name: profile.name,
                        id: profile.id,
                        properties: Vec::new(),
                    },
                ))
            }
            Self::Verified(session, verifier) => {
                let (connection, profile) = session.accept(stream, verifier.as_ref())?;
                Ok((connection.map_stream(Transport::Encrypted), profile))
            }
        }
    }
}
