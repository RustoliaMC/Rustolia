use super::*;
use std::collections::HashMap;
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Condvar, LazyLock, Mutex, Weak};
use std::time::{Duration, Instant};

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

    fn login(&self, connection: &mut Connection<TcpStream>) -> io::Result<Profile> {
        let hello = connection.receive()?;
        if hello.id == 4 {
            return unexpected(connection);
        }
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
        let mut success = profile.id.to_vec();
        put_string(&mut success, &profile.name);
        success.push(0); // empty properties
        success.extend_from_slice(&self.id);
        finish(connection, self.threshold, &success)?;
        Ok(profile)
    }
}

pub(super) trait LoginStream: Read + Write + Send {
    fn socket(&self) -> &TcpStream;
    fn view(&self) -> io::Result<Box<dyn LoginStream>>;
}

impl LoginStream for TcpStream {
    fn socket(&self) -> &TcpStream {
        self
    }
    fn view(&self) -> io::Result<Box<dyn LoginStream>> {
        Ok(Box::new(self.try_clone()?))
    }
}

impl LoginStream for online::EncryptedStream {
    fn socket(&self) -> &TcpStream {
        self.socket()
    }
    fn view(&self) -> io::Result<Box<dyn LoginStream>> {
        Ok(Box::new(self.login_view()?))
    }
}

