use super::{
    NetworkError, Result,
    protocol::{ConnectionProtocol, PacketFlow, PacketMetadata},
};
use crate::chat::Component;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    thread::{self, ThreadId},
    time::Instant,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DisconnectionReason {
    Unknown,
    Timeout,
    ResourcePackRejection,
    InvalidCookie,
    DuplicateLoginMessage,
    InvalidPayload,
    GameCause(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct DisconnectionDetails {
    pub reason: Component,
    pub report: Option<PathBuf>,
    pub bug_report_link: Option<String>,
    pub quit_message: Option<Component>,
    pub disconnection_reason: Option<DisconnectionReason>,
}

impl DisconnectionDetails {
    pub fn new(reason: Component) -> Self {
        Self {
            reason,
            report: None,
            bug_report_link: None,
            quit_message: None,
            disconnection_reason: None,
        }
    }
}

pub trait PacketListener {
    fn flow(&self) -> PacketFlow;
    fn protocol(&self) -> ConnectionProtocol;
    fn on_disconnect(&mut self, details: DisconnectionDetails);
    fn is_accepting_messages(&self) -> bool;

    fn should_handle_message(&self, _packet: PacketMetadata) -> bool {
        self.is_accepting_messages()
    }

    fn on_packet_error(&mut self, packet: PacketMetadata, cause: NetworkError) -> Result<()> {
        Err(PacketUtils::make_reported_exception(
            cause,
            Some(packet),
            self,
        ))
    }

    fn create_disconnection_info(
        &self,
        reason: Component,
        _cause: &NetworkError,
    ) -> DisconnectionDetails {
        DisconnectionDetails::new(reason)
    }

    fn fill_crash_report(&self, report: &mut PacketCrashReport) {
        report.protocol = self.protocol();
        report.flow = self.flow();
        self.fill_listener_specific_crash_details(report);
    }

    fn fill_listener_specific_crash_details(&self, _report: &mut PacketCrashReport) {}
}

pub trait ClientboundPacketListener: PacketListener {
    const FLOW: PacketFlow = PacketFlow::Clientbound;
}

pub trait ServerboundPacketListener: PacketListener {
    const FLOW: PacketFlow = PacketFlow::Serverbound;
}

pub trait TickablePacketListener: PacketListener {
    fn tick(&mut self);
}

#[derive(Debug)]
pub struct PacketCrashReport {
    pub title: &'static str,
    pub cause: NetworkError,
    pub packet: Option<PacketMetadata>,
    pub protocol: ConnectionProtocol,
    pub flow: PacketFlow,
    pub listener_details: Vec<(String, String)>,
}

pub struct PacketUtils;

impl PacketUtils {
    pub fn fill_crash_report(
        report: &mut PacketCrashReport,
        listener: &(impl PacketListener + ?Sized),
        packet: Option<PacketMetadata>,
    ) {
        if let Some(packet) = packet {
            report.packet = Some(packet);
        }
        listener.fill_crash_report(report);
    }

    pub fn make_reported_exception(
        cause: NetworkError,
        packet: Option<PacketMetadata>,
        listener: &(impl PacketListener + ?Sized),
    ) -> NetworkError {
        let mut report = match cause {
            NetworkError::Reported(report) => report,
            cause => Box::new(PacketCrashReport {
                title: "Main thread packet handler",
                cause,
                packet: None,
                protocol: listener.protocol(),
                flow: listener.flow(),
                listener_details: Vec::new(),
            }),
        };
        Self::fill_crash_report(&mut report, listener, packet);
        NetworkError::Reported(report)
    }

    /// Canvas checks for a tick thread and routes game packets to the player
    /// scheduler, with configuration and login routed to the server scheduler.
    pub fn ensure_running_on_same_thread(
        is_tick_thread: bool,
        protocol: ConnectionProtocol,
        player: Option<&PacketProcessor>,
        server: &PacketProcessor,
        task: impl FnOnce() -> ListenerAndPacket,
        notify: impl FnOnce(),
    ) -> Result<()> {
        if is_tick_thread {
            return Ok(());
        }
        let target = match protocol {
            ConnectionProtocol::Play => player.ok_or(NetworkError::UnsupportedScheduling)?,
            ConnectionProtocol::Configuration | ConnectionProtocol::Login => server,
            _ => return Err(NetworkError::UnsupportedScheduling),
        };
        if target.schedule_if_possible(task())? {
            notify();
        }
        Err(NetworkError::WrongThread)
    }
}

pub struct ListenerAndPacket {
    pub packet: PacketMetadata,
    pub arrival: Instant,
    run: Box<dyn FnOnce() -> Result<()> + Send>,
}

impl ListenerAndPacket {
    pub fn new<L: PacketListener + Send + 'static>(
        listener: Arc<Mutex<L>>,
        packet: PacketMetadata,
        handle: impl FnOnce(&mut L) -> Result<()> + Send + 'static,
    ) -> Self {
        Self {
            packet,
            arrival: Instant::now(),
            run: Box::new(move || {
                let mut listener = listener.lock().map_err(|_| NetworkError::Poisoned)?;
                if listener.should_handle_message(packet)
                    && let Err(cause) = handle(&mut listener)
                {
                    return listener.on_packet_error(packet, cause);
                }
                Ok(())
            }),
        }
    }

    pub fn handle(self) -> Result<()> {
        (self.run)()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueuedPacket {
    pub packet: PacketMetadata,
    pub arrival: Instant,
}

#[derive(Default)]
struct ProcessorState {
    closed: bool,
    queue: VecDeque<ListenerAndPacket>,
}

pub struct PacketProcessor {
    running_thread: ThreadId,
    state: Mutex<ProcessorState>,
}

impl PacketProcessor {
    pub fn new(running_thread: ThreadId) -> Self {
        Self {
            running_thread,
            state: Mutex::default(),
        }
    }

    fn state(&self) -> Result<MutexGuard<'_, ProcessorState>> {
        self.state.lock().map_err(|_| NetworkError::Poisoned)
    }

    pub fn is_same_thread(&self) -> bool {
        self.running_thread == thread::current().id()
    }

    pub fn is_closed(&self) -> Result<bool> {
        Ok(self.state()?.closed)
    }

    pub fn has_packets(&self) -> Result<bool> {
        Ok(!self.state()?.queue.is_empty())
    }

    pub fn peek(&self) -> Result<Option<QueuedPacket>> {
        let state = self.state()?;
        if state.closed {
            return Ok(None);
        }
        Ok(state.queue.front().map(|task| QueuedPacket {
            packet: task.packet,
            arrival: task.arrival,
        }))
    }

    /// Returns whether the caller should notify the owning thread.
    pub fn schedule_if_possible(&self, packet: ListenerAndPacket) -> Result<bool> {
        let mut state = self.state()?;
        if state.closed {
            return Err(NetworkError::ProcessorClosed);
        }
        let wake = state.queue.is_empty();
        state.queue.push_back(packet);
        Ok(wake)
    }

    pub fn execute_single_packet(&self) -> Result<bool> {
        let task = {
            let mut state = self.state()?;
            if state.closed {
                return Ok(false);
            }
            state.queue.pop_front()
        };
        if let Some(task) = task {
            task.handle()?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn process_queued_packets(&self) -> Result<()> {
        if self.is_closed()? {
            return Ok(());
        }
        loop {
            let task = self.state()?.queue.pop_front();
            match task {
                Some(task) => task.handle()?,
                None => return Ok(()),
            }
        }
    }

    pub fn close(&self) -> Result<()> {
        self.state()?.closed = true;
        Ok(())
    }
}

type SendCallback<P> = dyn FnOnce(Result<()>) -> SendCompletion<P> + Send;

pub struct PacketSendListener<P>(Box<SendCallback<P>>);

pub enum SendCompletion<P> {
    Sent,
    SendFallback(P),
    FireException(NetworkError),
}

impl<P: 'static> PacketSendListener<P> {
    pub fn then_run(run: impl FnOnce() + Send + 'static) -> Self {
        Self(Box::new(move |result| {
            run();
            match result {
                Ok(()) => SendCompletion::Sent,
                Err(cause) => SendCompletion::FireException(cause),
            }
        }))
    }

    pub fn exceptionally_send(fallback: impl FnOnce() -> Option<P> + Send + 'static) -> Self {
        Self(Box::new(move |result| match result {
            Ok(()) => SendCompletion::Sent,
            Err(cause) => match fallback() {
                Some(packet) => SendCompletion::SendFallback(packet),
                None => SendCompletion::FireException(cause),
            },
        }))
    }

    pub fn complete(self, result: Result<()>) -> SendCompletion<P> {
        (self.0)(result)
    }
}
