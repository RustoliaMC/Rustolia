use super::*;
use crate::registry::{ConfigPacket, RegistrySnapshot};
use std::net::TcpStream;

mod prompt;
mod session;
mod tasks;
use session::{Barrier, Session};
pub use tasks::ConfigurationTasks;

type ConfigureTask = std::rc::Rc<std::cell::OnceCell<std::sync::mpsc::Receiver<bool>>>;

pub(crate) enum ConfigurationRequest {
    Conduct(Option<String>, std::rc::Rc<std::cell::OnceCell<Option<String>>>),
    Configure(ConfigureTask),
    Drain,
    PrepareSpawn,
    Open,
    Links(Option<String>),
    Client(ClientInformation),
    Message(custom::Payload),
    Cookie(String, Option<Vec<u8>>),
}

type ConfigurationHandler<'a> = dyn FnMut(ConfigurationRequest) -> io::Result<Vec<Packet>> + 'a;

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct ClientInformation {
    pub language: String,
    pub view_distance: i8,
    pub chat_visibility: u32,
    pub chat_colors: bool,
    pub skin_parts: u8,
    pub main_hand: u32,
    pub filter_text: bool,
    pub allow_listing: bool,
    pub particles: u32,
}

impl ClientInformation {
    pub fn decode(mut data: &[u8]) -> io::Result<Self> {
        let language = read_string(&mut data, 16)?.to_owned();
        let mut flags = [0; 2];
        data.read_exact(&mut flags[..1])?;
        let view_distance = flags[0] as i8;
        let chat_visibility = varint(&mut data, 5)?;
        data.read_exact(&mut flags)?;
        let [colors, skin_parts] = flags;
        let main_hand = varint(&mut data, 5)?;
        data.read_exact(&mut flags)?;
        let particles = varint(&mut data, 5)?;
        if !data.is_empty() {
            return Err(invalid("trailing client information"));
        }
        Ok(Self {
            language,
            view_distance,
            chat_visibility,
            chat_colors: colors != 0,
            skin_parts,
            main_hand,
            filter_text: flags[0] != 0,
            allow_listing: flags[1] != 0,
            particles,
        })
    }
}

/// Offer a full set of vanilla registries, including entries the client may
/// already have. The two acknowledgement barriers separate protocol states.
pub fn configure(
    connection: &mut Connection<impl Read + Write>,
    registry: &RegistrySnapshot,
) -> io::Result<Option<ClientInformation>> {
    configure_with_brand(connection, registry, "Rustolia")
}

pub fn configure_with_brand(
    connection: &mut Connection<impl Read + Write>,
    registry: &RegistrySnapshot,
    name: &str,
) -> io::Result<Option<ClientInformation>> {
    PreparedConfiguration::build(
        registry.configuration_packets(),
        name,
        connection.compression,
    )?
    .configure(connection)
}

/// A server's brand, compression threshold and vanilla registry frames are
/// immutable for its lifetime. Build the two byte sequences once, before
/// accepting clients. Each connection still encrypts its own stream and
/// independently passes both acknowledgement barriers.
pub(crate) struct PreparedConfiguration {
    compression: Option<usize>,
    offer: Vec<u8>,
    brand_end: usize,
    registries: Vec<u8>,
    finish_offset: usize,
}

pub(crate) struct ConfiguredClient<'a, S> {
    pub connection: &'a mut Connection<S>,
    pub state: ClientState,
}

/// Connection state that outlives the player entity and its region.
pub(crate) struct ClientState {
    pub info: Option<ClientInformation>,
    pub clicks: custom::ClickHandler,
    pub payloads: Vec<crate::protocol::custom::Payload>,
    pub pack_status: Option<u8>,
    pub pending_packs: std::collections::VecDeque<([u8; 16], u8)>,
    pub start: std::time::Instant,
    pub keepalive: keepalive::KeepAlive,
}

