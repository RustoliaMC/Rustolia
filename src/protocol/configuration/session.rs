use super::{
    ClientInformation, ClientState, ConfigurationHandler, ConfigurationRequest, ConfigurationTasks,
    ConfiguredClient,
    tasks::{self, PackReply},
};
use crate::nbt::{Tag, write_network};
use crate::paper_server_runtime::connection::Phase;
use crate::protocol::custom::ClickHandler;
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
    Async,
}

pub(super) struct Session<'a, S> {
    pub connection: &'a mut Connection<S>,
    pub info: Option<ClientInformation>,
    clicks: ClickHandler,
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
            clicks: ClickHandler::new(&tasks.clicks),
            payloads: Vec::new(),
            pack_status: None,
            pending_packs: VecDeque::new(),
            handler: None,
            start: Instant::now(),
            keepalive: KeepAlive::new(0, alternative),
            socket,
        }
    }

    pub fn resume(&mut self, mut state: ClientState) {
        state.keepalive.handoff();
        self.start = state.start;
        self.keepalive = state.keepalive;
        self.info = state.info;
        self.clicks = state.clicks;
        self.pending_packs = state.pending_packs;
        self.pack_status = state.pack_status;
    }

    pub fn into_client(mut self) -> ConfiguredClient<'a, S> {
        self.keepalive.handoff();
        ConfiguredClient {
            connection: self.connection,
            state: ClientState {
                info: self.info,
                clicks: self.clicks,
                payloads: self.payloads,
                pack_status: self.pack_status,
                pending_packs: self.pending_packs,
                start: self.start,
                keepalive: self.keepalive,
            },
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
        let original = self.tasks.conduct(language).map(str::to_owned);
        let decision = std::rc::Rc::new(std::cell::OnceCell::new());
        self.notify(ConfigurationRequest::Conduct(original.clone(), decision.clone()))?;
        if let Some(text) = decision.get().cloned().unwrap_or(original) {
            if text.encode_utf16().count() > 32767 {
                return self.disconnect("multiplayer.disconnect.configuration_error");
            }
            let mut payload = Vec::new();
            put_string(&mut payload, &text);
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
            connection: self.connection,
            start: self.start,
            keepalive: &mut self.keepalive,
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
        self.wait(expected, None)
    }

    pub fn wait_for_configure(&mut self, done: &std::sync::mpsc::Receiver<bool>) -> io::Result<()> {
        self.wait(Barrier::Async, Some(done))
    }

    fn configuration_ready(&mut self) -> io::Result<bool> {
        if self.keepalive.remaining(self.now()).is_zero() {
            return self.disconnect("disconnect.timeout");
        }
        if let Some(id) = self.keepalive.poll(self.now()).challenge {
            self.connection.send(4, &id.to_be_bytes())?;
        }
        self.connection.flush_packets()?;
        if self.connection.has_buffered_input() {
            return Ok(true);
        }
        let socket = self
            .socket
            .ok_or_else(|| invalid("missing configuration socket"))?;
        let socket = socket(self.connection.stream());
        socket.set_read_timeout(Some(Duration::from_millis(10)))?;
        // Peek only for readiness. The configuration reader owns all frame
        // decoding, including partial frames and the encrypted stream position.
        match socket.peek(&mut [0]) {
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(_) => Ok(true),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    fn wait(
        &mut self,
        expected: Barrier,
        task: Option<&std::sync::mpsc::Receiver<bool>>,
    ) -> io::Result<()> {
        // Sending the terminal packet closes the outbound listener. Accept
        // replies already in flight, without issuing any new challenges.
        let deadline =
            (expected == Barrier::Finish).then(|| Instant::now() + Duration::from_secs(15));
        let mut budget = 64;
        while budget != 0 {
            if let Some(task) = task {
                use std::sync::mpsc::TryRecvError;
                let completion = task.try_recv();
                self.notify(ConfigurationRequest::Drain)?;
                match completion {
                    Ok(true) => return Ok(()),
                    Ok(false) | Err(TryRecvError::Disconnected) => {
                        return self.disconnect("multiplayer.disconnect.configuration_error");
                    }
                    Err(TryRecvError::Empty) => (),
                }
                if !self.configuration_ready()? {
                    continue;
                }
            }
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
                8 => {
                    self.clicks.dispatch(Phase::Configuration, body)?;
                }
                9 if expected == Barrier::Conduct && body.is_empty() => return Ok(()),
                3 if expected == Barrier::Finish && body.is_empty() => return Ok(()),
                _ => return Err(invalid("invalid configuration response")),
            }
        }
        Err(invalid("too many configuration packets"))
    }
}

impl ClientState {
    /// The world listener has retired. Only the inbound side is still Play.
    pub(crate) fn start_reconfiguration<S: Read + Write>(
        &mut self,
        connection: &mut Connection<S>,
        socket: fn(&S) -> &TcpStream,
    ) -> io::Result<Packet> {
        use crate::protocol_game::{ClientboundGamePacket, ClientboundStartConfigurationPacket};
        connection.send_game(&ClientboundGamePacket::StartConfiguration(
            ClientboundStartConfigurationPacket {},
        ))?;
        connection.flush_packets()?;
        connection.batching = false;
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let mut reader = LiveReader {
                connection,
                start: self.start,
                keepalive: &mut self.keepalive,
                socket,
                deadline: Some(deadline),
            };
            let bytes = frame(&mut reader, FRAME_LIMIT)?;
            let packet = connection.decode_frame(&bytes)?;
            match packet.id {
                16 => return Ok(packet),
                28 => {
                    let id = i64::from_be_bytes(
                        packet
                            .payload
                            .try_into()
                            .map_err(|_| invalid("invalid keepalive response"))?,
                    );
                    self.keepalive
                        .reply(self.start.elapsed().as_nanos() as i64, id);
                }
                // Movement and other Play packets already in flight have no
                // world owner. Never dispatch them to the new listener.
                _ if crate::protocol_game::SERVERBOUND_TEMPLATE
                    .by_id(packet.id as i32)
                    .is_some() =>
                {
                    ()
                }
                _ => return Err(invalid("invalid packet during reconfiguration")),
            }
        }
    }
}

