use super::{
    ClientInformation, ConfigurationHandler, ConfigurationRequest, ConfigurationTasks,
    ConfiguredClient,
    tasks::{self, PackReply},
};
use crate::nbt::{Tag, write_network};
use crate::protocol::keepalive::KeepAlive;
use crate::protocol::{Connection, FRAME_LIMIT, Packet, frame, invalid, put_string};
use crate::protocol_game::{ServerboundPongPacket, WireCodec};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Barrier {
    KnownPacks,
    Conduct,
    ResourcePack,
    Finish,
}

pub(super) struct Session<'a, S> {
    pub connection: &'a mut Connection<S>,
    pub info: Option<ClientInformation>,
    pub payloads: Vec<crate::protocol::custom::Payload>,
    pack_status: Option<u8>,
    pending_packs: VecDeque<([u8; 16], u8)>,
    pub handler: Option<&'a mut ConfigurationHandler<'a>>,
    tasks: &'a ConfigurationTasks,
    start: Instant,
    keepalive: KeepAlive,
    socket: Option<fn(&S) -> &TcpStream>,
}

impl<'a, S: Read + Write> Session<'a, S> {
    pub fn new(
        connection: &'a mut Connection<S>,
        tasks: &'a ConfigurationTasks,
        socket: Option<fn(&S) -> &TcpStream>,
        alternative: bool,
    ) -> Self {
        Self {
            connection,
            tasks,
            info: None,
            payloads: Vec::new(),
            pack_status: None,
            pending_packs: VecDeque::new(),
            handler: None,
            start: Instant::now(),
            keepalive: KeepAlive::new(0, alternative),
            socket,
        }
    }

    pub fn into_client(mut self) -> ConfiguredClient<'a, S> {
        self.keepalive.handoff();
        ConfiguredClient {
            connection: self.connection,
            info: self.info,
            payloads: self.payloads,
            pack_status: self.pack_status,
            pending_packs: self.pending_packs,
            start: self.start,
            keepalive: self.keepalive,
        }
    }

    pub fn notify(&mut self, request: ConfigurationRequest) -> io::Result<()> {
        let Some(handler) = self.handler.as_mut() else {
            return Ok(());
        };
        let cookie = matches!(&request, ConfigurationRequest::Cookie(..));
        let packets = match handler(request) {
            Ok(packets) => packets,
            Err(_) if cookie => {
                return self.disconnect("multiplayer.disconnect.unexpected_query_response");
            }
            Err(e) => {
                let reason = Tag::String("Invalid custom payload payload!".into());
                self.connection
                    .send(2, &write_network(&reason).map_err(io::Error::other)?)?;
                return Err(e);
            }
        };
        for packet in packets {
            self.connection.send(packet.id, &packet.payload)?;
            if matches!(packet.id, 8 | 9) {
                ConfigurationTasks::track_pack(
                    &mut self.pending_packs,
                    packet.id == 9,
                    &packet.payload,
                );
            }
            if packet.id == 2 {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "plugin disconnected configuring player",
                ));
            }
        }
        Ok(())
    }

    fn disconnect<T>(&mut self, key: &'static str) -> io::Result<T> {
        let reason = Tag::Compound(
            [("translate", Tag::String(key.into()))]
                .into_iter()
                .collect(),
        );
        self.connection
            .send(2, &write_network(&reason).map_err(io::Error::other)?)?;
        Err(io::Error::new(io::ErrorKind::ConnectionAborted, key))
    }

    pub fn optional_tasks(&mut self) -> io::Result<()> {
        let language = self
            .info
            .as_ref()
            .map_or("en_us", |info| info.language.as_str());
        if let Some(text) = self.tasks.conduct(language) {
            if text.encode_utf16().count() > 32767 {
                return self.disconnect("multiplayer.disconnect.configuration_error");
            }
            let mut payload = Vec::new();
            put_string(&mut payload, text);
            self.connection.send(20, &payload)?;
            self.wait_for(Barrier::Conduct)?;
        }
        if let Some(pack) = &self.tasks.pack {
            let Some(payload) = &pack.payload else {
                return self.disconnect("multiplayer.disconnect.configuration_error");
            };
            self.connection.send(9, payload)?;
            ConfigurationTasks::track_pack(&mut self.pending_packs, true, payload);
            self.wait_for(Barrier::ResourcePack)?;
        }
        Ok(())
    }

    fn now(&self) -> i64 {
        self.start.elapsed().as_nanos() as i64
    }

    fn receive(&mut self, deadline: Option<Instant>) -> io::Result<Packet> {
        let Some(socket) = self.socket else {
            if self.start.elapsed() >= Duration::from_secs(30) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            return self.connection.receive();
        };
        self.connection.flush_packets()?;
        let mut reader = LiveReader {
            session: self,
            socket,
            deadline,
        };
        let encoded = match frame(&mut reader, FRAME_LIMIT) {
            Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                return self.disconnect("disconnect.timeout");
            }
            result => result?,
        };
        if deadline.is_some_and(|end| Instant::now() >= end)
            || self.keepalive.remaining(self.now()).is_zero()
        {
            return self.disconnect("disconnect.timeout");
        }
        self.connection.decode_frame(&encoded)
    }

    pub fn wait_for(&mut self, expected: Barrier) -> io::Result<()> {
        // Sending the terminal packet closes the outbound listener. Accept
        // replies already in flight, without issuing any new challenges.
        let deadline =
            (expected == Barrier::Finish).then(|| Instant::now() + Duration::from_secs(15));
        let mut budget = 64;
        while budget != 0 {
            let packet = self.receive(deadline)?;
            let body = packet.payload.as_slice();
            budget -= 1;
            match packet.id {
                0 => {
                    let info = ClientInformation::decode(body)?;
                    if self.handler.is_some() {
                        self.notify(ConfigurationRequest::Client(info.clone()))?;
                    }
                    self.info = Some(info);
                }
                1 => {
                    let (key, value) = crate::protocol::custom::cookie(body)?;
                    self.notify(ConfigurationRequest::Cookie(key, value))?;
                    budget += 1;
                }
                2 => {
                    let payload = crate::protocol::custom::Payload::read(body)?;
                    payload.brand()?;
                    if self.handler.is_some() {
                        self.notify(ConfigurationRequest::Message(payload))?;
                    } else {
                        self.payloads.push(payload);
                    }
                }
                4 => {
                    let id = i64::from_be_bytes(
                        body.try_into()
                            .map_err(|_| invalid("invalid keepalive response"))?,
                    );
                    self.keepalive.reply(self.now(), id);
                    // Validly framed replies are governed by the liveness deadline.
                    budget += 1;
                }
                5 => {
                    ServerboundPongPacket::decode(body).map_err(|_| invalid("invalid pong"))?;
                    budget += 1;
                }
                6 => {
                    let Some((id, action)) = ConfigurationTasks::pack_response(body)? else {
                        budget += 1;
                        continue;
                    };
                    if !ConfigurationTasks::accept_pack_response(
                        &mut self.pending_packs,
                        id,
                        action,
                    ) {
                        budget += 1;
                        continue;
                    }
                    self.pack_status = Some(action);
                    if expected == Barrier::ResourcePack {
                        match tasks::pack_reply(self.tasks.pack.as_ref(), id, action) {
                            PackReply::Ignore | PackReply::Wait => (),
                            PackReply::Finish => return Ok(()),
                            PackReply::Disconnect => {
                                return self
                                    .disconnect("multiplayer.requiredTexturePrompt.disconnect");
                            }
                        }
                    }
                }
                // The vanilla snapshot always offers zero known packs.
                7 if expected == Barrier::KnownPacks && body == [0] => return Ok(()),
                9 if expected == Barrier::Conduct && body.is_empty() => return Ok(()),
                3 if expected == Barrier::Finish && body.is_empty() => return Ok(()),
                _ => return Err(invalid("invalid configuration response")),
            }
        }
        Err(invalid("too many configuration packets"))
    }
}

