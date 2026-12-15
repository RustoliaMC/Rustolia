use super::{Compound, Error, MAX_ARRAY_LEN, MAX_DEPTH, NbtString, Tag};

/// The byte quota follows NbtAccounter's estimated Java heap sizes. It is
/// independent of compressed size and the number of input bytes consumed.
/// The extra tag ceiling bounds Rust allocations even with a large quota.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_bytes: u64,
    pub max_depth: usize,
    pub max_tags: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bytes: 2 * 1024 * 1024,
            max_depth: MAX_DEPTH,
            max_tags: 1_000_000,
        }
    }
}

impl Limits {
    pub fn uncompressed() -> Self {
        Self {
            max_bytes: 100 * 1024 * 1024,
            ..Self::default()
        }
    }
}

/// Decode one complete uncompressed NBT file. The compound name is discarded.
pub fn read_file(bytes: &[u8], limits: Limits) -> Result<Compound, Error> {
    let mut reader = Reader::new(bytes, limits);
    let id = reader.id()?;
    if id != 10 {
        return Err(Error::RootNotCompound(id));
    }
    // NbtIo.readUnnamedTag skips the name without decoding it.
    let length = u16::from_be_bytes(reader.bytes()?) as usize;
    reader.take(length)?;
    let Tag::Compound(root) = reader.payload(id)? else {
        unreachable!()
    };
    complete(root, reader.offset, bytes)
}

pub fn read_named(bytes: &[u8], limits: Limits) -> Result<(NbtString, Tag), Error> {
    let (name, root, offset) = read_named_prefix(bytes, limits)?;
    complete((name, root), offset, bytes)
}

/// Read the first root and return its name, value and consumed byte count.
pub fn read_named_prefix(bytes: &[u8], limits: Limits) -> Result<(NbtString, Tag, usize), Error> {
    let mut reader = Reader::new(bytes, limits);
    let id = reader.id()?;
    let name = if id == 0 {
        NbtString::default()
    } else {
        reader.string()?
    };
    let value = reader.payload(id)?;
    Ok((name, value, reader.offset))
}

pub fn read_network(bytes: &[u8], limits: Limits) -> Result<Tag, Error> {
    let (root, offset) = read_network_prefix(bytes, limits)?;
    complete(root, offset, bytes)
}

/// Decode the anonymous root at the start of a packet field.
pub fn read_network_prefix(bytes: &[u8], limits: Limits) -> Result<(Tag, usize), Error> {
    let mut reader = Reader::new(bytes, limits);
    let id = reader.id()?;
    let value = reader.payload(id)?;
    Ok((value, reader.offset))
}

fn complete<T>(value: T, offset: usize, bytes: &[u8]) -> Result<T, Error> {
    if offset != bytes.len() {
        return Err(Error::TrailingData { offset });
    }
    Ok(value)
}

struct Reader<'a> {
    input: &'a [u8],
    offset: usize,
    budget: Budget,
}

// Save writers use the same allocation charges as the reader. In particular,
// many small compounds can hit this limit long before the file size limit.
pub(super) struct Budget {
    limits: Limits,
    bytes_left: u64,
    tags_left: usize,
}

impl Budget {
    pub(super) fn new(limits: Limits) -> Self {
        Self {
            limits,
            bytes_left: limits.max_bytes,
            tags_left: limits.max_tags,
        }
    }

    pub(super) fn charge(&mut self, bytes: u64) -> Result<(), Error> {
        self.bytes_left = self
            .bytes_left
            .checked_sub(bytes)
            .ok_or(Error::QuotaExceeded {
                limit: self.limits.max_bytes,
            })?;
        Ok(())
    }

    pub(super) fn tag(&mut self, id: u8, depth: usize) -> Result<(), Error> {
        // Indexed by validated wire id, from the Java TagType.load methods.
        const SELF_BYTES: [u64; 13] = [0, 9, 10, 12, 16, 12, 16, 24, 36, 36, 48, 24, 24];
        if self.tags_left == 0 {
            return Err(Error::TooManyTags {
                limit: self.limits.max_tags,
            });
        }
        self.tags_left -= 1;
        let limit = self.limits.max_depth.min(MAX_DEPTH);
        if matches!(id, 9 | 10) && depth >= limit {
            return Err(Error::DepthExceeded { limit });
        }
        self.charge(SELF_BYTES[id as usize])
    }

    pub(super) fn list(&mut self, len: usize) -> Result<(), Error> {
        self.charge(4 * len as u64)?;
        if len > self.tags_left {
            return Err(Error::TooManyTags {
                limit: self.limits.max_tags,
            });
        }
        Ok(())
    }

    pub(super) fn key(&mut self, units: usize) -> Result<(), Error> {
        self.charge(28 + 2 * units as u64)
    }

    pub(super) fn new_entry(&mut self) -> Result<(), Error> {
        self.charge(36)
    }

    pub(super) fn string(&mut self, value: &NbtString) -> Result<(), Error> {
        self.charge(2 * value.as_utf16().len() as u64)
    }
}

// The pending list/compound path lives on the heap even at depth 512.
enum Frame {
    List {
        kind: u8,
        remaining: usize,
        values: Vec<Tag>,
    },
    Compound {
        key: NbtString,
        entries: Compound,
    },
}