thread_local! {
    static ADMISSION: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

static LOGINS: LazyLock<Mutex<HashMap<i32, Weak<LoginCookies>>>> = LazyLock::new(Default::default);

#[derive(Default)]
struct Pending {
    keys: HashMap<String, usize>,
    outstanding: usize,
    callbacks: usize,
    closed: bool,
    failed: bool,
}

/// Admission callbacks can run on the login worker or the reserved player's
/// owner. Only the cookie reader reads frames until all callbacks have returned.
pub struct LoginCookies {
    id: i32,
    peer: SocketAddr,
    deadline: Instant,
    reader: Mutex<Box<dyn LoginStream>>,
    writer: Mutex<Connection<Box<dyn LoginStream>>>,
    pending: Mutex<Pending>,
    changed: Condvar,
}

impl LoginCookies {
    /// Called by the handshake listener on this connection's login worker.
    pub fn begin_admission() {
        ADMISSION.set(Some(Instant::now() + Duration::from_secs(30)));
    }

    pub(crate) fn during_admission<T>(authenticate: impl FnOnce() -> T) -> T {
        if ADMISSION.get().is_none() {
            Self::begin_admission();
        }
        let result = authenticate();
        ADMISSION.set(None);
        result
    }

    pub fn for_peer(peer: SocketAddr) -> Option<i32> {
        let logins = LOGINS.lock().ok()?;
        logins
            .iter()
            .find_map(|(&id, weak)| (weak.upgrade()?.peer == peer).then_some(id))
    }

    pub fn get(id: i32) -> Option<Arc<Self>> {
        LOGINS.lock().ok()?.get(&id)?.upgrade()
    }

    fn remaining(&self) -> io::Result<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|t| !t.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }

    pub fn request(&self, key: &str) -> io::Result<()> {
        let key =
            crate::commands::stopwatch_id(key).ok_or_else(|| invalid("invalid cookie key"))?;
        let mut pending = self.pending.lock().unwrap();
        if pending.closed || pending.failed || pending.outstanding >= 1024 || key.len() > 32767 {
            return Err(invalid("login cookie request unavailable"));
        }
        let mut writer = self.writer.lock().unwrap();
        writer
            .stream()
            .socket()
            .set_write_timeout(Some(self.remaining()?))?;
        let mut body = Vec::new();
        put_string(&mut body, &key);
        if let Err(error) = writer.send(5, &body) {
            pending.failed = true;
            self.changed.notify_all();
            return Err(error);
        }
        *pending.keys.entry(key).or_default() += 1;
        pending.outstanding += 1;
        Ok(())
    }

    fn fail(&self, pending: &mut Pending, timeout: bool) {
        if pending.failed {
            return;
        }
        pending.failed = true;
        let mut reason = Vec::new();
        put_string(
            &mut reason,
            if timeout {
                r#"{"translate":"multiplayer.disconnect.slow_login"}"#
            } else {
                r#"{"translate":"multiplayer.disconnect.unexpected_query_response"}"#
            },
        );
        let _ = self.writer.lock().unwrap().send(0, &reason);
        self.changed.notify_all();
    }

    pub fn next_response(&self) -> io::Result<(String, Option<Vec<u8>>)> {
        struct Timed<'a>(&'a LoginCookies, &'a mut dyn LoginStream);
        impl Read for Timed<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.1
                    .socket()
                    .set_read_timeout(Some(self.0.remaining()?))?;
                self.1.read(buf)
            }
        }
        let mut reader = self.reader.lock().unwrap();
        {
            let state = self.pending.lock().unwrap();
            if state.closed || state.failed || state.keys.is_empty() {
                return Err(invalid("no pending login cookie"));
            }
        }
        let result = (|| {
            let packet = frame(
                &mut Timed(self, reader.as_mut()),
                32767 * 3 + custom::MAX_COOKIE + 16,
            )?;
            let mut bytes = packet.as_slice();
            if varint(&mut bytes, 5)? != 4 {
                return Err(invalid("expected login cookie"));
            }
            let (key, value) = custom::cookie(bytes)?;
            let mut pending = self.pending.lock().unwrap();
            let count = pending
                .keys
                .get_mut(&key)
                .ok_or_else(|| invalid("unexpected cookie"))?;
            *count -= 1;
            if *count == 0 {
                pending.keys.remove(&key);
            }
            pending.callbacks += 1;
            Ok((key, value))
        })();
        if let Err(error) = &result {
            let mut pending = self.pending.lock().unwrap();
            self.fail(
                &mut pending,
                matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ),
            );
        }
        result
    }

    pub fn callback_complete(&self) -> bool {
        let mut pending = self.pending.lock().unwrap();
        if pending.callbacks == 0 {
            return false;
        }
        pending.callbacks -= 1;
        pending.outstanding -= 1;
        self.changed.notify_all();
        true
    }

    fn wait(&self) -> io::Result<()> {
        let mut pending = self.pending.lock().unwrap();
        while pending.outstanding > 0 && !pending.failed {
            let Ok(remaining) = self.remaining() else {
                self.fail(&mut pending, true);
                return Err(io::ErrorKind::TimedOut.into());
            };
            pending = self.changed.wait_timeout(pending, remaining).unwrap().0;
        }
        pending.closed = true;
        if pending.failed {
            return Err(invalid("login cookie exchange failed"));
        }
        if self.remaining().is_err() {
            self.fail(&mut pending, true);
            return Err(io::ErrorKind::TimedOut.into());
        }
        drop(pending);
        let reader = self.reader.lock().unwrap();
        reader
            .socket()
            .set_read_timeout(Some(Duration::from_secs(15)))?;
        reader
            .socket()
            .set_write_timeout(Some(Duration::from_secs(15)))
    }
}

pub(super) struct PendingLogin {
    cookies: Arc<LoginCookies>,
    threshold: i32,
    success: Vec<u8>,
}

impl Drop for PendingLogin {
    fn drop(&mut self) {
        LOGINS.lock().unwrap().remove(&self.cookies.id);
    }
}

pub(super) fn unexpected<T>(connection: &mut Connection<impl Read + Write>) -> io::Result<T> {
    let mut reason = Vec::new();
    put_string(
        &mut reason,
        r#"{"translate":"multiplayer.disconnect.unexpected_query_response"}"#,
    );
    connection.send(0, &reason)?;
    Err(invalid("unexpected login cookie response"))
}

pub(super) fn finish(
    connection: &mut Connection<impl LoginStream>,
    threshold: i32,
    success: &[u8],
) -> io::Result<()> {
    let Some(deadline) = ADMISSION.take() else {
        return connection.login_success(threshold, success);
    };
    static NEXT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let cookies = Arc::new(LoginCookies {
        id,
        deadline,
        peer: connection.stream().socket().peer_addr()?,
        reader: Mutex::new(connection.stream().view()?),
        writer: Mutex::new(Connection::new(connection.stream().view()?)),
        pending: Mutex::default(),
        changed: Condvar::new(),
    });
    LOGINS.lock().unwrap().insert(id, Arc::downgrade(&cookies));
    connection.login = Some(PendingLogin {
        cookies,
        threshold,
        success: success.to_vec(),
    });
    Ok(())
}