impl PreparedConfiguration {
    pub(crate) fn new(registry: &RegistrySnapshot, name: &str, threshold: i32) -> io::Result<Self> {
        Self::build(
            registry.configuration_packets(),
            name,
            usize::try_from(threshold).ok(),
        )
    }

    fn build(packets: &[ConfigPacket], name: &str, compression: Option<usize>) -> io::Result<Self> {
        if name.encode_utf16().count() > 32767 {
            return Err(invalid("server brand too long"));
        }
        let mut encoder = Connection::new(io::Cursor::new(Vec::new()));
        encoder.compression = compression;
        let mut brand = Vec::new();
        put_string(&mut brand, "minecraft:brand");
        put_string(&mut brand, name);
        encoder.send(1, &brand)?;
        let brand_end = encoder.stream.get_ref().len();
        let mut offer = None;
        for packet in packets {
            encoder.send(packet.id, &packet.payload)?;
            if packet.id == 15 {
                if offer.is_some() {
                    return Err(invalid("duplicate pack selection"));
                }
                offer = Some(std::mem::take(&mut encoder.stream).into_inner());
            }
        }
        let finish_offset = encoder.stream.get_ref().len();
        encoder.send(3, &[])?;
        Ok(Self {
            compression,
            brand_end,
            offer: offer.ok_or_else(|| invalid("missing pack selection"))?,
            registries: encoder.into_inner().into_inner(),
            finish_offset,
        })
    }

    fn configure(
        &self,
        connection: &mut Connection<impl Read + Write>,
    ) -> io::Result<Option<ClientInformation>> {
        self.configure_client(connection, &ConfigurationTasks::default(), None, false)
            .map(|client| client.state.info)
    }

