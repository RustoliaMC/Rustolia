use aes::{Aes128, cipher::KeyIvInit};
use cfb8::{Decryptor, Encryptor};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Ciphertext accepted for a slow client before it is disconnected.
const PENDING_LIMIT: usize = 4 * 1024 * 1024;
/// Queued writes are merged up to this size to avoid tiny socket writes.
const MERGE_LIMIT: usize = 32 * 1024;
/// How long closing a stream waits for queued bytes (such as a Disconnect
/// reason) before the socket is shut down underneath the writer.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Pending {
    chunks: VecDeque<Vec<u8>>,
    bytes: usize,
    closed: bool,
    error: Option<(io::ErrorKind, String)>,
}

struct Shared {
    state: Mutex<Pending>,
    ready: Condvar,
    drained: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Pending> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn stored_error(error: &(io::ErrorKind, String)) -> io::Error {
    io::Error::new(error.0, error.1.clone())
}

/// A FIFO of encrypted bytes written to the socket by a dedicated thread, so a
/// stalled client cannot block the session loop. Exceeding the byte budget or
/// a socket failure fails later writes and the session disconnects.
struct Outbound {
    shared: Arc<Shared>,
    control: TcpStream,
    worker: Option<JoinHandle<()>>,
}

impl Outbound {
    fn new(socket: &TcpStream) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(Pending::default()),
            ready: Condvar::new(),
            drained: Condvar::new(),
        });
        let writer = socket.try_clone()?;
        let control = socket.try_clone()?;
        let worker_shared = shared.clone();
        let worker = thread::Builder::new()
            .name("rustolia-outbound".into())
            .spawn(move || Self::run(writer, &worker_shared))?;
        Ok(Self {
            shared,
            control,
            worker: Some(worker),
        })
    }

    fn run(mut socket: TcpStream, shared: &Shared) {
        loop {
            let chunk = {
                let mut state = shared.lock();
                loop {
                    if state.error.is_some() {
                        return;
                    }
                    if let Some(chunk) = state.chunks.pop_front() {
                        break chunk;
                    }
                    if state.closed {
                        return;
                    }
                    state = shared
                        .ready
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            let result = socket.write_all(&chunk);
            let mut state = shared.lock();
            state.bytes = state.bytes.saturating_sub(chunk.len());
            if let Err(error) = result {
                state.error.get_or_insert((error.kind(), error.to_string()));
                state.chunks.clear();
                state.bytes = 0;
                drop(state);
                let _ = socket.shutdown(Shutdown::Both);
                shared.drained.notify_all();
                return;
            }
            if state.bytes == 0 {
                shared.drained.notify_all();
            }
        }
    }

    fn push(&self, bytes: &[u8]) -> io::Result<()> {
        let mut state = self.shared.lock();
        if let Some(error) = &state.error {
            return Err(stored_error(error));
        }
        if state.closed {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if state.bytes + bytes.len() > PENDING_LIMIT {
            let message = "outbound buffer limit exceeded".to_owned();
            state.error = Some((io::ErrorKind::OutOfMemory, message.clone()));
            state.chunks.clear();
            state.bytes = 0;
            drop(state);
            self.shared.ready.notify_all();
            self.shared.drained.notify_all();
            return Err(io::Error::new(io::ErrorKind::OutOfMemory, message));
        }
        state.bytes += bytes.len();
        let merge = state
            .chunks
            .back()
            .is_some_and(|last| last.len() + bytes.len() <= MERGE_LIMIT);
        if merge {
            if let Some(last) = state.chunks.back_mut() {
                last.extend_from_slice(bytes);
            }
        } else {
            state.chunks.push_back(bytes.to_vec());
        }
        drop(state);
        self.shared.ready.notify_one();
        Ok(())
    }

    fn failed(&self) -> bool {
        self.shared.lock().error.is_some()
    }

    /// Wait a bounded time for queued bytes, then stop and join the writer.
    fn close(&mut self) {
        let Some(worker) = self.worker.take() else {
            return;
        };
        let deadline = Instant::now() + DRAIN_TIMEOUT;
        let mut state = self.shared.lock();
        state.closed = true;
        self.shared.ready.notify_all();
        while state.bytes > 0 && state.error.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self
                .shared
                .drained
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        let stalled = state.bytes > 0 && state.error.is_none();
        drop(state);
        if stalled {
            // Unblock a writer stuck on a dead peer so the join cannot hang.
            let _ = self.control.shutdown(Shutdown::Both);
        }
        let _ = worker.join();
    }
}

impl Drop for Outbound {
    fn drop(&mut self) {
        self.close();
    }
}

/// Independent continuous CFB8 streams. The encrypted region includes each
/// length prefix, compression marker and packet body after the key response.
pub struct EncryptedStream {
    socket: TcpStream,
    ciphers: Arc<Mutex<CipherState>>,
    outbound: Arc<Outbound>,
    failed: bool,
}

struct CipherState {
    read: Decryptor<Aes128>,
    write: Encryptor<Aes128>,
    buffer: [u8; 8192],
}

impl EncryptedStream {
    pub(crate) fn socket(&self) -> &TcpStream {
        &self.socket
    }

    pub(super) fn new(socket: TcpStream, secret: &[u8]) -> io::Result<Self> {
        let invalid_length =
            |_| io::Error::new(io::ErrorKind::InvalidInput, "invalid shared secret length");
        let outbound = Outbound::new(&socket)?;
        Ok(Self {
            socket,
            outbound: Arc::new(outbound),
            ciphers: Arc::new(Mutex::new(CipherState {
                read: Decryptor::new_from_slices(secret, secret).map_err(invalid_length)?,
                write: Encryptor::new_from_slices(secret, secret).map_err(invalid_length)?,
                buffer: [0; 8192],
            })),
            failed: false,
        })
    }

    // Admission may have a cookie reader and writer on separate threads.
    // They must advance the very same cipher streams as the later play connection.
    pub(in crate::protocol) fn login_view(&self) -> io::Result<Self> {
        Ok(Self {
            socket: self.socket.try_clone()?,
            ciphers: self.ciphers.clone(),
            outbound: self.outbound.clone(),
            failed: self.failed,
        })
    }

    fn ensure_open(&self) -> io::Result<()> {
        if self.failed || self.outbound.failed() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(())
    }

    fn abort(&mut self, error: io::Error) -> io::Error {
        self.failed = true;
        let _ = self.socket.shutdown(Shutdown::Both);
        error
    }
}

impl Read for EncryptedStream {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.ensure_open()?;
        if output.is_empty() {
            return Ok(0);
        }
        let size = output.len().min(8192);
        let n = self.socket.read(&mut output[..size])?;
        self.ciphers.lock().unwrap().read.decrypt(&mut output[..n]);
        Ok(n)
    }
}

impl Write for EncryptedStream {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        self.ensure_open()?;
        let mut state = self.ciphers.lock().unwrap();
        let CipherState { buffer, write, .. } = &mut *state;
        let n = input.len().min(buffer.len());
        let ciphertext = &mut buffer[..n];
        ciphertext.copy_from_slice(&input[..n]);
        write.encrypt(ciphertext);
        // The cipher has advanced, so a rejected chunk cannot be retried. The
        // writer thread owns the socket write and reports its failures here.
        if let Err(error) = self.outbound.push(ciphertext) {
            drop(state);
            return Err(self.abort(error));
        }
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.ensure_open()?;
        self.socket.flush()
    }
}
