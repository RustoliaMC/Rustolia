//! Bounded status workers. A partial handshake only occupies one worker.
//! Shutdown interrupts active reads and wakes every idle worker.
use super::{Handshake, Incoming, Login, StatusResponse, serve};
use crate::play::ServerListPingEvents;
use mio::{Events, Interest, Poll, Token, Waker};
use std::io;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};

/// Only one worker waits on the shared listening socket. It releases this
/// lock before reading the handshake, so slow clients never hold the accept
/// lock. Always drain an already queued connection before waiting for a new
/// edge, even when all workers were occupied at the previous notification.
struct Acceptor {
    listener: mio::net::TcpListener,
    poll: Poll,
    events: Events,
}

impl Acceptor {
    fn next(&mut self, state: &State) -> io::Result<Option<TcpStream>> {
        while !state.stop.load(Ordering::Acquire) {
            match self.listener.accept() {
                Ok((stream, _)) => return Ok(Some(stream.into())),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted
                    ) =>
                {
                    continue;
                }
                Err(e) => return Err(e),
            }
            if let Err(e) = self.poll.poll(&mut self.events, None)
                && e.kind() != io::ErrorKind::Interrupted
            {
                return Err(e);
            }
        }
        Ok(None)
    }
}

struct Worker {
    active: Arc<Mutex<Option<TcpStream>>>,
    thread: JoinHandle<io::Result<()>>,
}

// A finished session's JoinHandle can outlive its socket. Clear the shutdown
// clone on every exit, including a panic in a login or play callback.
struct ActiveSocket<'a>(&'a Mutex<Option<TcpStream>>);

impl Drop for ActiveSocket<'_> {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

struct State {
    stop: AtomicBool,
    wake: Waker,
    response: RwLock<Arc<StatusResponse>>,
    sessions: Mutex<Vec<Worker>>,
}

impl State {
    fn launch(
        &self,
        stream: TcpStream,
        handshake: Handshake,
        login: &Arc<Incoming>,
        limit: usize,
    ) -> io::Result<()> {
        let mut sessions = self.sessions.lock().unwrap();
        if self.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        sessions.retain(|worker| !worker.thread.is_finished());
        if sessions.len() >= limit {
            return Ok(());
        }
        let active = Arc::new(Mutex::new(Some(stream.try_clone()?)));
        let slot = active.clone();
        let login = login.clone();
        let thread = thread::Builder::new()
            .name("rustolia-play".into())
            .spawn(move || {
                let _active = ActiveSocket(&slot);
                let _ = login(stream, handshake);
                Ok(())
            })?;
        sessions.push(Worker { active, thread });
        Ok(())
    }
}

#[must_use]
pub struct StatusService {
    address: SocketAddr,
    workers: Vec<Worker>,
    state: Arc<State>,
}

impl StatusService {
    pub fn start(
        listener: TcpListener,
        response: StatusResponse,
        workers: NonZeroUsize,
    ) -> io::Result<Self> {
        Self::with_login(listener, response, workers, None)
    }

    pub fn with_login(
        listener: TcpListener,
        response: StatusResponse,
        workers: NonZeroUsize,
        login: Option<Arc<Login>>,
    ) -> io::Result<Self> {
        let login = login.map(|callback| {
            Arc::new(move |stream: TcpStream, _: Handshake| callback(stream)) as Arc<Incoming>
        });
        Self::bind(listener, response, workers, login, None, false, None)
    }

    pub(crate) fn with_incoming(
        listener: TcpListener,
        response: StatusResponse,
        workers: NonZeroUsize,
        login: Arc<Incoming>,
        ping: Option<ServerListPingEvents>,
    ) -> io::Result<Self> {
        Self::bind(listener, response, workers, Some(login), None, false, ping)
    }