/// Keep the current frame and cipher position across polling timeouts. The
/// listener runs between partial reads, including inside the VarInt prefix.
struct LiveReader<'a, S> {
    connection: &'a mut Connection<S>,
    start: Instant,
    keepalive: &'a mut KeepAlive,
    socket: fn(&S) -> &TcpStream,
    deadline: Option<Instant>,
}

impl<S: Read + Write> Read for LiveReader<'_, S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let now = self.start.elapsed().as_nanos() as i64;
            let remaining = self.keepalive.remaining(now);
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
                let poll = self.keepalive.poll(now);
                if let Some(id) = poll.challenge {
                    self.connection.send(4, &id.to_be_bytes())?;
                }
                remaining.min(Duration::from_secs(1))
            };
            // A Play read may have consumed part or all of the next frame.
            // These bytes have already passed through the stream cipher.
            if let Some(input) = &mut self.connection.play_input
                && !input.unread.is_empty()
            {
                let count = buf.len().min(input.unread.len());
                buf[..count]
                    .copy_from_slice(&input.bytes[input.unread.start..input.unread.start + count]);
                input.unread.start += count;
                return Ok(count);
            }
            let stream = &mut self.connection.stream;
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
    fn async_configuration_services_cookie_waits_before_spawn_and_finish() -> io::Result<()> {
        use crate::registry::ConfigPacket;
        use std::sync::mpsc;
        use std::thread;

        let (mut server, mut client) = pair();
        let prepared = super::super::PreparedConfiguration::build(
            &[ConfigPacket {
                id: 15,
                payload: vec![0],
            }],
            "Test",
            None,
        )?;
        let client = thread::spawn(move || -> io::Result<()> {
            assert_eq!(client.receive()?.id, 1);
            assert_eq!(client.receive()?.id, 15);
            client.send(7, &[0])?;
            let key = "test:configure";
            let mut cookie = Vec::new();
            put_string(&mut cookie, key);
            for response in [Some(b"ok".as_slice()), None] {
                let packet = client.receive()?;
                assert_eq!((packet.id, packet.payload), (0, cookie.clone()));
                let mut data = cookie.clone();
                match response {
                    Some(bytes) => {
                        data.extend_from_slice(&[1, bytes.len() as u8]);
                        data.extend_from_slice(bytes);
                    }
                    None => data.push(0),
                }
                // A pong can arrive while the callback is blocked.
                client.send(5, &[0; 4])?;
                client.send(1, &data)?;
            }
            assert_eq!(client.receive()?.payload, [42]);
            assert_eq!(client.receive()?.id, 3);
            client.send(3, &[])
        });

        let (queue, packets) = mpsc::channel();
        let (reply, cookies) = mpsc::channel();
        let mut cookies = Some(cookies);
        let mut handler = |request| {
            match request {
                ConfigurationRequest::Configure(task) => {
                    let mut key = Vec::new();
                    put_string(&mut key, "test:configure");
                    let (complete, done) = mpsc::channel();
                    let queue = queue.clone();
                    let cookies = cookies.take().unwrap();
                    thread::spawn(move || {
                        for expected in [Some(b"ok".to_vec()), None] {
                            queue
                                .send(Packet {
                                    id: 0,
                                    payload: key.clone(),
                                })
                                .unwrap();
                            assert_eq!(
                                cookies.recv_timeout(Duration::from_secs(2)).unwrap(),
                                expected
                            );
                        }
                        complete.send(true).unwrap();
                    });
                    assert!(task.set(done).is_ok());
                }
                ConfigurationRequest::Cookie(key, value) => {
                    assert_eq!(key, "test:configure");
                    reply.send(value).unwrap();
                }
                ConfigurationRequest::PrepareSpawn => {
                    return Ok(vec![Packet {
                        id: 1,
                        payload: vec![42],
                    }]);
                }
                _ => (),
            }
            Ok(packets.try_iter().collect())
        };
        let result = prepared
            .configure_with_handler(
                &mut server,
                &ConfigurationTasks::default(),
                Some(|stream| stream),
                false,
                Some(&mut handler),
                None,
            )
            .map(|_| ());
        drop(server);
        result?;
        client.join().unwrap()?;
        Ok(())
    }

    #[test]
    fn configuration_custom_click_runs_before_barriers_and_hands_off_to_play() -> io::Result<()> {
        use crate::paper_server_runtime::connection::ClickKind;
        use crate::protocol::put_varint;
        use std::sync::{Arc, mpsc};
        let mut tasks = ConfigurationTasks::default();
        let (tx, rx) = mpsc::channel();
        let events = tx.clone();
        let callbacks = Arc::get_mut(&mut tasks.clicks).unwrap();
        callbacks.listen(move |phase, click| {
            events
                .send((phase, click.connection, click.key.as_str().to_owned()))
                .unwrap();
        });
        callbacks.register(
            ClickKind::Dialog,
            [-1, 2, 3, 4],
            Some(1),
            Duration::from_secs(30),
            move |phase, click| {
                let response = click.dialog_response().unwrap();
                tx.send((
                    phase,
                    click.connection,
                    response.text("value").unwrap().to_owned(),
                ))
                .unwrap();
            },
        );
        let mut action = Vec::new();
        put_string(&mut action, "paper:dialog_click_callback");
        let tag = write_network(&Tag::Compound(
            [
                ("id", Tag::IntArray(vec![-1, 2, 3, 4])),
                ("value", Tag::String("reply".into())),
            ]
            .into_iter()
            .collect(),
        ))
        .unwrap();
        put_varint(&mut action, tag.len());
        action.extend(tag);
        let (mut peer, mut server) = pair();
        peer.send(8, &action)?;
        peer.send(7, &[0])?;
        peer.send(8, b"\x04test\x01\x00")?;
        peer.send(3, &[])?;
        let mut session = Session::new(&mut server, &tasks, None, false);
        session.wait_for(Barrier::KnownPacks)?;
        session.wait_for(Barrier::Finish)?;
        let client = session.into_client();
        let click = client.state.clicks.dispatch(Phase::Play, &action)?;
        let id = click.connection;
        let key = "paper:dialog_click_callback";
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [
                (Phase::Configuration, id, key.to_owned()),
                (Phase::Configuration, id, "reply".to_owned()),
                (Phase::Configuration, id, "minecraft:test".to_owned()),
                (Phase::Play, id, key.to_owned()),
            ]
        );
        Ok(())
    }

    #[test]
    fn reconfiguration_preserves_compression_read_ahead_and_play_identity() -> io::Result<()> {
        use crate::protocol::configuration::PreparedConfiguration;
        use crate::registry::ConfigPacket;
        let tasks = ConfigurationTasks::default();
        let configuration = PreparedConfiguration::build(
            &[ConfigPacket {
                id: 15,
                payload: vec![0],
            }],
            "Test",
            Some(0),
        )?;
        let (mut peer, mut server) = pair();
        peer.set_compression(0);
        server.set_compression(0);
        let mut state = Session::new(&mut server, &tasks, Some(|s| s), false)
            .into_client()
            .state;
        let handle = state.clicks.handle();
        state.info = Some(ClientInformation::decode(
            b"\x05de_de\x08\x00\x01\x7f\x01\x00\x01\x00",
        )?);
        server.batch_play();
        // Simulate a read containing an old movement, the acknowledgement,
        // both Configuration replies and a new Play frame.
        let mut batch = Connection::new(io::Cursor::new(Vec::new()));
        batch.set_compression(0);
        for (id, body) in [(33, &[0][..]), (16, &[]), (7, &[0]), (3, &[]), (44, &[])] {
            batch.send(id, body)?;
        }
        let bytes = batch.into_inner().into_inner();
        let input = server.play_input.as_mut().unwrap();
        input.bytes[..bytes.len()].copy_from_slice(&bytes);
        input.unread = 0..bytes.len();
        let ack = state.start_reconfiguration(&mut server, |s| s)?;
        assert_eq!((ack.id, ack.payload), (16, Vec::new()));
        let start = peer.receive()?;
        assert_eq!((start.id, start.payload), (120, Vec::new()));
        let client = configuration.configure_with_handler(
            &mut server,
            &tasks,
            Some(|s| s),
            false,
            None,
            Some(state),
        )?;
        for id in [1, 15, 3] {
            assert_eq!(peer.receive()?.id, id);
        }
        assert_eq!(client.state.info.unwrap().language, "de_de");
        assert_eq!(client.state.clicks.handle(), handle);
        client.connection.batch_play();
        assert_eq!(client.connection.receive()?.id, 44);
        client.connection.send(50, &[1])?;
        client.connection.flush_packets()?;
        assert_eq!(peer.receive()?.id, 50);
        Ok(())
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