/// Keep the current frame and cipher position across polling timeouts. The
/// listener runs between partial reads, including inside the VarInt prefix.
struct LiveReader<'a, 'b, S> {
    session: &'a mut Session<'b, S>,
    socket: fn(&S) -> &TcpStream,
    deadline: Option<Instant>,
}

impl<S: Read + Write> Read for LiveReader<'_, '_, S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let now = self.session.now();
            let remaining = self.session.keepalive.remaining(now);
            if remaining.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let timeout = if let Some(end) = self.deadline {
                let finish_remaining = end.saturating_duration_since(Instant::now());
                if finish_remaining.is_zero() {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                remaining.min(finish_remaining)
            } else {
                let poll = self.session.keepalive.poll(now);
                if let Some(id) = poll.challenge {
                    self.session.connection.send(4, &id.to_be_bytes())?;
                }
                remaining.min(Duration::from_secs(1))
            };
            let stream = &mut self.session.connection.stream;
            (self.socket)(stream).set_read_timeout(Some(timeout))?;
            match stream.read(buf) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                result => return result,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn pair() -> (Connection<TcpStream>, Connection<TcpStream>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let (server, _) = listener.accept().unwrap();
        (Connection::new(client), Connection::new(server))
    }

    #[test]
    fn finish_deadline_applies_inside_prefix_and_payload() {
        let tasks = ConfigurationTasks::default();
        for partial in [&[0x80][..], &[1], &[9, 4, 0, 0]] {
            let (mut client, mut server) = pair();
            client.stream().write_all(partial).unwrap();
            let mut session = Session::new(&mut server, &tasks, Some(|stream| stream), false);
            let result = session.receive(Some(Instant::now() + Duration::from_millis(30)));
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
            let packet = client.receive().unwrap();
            assert_eq!(packet.id, 2);
            assert_eq!(
                packet.payload,
                b"\x0a\x08\x00\x09translate\x00\x12disconnect.timeout\x00"
            );
        }
    }

    #[test]
    fn both_modes_ignore_a_foreign_reply_during_configuration() {
        let tasks = ConfigurationTasks::default();
        for alternative in [false, true] {
            let (mut client, mut server) = pair();
            client.send(4, &(-1_i64).to_be_bytes()).unwrap();
            client.send(7, &[0]).unwrap();
            let mut session = Session::new(&mut server, &tasks, Some(|stream| stream), alternative);
            session.wait_for(Barrier::KnownPacks).unwrap();
        }
    }

    #[test]
    fn configuration_pong_is_a_no_op_and_requires_exactly_four_bytes() {
        let tasks = ConfigurationTasks::default();
        for size in 0..=5 {
            let (mut client, mut server) = pair();
            if size == 4 {
                for id in i32::MIN..i32::MIN + 64 {
                    client.send(5, &id.to_be_bytes()).unwrap();
                }
                client.send(7, &[0]).unwrap();
            } else {
                client.send(5, &vec![0; size]).unwrap();
            }
            let mut session = Session::new(&mut server, &tasks, Some(|stream| stream), false);
            let result = session.wait_for(Barrier::KnownPacks);
            if size == 4 {
                result.unwrap();
            } else {
                let error = result.unwrap_err();
                assert_eq!(error.kind(), io::ErrorKind::InvalidData);
                assert_eq!(error.to_string(), "invalid pong");
            }
            drop(server);
            assert_eq!(client.stream().read(&mut [0]).unwrap(), 0);
        }
    }
}
