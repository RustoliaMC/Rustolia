use aes::{Aes128, cipher::KeyIvInit};
use cfb8::{Decryptor, Encryptor};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};

/// Independent continuous CFB8 streams. The encrypted region includes each
/// length prefix, compression marker and packet body after the key response.
pub struct EncryptedStream {
    socket: TcpStream,
    ciphers: Box<CipherState>,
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
        Ok(Self {
            socket,
            ciphers: Box::new(CipherState {
                read: Decryptor::new_from_slices(secret, secret).map_err(invalid_length)?,
                write: Encryptor::new_from_slices(secret, secret).map_err(invalid_length)?,
                buffer: [0; 8192],
            }),
            failed: false,
        })
    }

    fn ensure_open(&self) -> io::Result<()> {
        if self.failed {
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
        let size = output.len().min(self.ciphers.buffer.len());
        let n = self.socket.read(&mut output[..size])?;
        self.ciphers.read.decrypt(&mut output[..n]);
        Ok(n)
    }
}

impl Write for EncryptedStream {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        self.ensure_open()?;
        let n = input.len().min(self.ciphers.buffer.len());
        let ciphertext = &mut self.ciphers.buffer[..n];
        ciphertext.copy_from_slice(&input[..n]);
        self.ciphers.write.encrypt(ciphertext);
        // A failed partial write cannot be retried after advancing the cipher.
        if let Err(error) = self.socket.write_all(ciphertext) {
            return Err(self.abort(error));
        }
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.ensure_open()?;
        self.socket.flush()
    }
}
