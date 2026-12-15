use std::io::{self, ErrorKind};

use super::CreativeStackValidator;

pub const MAX_PACKET_BODY: usize = 8 * 1024 * 1024;
pub(super) const STRING_LIMIT: usize = 32767;
pub(super) const LIST_LIMIT: usize = MAX_PACKET_BODY;

pub(super) fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, reason)
}

pub struct PacketReader<'a, 'c> {
    pub(super) input: &'a [u8],
    pub(super) creative_validator: Option<&'c dyn CreativeStackValidator>,
}

impl<'a, 'c> PacketReader<'a, 'c> {
    pub fn new(
        input: &'a [u8],
        creative_validator: Option<&'c dyn CreativeStackValidator>,
    ) -> io::Result<Self> {
        if input.len() > MAX_PACKET_BODY {
            return Err(invalid("game packet body exceeds limit"));
        }
        Ok(Self {
            input,
            creative_validator,
        })
    }

    pub fn remaining(&self) -> usize {
        self.input.len()
    }

    pub fn take(&mut self, size: usize) -> io::Result<&'a [u8]> {
        let (bytes, tail) = self
            .input
            .split_at_checked(size)
            .ok_or(ErrorKind::UnexpectedEof)?;
        self.input = tail;
        Ok(bytes)
    }

    pub fn finish(self) -> io::Result<()> {
        if !self.input.is_empty() {
            return Err(invalid("trailing bytes in game packet"));
        }
        Ok(())
    }

    fn variable<const BYTES: usize, const LAST: u8>(&mut self) -> io::Result<u64> {
        let mut value = 0;
        for index in 0..BYTES {
            let byte = u8::read(self)?;
            if index == BYTES - 1 && byte > LAST {
                return Err(invalid("variable-length integer overflow"));
            }
            value |= u64::from(byte & 127) << (7 * index);
            if byte & 128 == 0 {
                return Ok(value);
            }
        }
        Err(invalid("unterminated variable-length integer"))
    }

    pub fn var_int(&mut self) -> io::Result<i32> {
        Ok(self.variable::<5, 15>()? as i32)
    }

    pub fn var_long(&mut self) -> io::Result<i64> {
        Ok(self.variable::<10, 1>()? as i64)
    }

    pub fn length(&mut self, maximum: usize, min_bytes_per_item: usize) -> io::Result<usize> {
        let count = usize::try_from(self.var_int()?).map_err(|_| invalid("negative length"))?;
        if count > maximum {
            return Err(invalid("length exceeds codec limit"));
        }
        if count.saturating_mul(min_bytes_per_item) > self.remaining() {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        Ok(count)
    }

    pub fn string(&mut self, max_utf16: usize) -> io::Result<String> {
        let size = self.length(max_utf16.saturating_mul(3), 1)?;
        let text = std::str::from_utf8(self.take(size)?).map_err(|_| invalid("invalid UTF-8"))?;
        if text.encode_utf16().count() > max_utf16 {
            return Err(invalid("string exceeds UTF-16 length limit"));
        }
        Ok(text.to_owned())
    }
}

#[derive(Default)]
pub struct PacketWriter {
    data: Vec<u8>,
}

impl PacketWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() > MAX_PACKET_BODY - self.data.len() {
            return Err(invalid("game packet body exceeds limit"));
        }
        self.data.extend_from_slice(bytes);
        Ok(())
    }

    pub fn finish(self) -> Vec<u8> {
        self.data
    }

    fn variable(&mut self, mut value: u64) -> io::Result<()> {
        while value >= 128 {
            self.put(&[value as u8 | 128])?;
            value >>= 7;
        }
        self.put(&[value as u8])
    }

    pub fn var_int(&mut self, value: i32) -> io::Result<()> {
        self.variable(u64::from(value as u32))
    }

    pub fn var_long(&mut self, value: i64) -> io::Result<()> {
        self.variable(value as u64)
    }

    pub fn length(&mut self, count: usize, maximum: usize) -> io::Result<()> {
        if count > maximum {
            return Err(invalid("length exceeds codec limit"));
        }
        self.var_int(i32::try_from(count).map_err(|_| invalid("length exceeds VarInt range"))?)
    }

    pub fn string(&mut self, value: &str, max_utf16: usize) -> io::Result<()> {
        if value.encode_utf16().count() > max_utf16 {
            return Err(invalid("string exceeds UTF-16 length limit"));
        }
        self.length(value.len(), max_utf16.saturating_mul(3))?;
        self.put(value.as_bytes())
    }
}

pub trait WireCodec: Sized {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self>;
    fn write(&self, output: &mut PacketWriter) -> io::Result<()>;

    fn decode(bytes: &[u8]) -> io::Result<Self> {
        let mut input = PacketReader::new(bytes, None)?;
        let value = Self::read(&mut input)?;
        input.finish()?;
        Ok(value)
    }

    fn encode(&self) -> io::Result<Vec<u8>> {
        let mut output = PacketWriter::new();
        self.write(&mut output)?;
        Ok(output.finish())
    }
}

macro_rules! fixed {
    ($($ty:ty),* $(,)?) => {$(
        impl WireCodec for $ty {
            fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
                Ok(Self::from_be_bytes(WireCodec::read(input)?))
            }

            fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
                output.put(&self.to_be_bytes())
            }
        }
    )*};
}
fixed!(u8, i8, i16, u16, i32, u32, i64, u64);