    pub(crate) fn configure_client<'a, S: Read + Write>(
        &self,
        connection: &'a mut Connection<S>,
        tasks: &'a ConfigurationTasks,
        socket: Option<fn(&S) -> &TcpStream>,
        alternative: bool,
    ) -> io::Result<ConfiguredClient<'a, S>> {
        self.configure_with_handler(connection, tasks, socket, alternative, None, None)
    }

    pub(crate) fn configure_with_handler<'a, S: Read + Write>(
        &self,
        connection: &'a mut Connection<S>,
        tasks: &'a ConfigurationTasks,
        socket: Option<fn(&S) -> &TcpStream>,
        alternative: bool,
        handler: Option<&'a mut ConfigurationHandler<'a>>,
        previous: Option<ClientState>,
    ) -> io::Result<ConfiguredClient<'a, S>> {
        connection.resume_login()?;
        if self.compression != connection.compression {
            return Err(invalid("configuration compression mismatch"));
        }
        let previous_timeout = socket
            .map(|get| get(connection.stream()).read_timeout())
            .transpose()?;
        let mut session = Session::new(connection, tasks, socket, alternative);
        if let Some(state) = previous {
            session.resume(state);
        }
        session.handler = handler;
        let (brand, offer) = self.offer.split_at(self.brand_end);
        if session.handler.is_some() {
            session.notify(ConfigurationRequest::Open)?;
        }
        session.connection.stream.write_all(brand)?;
        if session.handler.is_some() {
            session.notify(ConfigurationRequest::Links(tasks.bug_link.clone()))?;
        } else if let Some(link) = tasks.bug_link.as_deref() {
            let packet = custom::bug_report_packet(link);
            session.connection.send(packet.id, &packet.payload)?;
        }
        session.connection.stream.write_all(offer)?;
        session.wait_for(Barrier::KnownPacks)?;
        if tasks.is_empty() && session.handler.is_none() {
            session.connection.stream.write_all(&self.registries)?;
        } else {
            let (sync, finish) = self.registries.split_at(self.finish_offset);
            session.connection.stream.write_all(sync)?;
            session.optional_tasks()?;
            let task = ConfigureTask::default();
            session.notify(ConfigurationRequest::Configure(task.clone()))?;
            if let Some(done) = task.get() {
                session.wait_for_configure(done)?;
            }
            session.notify(ConfigurationRequest::PrepareSpawn)?;
            session.connection.stream.write_all(finish)?;
        }
        session.wait_for(Barrier::Finish)?;
        if let (Some(get), Some(timeout)) = (socket, previous_timeout) {
            get(session.connection.stream()).set_read_timeout(timeout)?;
        }
        Ok(session.into_client())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[derive(Default)]
    struct Peer {
        input: Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl Read for Peer {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.input.read(buf)
        }
    }

    impl Write for Peer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.output.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn prepared_frames_match_individual_sends_and_wait_for_each_peer() {
        let packets = [
            ConfigPacket {
                id: 13,
                payload: vec![1, 2],
            },
            ConfigPacket {
                id: 15,
                payload: vec![0],
            },
            ConfigPacket {
                id: 7,
                payload: vec![1; 1000],
            },
            ConfigPacket {
                id: 14,
                payload: vec![4; 500],
            },
        ];
        for threshold in [-1, 0, 256] {
            let mut wire = Connection::new(Cursor::new(Vec::new()));
            wire.set_compression(threshold);
            let prepared =
                PreparedConfiguration::build(&packets, "Rustolia", wire.compression).unwrap();
            wire.send(1, b"\x0fminecraft:brand\x08Rustolia").unwrap();
            for p in &packets {
                wire.send(p.id, &p.payload).unwrap();
            }
            wire.send(3, &[]).unwrap();
            let expected = wire.into_inner().into_inner();
            for allow in [true, false, true] {
                let mut input = Connection::new(Cursor::new(Vec::new()));
                input.set_compression(threshold);
                input.send(7, &[u8::from(!allow)]).unwrap();
                input.send(3, &[]).unwrap();
                let mut conn = Connection::new(Peer {
                    input: Cursor::new(input.into_inner().into_inner()),
                    ..Default::default()
                });
                conn.set_compression(threshold);
                assert_eq!(prepared.configure(&mut conn).is_ok(), allow);
                assert_eq!(
                    conn.into_inner().output,
                    if allow { &expected } else { &prepared.offer }.as_slice()
                );
            }
            let mut wrong = Connection::new(Peer::default());
            wrong.set_compression(threshold + 1);
            assert!(prepared.configure(&mut wrong).is_err());
            assert!(wrong.into_inner().output.is_empty());
        }
    }

    #[test]
    fn configuration_callback_completes_before_spawn_preparation_and_finish() {
        let prepared = PreparedConfiguration::build(
            &[ConfigPacket {
                id: 15,
                payload: vec![0],
            }],
            "Test",
            None,
        )
        .unwrap();
        let mut client = Connection::new(Cursor::new(Vec::new()));
        client.send(7, &[0]).unwrap();
        client.send(3, &[]).unwrap();
        let bytes = client.into_inner().into_inner();
        for disconnect in [false, true] {
            let mut server = Connection::new(Peer {
                input: Cursor::new(bytes.clone()),
                ..Default::default()
            });
            let mut stages = Vec::new();
            let tasks = ConfigurationTasks::default();
            let mut handler = |request| {
                let packet = match request {
                    ConfigurationRequest::Open => {
                        stages.push("open");
                        None
                    }
                    ConfigurationRequest::Configure(_) => {
                        stages.push("configure");
                        Some(Packet {
                            id: if disconnect { 2 } else { 1 },
                            payload: vec![42],
                        })
                    }
                    ConfigurationRequest::PrepareSpawn => {
                        stages.push("spawn");
                        Some(Packet {
                            id: 1,
                            payload: vec![43],
                        })
                    }
                    _ => None,
                };
                Ok(packet.into_iter().collect())
            };
            assert_eq!(
                prepared
                    .configure_with_handler(&mut server, &tasks, None, false, Some(&mut handler), None)
                    .is_ok(),
                !disconnect,
            );
            let mut wire = Connection::new(Cursor::new(server.into_inner().output));
            assert_eq!(wire.receive().unwrap().id, 1);
            assert_eq!(wire.receive().unwrap().id, 15);
            let packet = wire.receive().unwrap();
            assert_eq!(packet.id, if disconnect { 2 } else { 1 });
            assert_eq!(packet.payload, [42]);
            if disconnect {
                assert_eq!(stages, ["open", "configure"]);
            } else {
                assert_eq!(stages, ["open", "configure", "spawn"]);
                let packet = wire.receive().unwrap();
                assert_eq!(packet.id, 1);
                assert_eq!(packet.payload, [43]);
                assert_eq!(wire.receive().unwrap().id, 3);
            }
            assert_eq!(wire.stream().position() as usize, wire.stream().get_ref().len());
        }
    }

    #[test]
    fn configuration_requires_empty_pack_selection_before_finish() {
        let mut data = Connection::new(Cursor::new(Vec::new()));
        data.send(0, b"\x05en_us\x0c\x00\x01\x7f\x01\x00\x01\x00")
            .unwrap();
        data.send(2, b"\x0fminecraft:brand\x07vanilla").unwrap();
        data.send(7, &[0]).unwrap();
        data.send(3, &[]).unwrap();
        let bytes = data.into_inner().into_inner();
        let tasks = ConfigurationTasks::default();
        let mut reader = Connection::new(Cursor::new(bytes));
        let mut session = Session::new(&mut reader, &tasks, None, false);
        session.wait_for(Barrier::KnownPacks).unwrap();
        assert_eq!(session.info.as_ref().unwrap().view_distance, 12);
        assert_eq!(session.info.as_ref().unwrap().skin_parts, 127);
        session.wait_for(Barrier::Finish).unwrap();
        for bytes in [vec![1, 3], vec![2, 7, 1], vec![2, 7, 128], vec![2, 0, 0]] {
            let mut reader = Connection::new(Cursor::new(bytes));
            assert!(
                Session::new(&mut reader, &tasks, None, false)
                    .wait_for(Barrier::KnownPacks)
                    .is_err()
            );
        }
    }

    #[test]
    fn conduct_edits_control_the_document_and_acceptance_barrier() {
        let directory = tempfile::tempdir().unwrap();
        let codes = directory.path().join("codeofconduct");
        std::fs::create_dir(&codes).unwrap();
        std::fs::write(codes.join("en_us.txt"), "Original").unwrap();
        let properties = crate::properties::ServerProperties::from_bytes(
            b"enable-code-of-conduct=true\n",
        ).unwrap();
        let configured = ConfigurationTasks::load(&properties, directory.path()).unwrap();
        let empty = ConfigurationTasks::default();
        let prepared = PreparedConfiguration::build(&[
            ConfigPacket { id: 15, payload: vec![0] },
            ConfigPacket { id: 14, payload: vec![0] },
        ], "Test", None).unwrap();
        for (tasks, original, replacement, ack) in [
            (&configured, Some("Original"), Some("Edited\nContents"), true),
            (&configured, Some("Original"), Some("Edited\nContents"), false),
            (&configured, Some("Original"), None, false),
            (&empty, None, Some("Added"), true),
        ] {
            let mut client = Connection::new(Cursor::new(Vec::new()));
            client.send(7, &[0]).unwrap();
            if ack {
                client.send(9, &[]).unwrap();
            }
            client.send(3, &[]).unwrap();
            let mut server = Connection::new(Peer {
                input: Cursor::new(client.into_inner().into_inner()),
                ..Default::default()
            });
            let mut calls = 0;
            let mut handler = |request| {
                if let ConfigurationRequest::Conduct(text, decision) = request {
                    calls += 1;
                    assert_eq!(text.as_deref(), original);
                    decision.set(replacement.map(str::to_owned)).unwrap();
                }
                Ok(Vec::new())
            };
            assert_eq!(prepared.configure_with_handler(
                &mut server, tasks, None, false, Some(&mut handler), None,
            ).is_ok(), replacement.is_none() || ack);
            assert_eq!(calls, 1);
            let mut wire = Connection::new(Cursor::new(server.into_inner().output));
            for id in [1, 15, 14] {
                assert_eq!(wire.receive().unwrap().id, id);
            }
            if let Some(text) = replacement {
                let packet = wire.receive().unwrap();
                assert_eq!(packet.id, 20);
                assert_eq!(read_string(&mut packet.payload.as_slice(), 32767).unwrap(), text);
            }
            if replacement.is_none() || ack {
                assert_eq!(wire.receive().unwrap().id, 3);
            }
            assert_eq!(wire.stream().position() as usize, wire.stream().get_ref().len());
        }
    }

    #[test]
    fn conduct_and_resource_pack_run_in_order_before_finish() {
        use crate::properties::ServerProperties;
        let root = tempfile::tempdir().unwrap();
        let codes = root.path().join("codeofconduct");
        std::fs::create_dir(&codes).unwrap();
        std::fs::write(codes.join("en_us.txt"), "Be kind").unwrap();
        let properties = ServerProperties::from_bytes(
            b"enable-code-of-conduct=true\nresource-pack=https://example.invalid/pack\nrequire-resource-pack=true\n",
        ).unwrap();
        let tasks = ConfigurationTasks::load(&properties, root.path()).unwrap();
        let packets = [
            ConfigPacket {
                id: 15,
                payload: vec![0],
            },
            ConfigPacket {
                id: 14,
                payload: vec![0],
            },
        ];
        let prepared = PreparedConfiguration::build(&packets, "Test", None).unwrap();
        let run = |inputs: &[(u32, &[u8])], expected: &[u32], success| {
            let mut client = Connection::new(Cursor::new(Vec::new()));
            client.send(7, &[0]).unwrap();
            for (id, data) in inputs {
                client.send(*id, data).unwrap();
            }
            let mut server = Connection::new(Peer {
                input: Cursor::new(client.into_inner().into_inner()),
                ..Default::default()
            });
            let result = prepared.configure_client(&mut server, &tasks, None, false);
            assert_eq!(result.is_ok(), success);
            let mut wire = Connection::new(Cursor::new(server.into_inner().output));
            for id in [1, 15, 14].iter().chain(expected) {
                assert_eq!(wire.receive().unwrap().id, *id);
            }
            assert_eq!(
                wire.stream().position() as usize,
                wire.stream().get_ref().len()
            );
        };
        let status = |action| {
            let mut body = name_uuid(b"https://example.invalid/pack").to_vec();
            body.push(action);
            body
        };
        run(&[(3, &[])], &[20], false);
        run(&[(9, &[0])], &[20], false);
        run(&[(6, &status(0))], &[20], false);
        run(&[(9, &[]), (3, &[])], &[20, 9], false);
        run(&[(9, &[]), (9, &[])], &[20, 9], false);
        run(&[(9, &[]), (6, &status(1))], &[20, 9, 2], false);
        run(&[(9, &[]), (6, &status(0))], &[20, 9, 3], false);
        let mut foreign_decline = status(1);
        foreign_decline[0] ^= 1;
        run(
            &[
                (6, &status(0)),
                (1, b"\x0eminecraft:test\x00"),
                (9, &[]),
                (6, &foreign_decline),
                (6, &status(8)),
                (6, &status(3)),
                (6, &status(3)),
                (6, &status(4)),
                (6, &status(0)),
                (6, &status(0)),
                (6, &status(1)),
                (3, &[]),
            ],
            &[20, 9, 3],
            true,
        );
    }
}