impl<S: Read + Write> Connection<S> {
    pub(crate) fn replace_login_profile(
        &mut self,
        profile: &online::AuthenticatedProfile,
    ) -> io::Result<()> {
        let login = self
            .login
            .as_mut()
            .ok_or_else(|| invalid("login already acknowledged"))?;
        let (_, session) = login
            .success
            .split_last_chunk::<16>()
            .ok_or_else(|| invalid("missing login session ID"))?;
        login.success = profile
            .encode(&profile.name, session)
            .ok_or_else(|| invalid("invalid pre-login profile"))?;
        Ok(())
    }

    pub(crate) fn resume_login(&mut self) -> io::Result<()> {
        if let Some(login) = self.login.take() {
            login.cookies.wait()?;
            self.login_success(login.threshold, &login.success)?;
        }
        Ok(())
    }

    pub(crate) fn reject_login(&mut self, json: &str) -> io::Result<()> {
        if let Some(login) = self.login.take() {
            login.cookies.wait()?;
        }
        let mut payload = Vec::new();
        put_string(&mut payload, json);
        self.send(0, &payload)
    }

    fn login_success(&mut self, threshold: i32, success: &[u8]) -> io::Result<()> {
        if threshold >= 0 {
            let mut data = Vec::new();
            put_varint(&mut data, threshold as usize);
            self.send(3, &data)?;
            self.set_compression(threshold);
        }
        self.send(2, success)?;
        let ack = self.receive()?;
        if ack.id == 4 {
            return unexpected(self);
        }
        if ack.id != 3 || !ack.payload.is_empty() {
            return Err(invalid("expected login acknowledgement"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn pair() -> io::Result<(Connection<TcpStream>, Connection<TcpStream>)> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let client = TcpStream::connect(listener.local_addr()?)?;
        client.set_read_timeout(Some(Duration::from_secs(3)))?;
        Ok((
            Connection::new(listener.accept()?.0),
            Connection::new(client),
        ))
    }

    fn hello(client: &mut Connection<TcpStream>) -> io::Result<()> {
        let mut data = Vec::new();
        put_string(&mut data, "CookieProbe");
        data.extend([0; 16]);
        client.send(0, &data)
    }

    fn reply(key: &str, body: &[u8]) -> Vec<u8> {
        let mut data = Vec::new();
        put_string(&mut data, key);
        data.extend(body);
        data
    }

    #[test]
    fn prelogin_profile_replaces_the_pending_success_packet() -> io::Result<()> {
        let (mut server, mut client) = pair()?;
        hello(&mut client)?;
        LoginCookies::begin_admission();
        let login = LoginSession::new(-1)?;
        login.accept_offline(&mut server)?;
        let profile = online::AuthenticatedProfile {
            name: "Edited".into(),
            id: [42; 16],
            properties: vec![online::ProfileProperty {
                name: "textures".into(),
                value: "data".into(),
                signature: Some("sig".into()),
            }],
        };
        server.replace_login_profile(&profile)?;
        let finish = std::thread::spawn(move || server.resume_login());
        let packet = client.receive()?;
        assert_eq!(packet.id, 2);
        let mut data = &packet.payload[16..];
        assert_eq!(packet.payload[..16], profile.id);
        assert_eq!(read_string(&mut data, 16)?, "Edited");
        assert_eq!(varint(&mut data, 5)?, 1);
        assert_eq!(read_string(&mut data, 64)?, "textures");
        assert_eq!(read_string(&mut data, 32767)?, "data");
        assert_eq!(data.split_off(..1).unwrap(), [1]);
        assert_eq!(read_string(&mut data, 1024)?, "sig");
        assert_eq!(data, login.id);
        client.send(3, &[])?;
        finish.join().unwrap()?;
        Ok(())
    }

    #[test]
    fn login_waits_for_matching_callbacks_then_compresses_and_resumes() -> io::Result<()> {
        let (mut server, mut client) = pair()?;
        hello(&mut client)?;
        LoginCookies::begin_admission();
        LoginSession::new(1)?.accept_offline(&mut server)?;
        let token = LoginCookies::for_peer(client.stream().local_addr()?).unwrap();
        let cookies = LoginCookies::get(token).unwrap();
        for name in ["probe:a", "probe:b", "probe:a"] {
            cookies.request(name)?;
            let packet = client.receive()?;
            assert_eq!((packet.id, packet.payload), (5, reply(name, &[])));
        }
        let login = std::thread::spawn(move || server.resume_login());
        for (key, body, value) in [
            ("probe:b", &[1, 0][..], Some(vec![])),
            ("probe:a", &[0][..], None),
            ("probe:a", &[1, 1, 42][..], Some(vec![42])),
        ] {
            client.send(4, &reply(key, body))?;
            assert_eq!(cookies.next_response()?, (key.into(), value.clone()));
            if value == Some(vec![42]) {
                cookies.request("probe:follow")?;
            }
            assert!(cookies.callback_complete());
        }
        assert_eq!(client.receive()?.id, 5);
        client.send(4, &reply("probe:follow", &[0]))?;
        cookies.next_response()?;
        assert!(cookies.callback_complete());
        assert_eq!(client.receive()?.id, 3);
        client.set_compression(1);
        assert_eq!(client.receive()?.id, 2);
        client.send(3, &[])?;
        login.join().unwrap()?;
        assert!(LoginCookies::get(token).is_none());
        assert!(cookies.request("probe:late").is_err());
        Ok(())
    }

    #[test]
    fn bad_cookie_disconnects_instead_of_reaching_success() -> io::Result<()> {
        for body in [
            reply("probe:other", &[0]),
            reply("probe:a", &[1, 0x81, 40]),
            reply("probe:a", &[0, 4]),
        ] {
            let (mut server, mut client) = pair()?;
            LoginCookies::begin_admission();
            finish(&mut server, -1, &[])?;
            let cookies = &server.login.as_ref().unwrap().cookies;
            cookies.request("probe:a")?;
            assert_eq!(client.receive()?.id, 5);
            client.send(4, &body)?;
            assert!(cookies.next_response().is_err());
            assert_eq!(client.receive()?.id, 0);
            assert!(server.resume_login().is_err());
        }
        Ok(())
    }

    #[test]
    fn pending_cookie_cannot_reset_the_login_deadline() -> io::Result<()> {
        let (mut server, mut client) = pair()?;
        ADMISSION.set(Some(Instant::now() + Duration::from_millis(100)));
        finish(&mut server, -1, &[])?;
        server.login.as_ref().unwrap().cookies.request("probe:a")?;
        assert_eq!(
            server.resume_login().unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        assert_eq!(client.receive()?.id, 5);
        let disconnect = client.receive()?;
        assert_eq!(disconnect.id, 0);
        assert!(read_string(&mut disconnect.payload.as_slice(), 128)?.contains("slow_login"));
        Ok(())
    }

    #[test]
    fn forwarded_identity_is_fixed_before_cookie_requests() -> io::Result<()> {
        let (server, mut client) = pair()?;
        hello(&mut client)?;
        LoginCookies::begin_admission();
        let (mut server, forwarded) = online::ForwardedSession::new(-1)?.accept(
            server.into_inner(),
            &proxy::ProxyForwarding::BungeeCord,
            "host\u{0}127.0.0.1\u{0}11111111111111111111111111111111",
        )?;
        assert_eq!(forwarded.profile.id, [0x11; 16]);
        let cookies = &server.login.as_ref().unwrap().cookies;
        cookies.request("probe:forwarded")?;
        assert_eq!(client.receive()?.id, 5);
        client.send(4, &reply("probe:forwarded", &[0]))?;
        cookies.next_response()?;
        assert!(cookies.callback_complete());
        client.send(3, &[])?;
        server.resume_login()?;
        assert_eq!(client.receive()?.id, 2);
        Ok(())
    }
}