    /// A dedicated server keeps handshakes independent of long-lived play
    /// sessions. Allow a few logins beyond capacity to return a full-server
    /// disconnect, without starting a thread per configured slot at boot.
    pub(crate) fn with_sessions(
        listener: TcpListener,
        response: StatusResponse,
        max_players: Arc<dyn Fn() -> usize + Send + Sync>,
        login: Arc<Incoming>,
        accepts_transfers: bool,
        ping: Option<ServerListPingEvents>,
    ) -> io::Result<Self> {
        const HANDSHAKES: usize = 3;
        Self::bind(
            listener,
            response,
            NonZeroUsize::new(HANDSHAKES).unwrap(),
            Some(login),
            Some(Arc::new(move || max_players().saturating_add(HANDSHAKES))),
            accepts_transfers,
            ping,
        )
    }

    fn bind(
        listener: TcpListener,
        response: StatusResponse,
        workers: NonZeroUsize,
        login: Option<Arc<Incoming>>,
        session_limit: Option<Arc<dyn Fn() -> usize + Send + Sync>>,
        accepts_transfers: bool,
        ping: Option<ServerListPingEvents>,
    ) -> io::Result<Self> {
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let mut listener = mio::net::TcpListener::from_std(listener);
        let poll = Poll::new()?;
        poll.registry()
            .register(&mut listener, Token(0), Interest::READABLE)?;
        let wake = Waker::new(poll.registry(), Token(1))?;
        let acceptor = Arc::new(Mutex::new(Acceptor {
            listener,
            poll,
            events: Events::with_capacity(2),
        }));
        let mut service = Self {
            address,
            workers: Vec::new(),
            state: Arc::new(State {
                stop: AtomicBool::new(false),
                wake,
                response: RwLock::new(Arc::new(response)),
                sessions: Mutex::new(Vec::new()),
            }),
        };
        let login = match (login, session_limit) {
            (Some(login), Some(limit)) => {
                let state = service.state.clone();
                Some(Arc::new(move |stream, handshake| {
                    state.launch(stream, handshake, &login, limit())
                }) as Arc<Incoming>)
            }
            (login, _) => login,
        };
        for i in 0..workers.get() {
            let state = service.state.clone();
            let login = login.clone();
            let ping = ping.clone();
            let socket = acceptor.clone();
            let active = Arc::new(Mutex::new(None));
            let slot = active.clone();
            let thread = thread::Builder::new()
                .name(format!("rustolia-status-{i}"))
                .spawn(move || {
                    while !state.stop.load(Ordering::Acquire) {
                        let Some(stream) = socket.lock().unwrap().next(&state)? else {
                            break;
                        };
                        stream.set_nonblocking(false)?;
                        {
                            let mut current = slot.lock().unwrap();
                            if state.stop.load(Ordering::Acquire) {
                                break;
                            }
                            *current = Some(stream.try_clone()?);
                        }
                        let _active = ActiveSocket(&slot);
                        let snapshot = state.response.read().unwrap().clone();
                        // One invalid or timed-out connection must not terminate a
                        // listener worker or make it log remote-controlled text.
                        let _ = serve(
                            stream,
                            &snapshot,
                            login.as_deref(),
                            accepts_transfers,
                            ping.as_ref(),
                        );
                    }
                    Ok(())
                })?;
            service.workers.push(Worker { active, thread });
        }
        Ok(service)
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn update(&self, response: StatusResponse) {
        *self.state.response.write().unwrap() = Arc::new(response);
    }

    pub fn shutdown(mut self) -> io::Result<()> {
        self.finish()
    }

    fn finish(&mut self) -> io::Result<()> {
        self.state.stop.store(true, Ordering::Release);
        // launch checks stop while holding this same lock, so no later
        // handoff can escape the socket shutdown and thread joins below.
        self.workers
            .append(&mut self.state.sessions.lock().unwrap());
        if self.workers.is_empty() {
            return Ok(());
        }
        let mut result = self.state.wake.wake();
        for worker in &self.workers {
            if let Some(active) = worker.active.lock().unwrap().as_ref() {
                let _ = active.shutdown(Shutdown::Both);
            }
        }
        for worker in self.workers.drain(..) {
            let joined = worker
                .thread
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("status worker panicked")));
            result = result.and(joined);
        }
        result
    }
}

impl Drop for StatusService {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}
