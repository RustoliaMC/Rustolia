use openssl::symm::{Cipher, Crypter, Mode};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};

/// Independent continuous CFB8 streams. The encrypted region includes each
/// length prefix, compression marker and packet body after the key response.
pub struct EncryptedStream {
    socket: TcpStream,
    read: Crypter,
    write: Crypter,
    buffer: Box<[u8; 8192]>,
    failed: bool,
}

impl EncryptedStream {
    pub(crate) fn socket(&self) -> &TcpStream {
        &self.socket
    }

    pub(super) fn new(socket: TcpStream, secret: &[u8]) -> io::Result<Self> {
        let cipher = Cipher::aes_128_cfb8();
        Ok(Self {
            socket,
            read: Crypter::new(cipher, Mode::Decrypt, secret, Some(secret))?,
            write: Crypter::new(cipher, Mode::Encrypt, secret, Some(secret))?,
            buffer: Box::new([0; 8192]),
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
        let size = output.len().min(self.buffer.len());
        let n = self.socket.read(&mut self.buffer[..size])?;
        if n == 0 {
            return Ok(0);
        }
        match self.read.update(&self.buffer[..n], &mut output[..n]) {
            Ok(written) if written == n => Ok(n),
            _ => Err(self.abort(io::Error::other("decryption failed"))),
        }
    }
}

impl Write for EncryptedStream {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        self.ensure_open()?;
        let n = input.len().min(self.buffer.len());
        if !matches!(self.write.update(&input[..n], &mut self.buffer[..]), Ok(written) if written == n)
        {
            return Err(self.abort(io::Error::other("encryption failed")));
        }
        // A failed partial write cannot be retried after advancing the cipher.
        if let Err(error) = self.socket.write_all(&self.buffer[..n]) {
            return Err(self.abort(error));
        }
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.ensure_open()?;
        self.socket.flush()
    }
}