macro_rules! finite {
    ($($ty:ty: $bits:ty),*) => {$(
        impl WireCodec for $ty {
            fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
                let value = Self::from_bits(<$bits>::read(input)?);
                if !value.is_finite() {
                    return Err(invalid("non-finite game packet float"));
                }
                Ok(value)
            }

            fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
                if !self.is_finite() {
                    return Err(invalid("non-finite game packet float"));
                }
                self.to_bits().write(output)
            }
        }
    )*};
}
finite!(f32: u32, f64: u64);

impl<const N: usize> WireCodec for [u8; N] {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        input
            .take(N)?
            .try_into()
            .map_err(|_| ErrorKind::UnexpectedEof.into())
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        output.put(self)
    }
}

impl WireCodec for bool {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(u8::read(input)? != 0)
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        u8::from(*self).write(output)
    }
}

impl WireCodec for String {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        input.string(STRING_LIMIT)
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        output.string(self, STRING_LIMIT)
    }
}

impl<T: WireCodec> WireCodec for Option<T> {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        bool::read(input)?.then(|| T::read(input)).transpose()
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        self.is_some().write(output)?;
        if let Some(value) = self {
            value.write(output)?;
        }
        Ok(())
    }
}

impl<T: WireCodec> WireCodec for Vec<T> {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        read_list(input, LIST_LIMIT, 1)
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        write_list(self, output, LIST_LIMIT)
    }
}

pub(super) fn read_list<T: WireCodec>(
    input: &mut PacketReader<'_, '_>,
    limit: usize,
    min_bytes_per_item: usize,
) -> io::Result<Vec<T>> {
    let count = input.length(limit, min_bytes_per_item)?;
    let mut values = Vec::with_capacity(count.min(256));
    for _ in 0..count {
        values.push(T::read(input)?);
    }
    Ok(values)
}

pub(super) fn write_list<T: WireCodec>(
    list: &[T],
    output: &mut PacketWriter,
    limit: usize,
) -> io::Result<()> {
    output.length(list.len(), limit)?;
    for value in list {
        value.write(output)?;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByteArray(pub Vec<u8>);

impl WireCodec for ByteArray {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        let size = input.length(MAX_PACKET_BODY, 1)?;
        Ok(Self(input.take(size)?.to_vec()))
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        output.length(self.0.len(), MAX_PACKET_BODY)?;
        output.put(&self.0)
    }
}

pub(super) fn read_id(input: &mut PacketReader<'_, '_>) -> io::Result<u32> {
    u32::try_from(input.var_int()?).map_err(|_| invalid("negative registry ID"))
}

pub(super) fn write_id(id: u32, output: &mut PacketWriter) -> io::Result<()> {
    output.var_int(i32::try_from(id).map_err(|_| invalid("registry ID exceeds VarInt range"))?)
}

macro_rules! read_field {
    ($input:ident) => {
        WireCodec::read($input)
    };
    ($input:ident, var) => {
        $input.var_int()
    };
    ($input:ident, id) => {
        super::wire::read_id($input)
    };
    ($input:ident, trusted_component) => {
        super::types::read_trusted_component($input)
    };
    ($input:ident, trusted_optional_component) => {
        super::types::read_trusted_optional_component($input)
    };
}
macro_rules! write_field {
    ($self:ident, $field:ident, $output:ident) => {
        $self.$field.write($output)
    };
    ($self:ident, $field:ident, $output:ident, var) => {
        $output.var_int($self.$field)
    };
    ($self:ident, $field:ident, $output:ident, id) => {
        super::wire::write_id($self.$field, $output)
    };
    ($self:ident, $field:ident, $output:ident, $component_codec:ident) => {
        $self.$field.write($output)
    };
}

macro_rules! wire_struct {
    ($(#[$attr:meta])* $name:ident { $($field:ident: $ty:ty $(=> $codec:ident)?),+ $(,)? }) => {
        $(#[$attr])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name {
            $(pub $field: $ty),+
        }

        impl WireCodec for $name {
            fn read(input: &mut PacketReader<'_, '_>) -> std::io::Result<Self> {
                Ok(Self { $($field: read_field!(input $(, $codec)?)?),+ })
            }
            fn write(&self, output: &mut PacketWriter) -> std::io::Result<()> {
                $(write_field!(self, $field, output $(, $codec)?)?;)+
                Ok(())
            }
        }
    };
    ($name:ident {}) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct $name;

        impl WireCodec for $name {
            fn read(_: &mut PacketReader<'_, '_>) -> std::io::Result<Self> { Ok(Self) }
            fn write(&self, _: &mut PacketWriter) -> std::io::Result<()> { Ok(()) }
        }
    };
}

macro_rules! wire_enum {
    ($name:ident { $($variant:ident = $id:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(i32)]
        pub enum $name {
            $($variant = $id),+
        }

        impl $name {
            pub fn from_id(id: i32) -> std::io::Result<Self> {
                match id {
                    $($id => Ok(Self::$variant),)+
                    _ => Err(super::wire::invalid(concat!("invalid ", stringify!($name), " ordinal"))),
                }
            }
        }

        impl WireCodec for $name {
            fn read(input: &mut PacketReader<'_, '_>) -> std::io::Result<Self> {
                Self::from_id(input.var_int()?)
            }

            fn write(&self, output: &mut PacketWriter) -> std::io::Result<()> {
                output.var_int(*self as i32)
            }
        }
    };
}