impl<'a> Reader<'a> {
    fn new(input: &'a [u8], limits: Limits) -> Self {
        Self {
            input,
            offset: 0,
            budget: Budget::new(limits),
        }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let Some((bytes, rest)) = self.input.split_at_checked(n) else {
            return Err(Error::UnexpectedEof {
                offset: self.offset,
            });
        };
        self.input = rest;
        self.offset += n;
        Ok(bytes)
    }

    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        Ok(self.take(N)?.try_into().unwrap())
    }

    fn id(&mut self) -> Result<u8, Error> {
        let id = self.take(1)?[0];
        if id > 12 {
            return Err(Error::InvalidTag {
                id,
                offset: self.offset - 1,
            });
        }
        Ok(id)
    }

    fn length(&mut self) -> Result<usize, Error> {
        let length = i32::from_be_bytes(self.bytes()?);
        usize::try_from(length).map_err(|_| Error::NegativeLength(length))
    }

    fn string(&mut self) -> Result<NbtString, Error> {
        let len = u16::from_be_bytes(self.bytes()?) as usize;
        let start = self.offset;
        NbtString::decode(self.take(len)?, start)
    }

    fn array(&mut self, width: usize) -> Result<&'a [u8], Error> {
        let len = self.length()?;
        if len > MAX_ARRAY_LEN {
            return Err(Error::ArrayTooLong(len));
        }
        let size = len * width;
        self.budget.charge(size as u64)?;
        self.take(size)
    }

    fn entry(&mut self) -> Result<Option<(u8, NbtString)>, Error> {
        let id = self.id()?;
        if id == 0 {
            return Ok(None);
        }
        let key = self.string()?;
        self.budget.key(key.as_utf16().len())?;
        Ok(Some((id, key)))
    }

    fn list(&mut self) -> Result<(u8, usize), Error> {
        let offset = self.offset;
        let kind = self.take(1)?[0];
        let len = self.length()?;
        if len != 0 {
            match kind {
                0 => return Err(Error::UnexpectedEnd),
                1..=12 => {}
                id => return Err(Error::InvalidTag { id, offset }),
            }
        }
        self.budget.list(len)?;
        // Every non-End tag consumes at least one byte. Never preallocate
        // from a list count, even when sufficient bytes appear to remain.
        if len > self.input.len() {
            return Err(Error::UnexpectedEof {
                offset: self.offset,
            });
        }
        Ok((kind, len))
    }

    fn payload(&mut self, mut id: u8) -> Result<Tag, Error> {
        let mut stack = Vec::new();
        'next: loop {
            if id == 0 {
                return Ok(Tag::End);
            }
            self.budget.tag(id, stack.len())?;
            let mut value = match id {
                1 => Tag::Byte(self.take(1)?[0] as i8),
                2 => Tag::Short(i16::from_be_bytes(self.bytes()?)),
                3 => Tag::Int(i32::from_be_bytes(self.bytes()?)),
                4 => Tag::Long(i64::from_be_bytes(self.bytes()?)),
                5 => Tag::Float(u32::from_be_bytes(self.bytes()?)),
                6 => Tag::Double(u64::from_be_bytes(self.bytes()?)),
                7 => Tag::ByteArray(self.array(1)?.to_vec()),
                8 => {
                    let string = self.string()?;
                    self.budget.string(&string)?;
                    Tag::String(string)
                }
                9 => {
                    let (kind, remaining) = self.list()?;
                    if remaining > 0 {
                        stack.push(Frame::List {
                            kind,
                            remaining,
                            values: Vec::new(),
                        });
                        id = kind;
                        continue;
                    }
                    Tag::List(Vec::new())
                }
                10 => {
                    let entries = Compound::new();
                    if let Some((kind, key)) = self.entry()? {
                        stack.push(Frame::Compound { key, entries });
                        id = kind;
                        continue;
                    }
                    Tag::Compound(entries)
                }
                11 => Tag::IntArray(
                    self.array(4)?
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .copied()
                        .map(i32::from_be_bytes)
                        .collect(),
                ),
                12 => Tag::LongArray(
                    self.array(8)?
                        .as_chunks::<8>()
                        .0
                        .iter()
                        .copied()
                        .map(i64::from_be_bytes)
                        .collect(),
                ),
                _ => unreachable!("validated tag id"),
            };
            // Complete empty or exhausted containers until a sibling is due.
            while let Some(frame) = stack.pop() {
                match frame {
                    Frame::List {
                        kind,
                        remaining,
                        mut values,
                    } => {
                        // ListTag.addAndUnwrap removes exactly one empty-key wrapper.
                        if let Tag::Compound(entries) = &mut value
                            && entries.is_wrapper()
                        {
                            value = entries.0.ordered.pop().unwrap().1;
                        }
                        values.push(value);
                        if remaining > 1 {
                            stack.push(Frame::List {
                                kind,
                                remaining: remaining - 1,
                                values,
                            });
                            id = kind;
                            continue 'next;
                        }
                        value = Tag::List(values);
                    }
                    Frame::Compound { key, mut entries } => {
                        if entries.insert(key, value).is_none() {
                            self.budget.new_entry()?;
                        }
                        if let Some((kind, key)) = self.entry()? {
                            stack.push(Frame::Compound { key, entries });
                            id = kind;
                            continue 'next;
                        }
                        value = Tag::Compound(entries);
                    }
                }
            }
            return Ok(value);
        }
    }
}
