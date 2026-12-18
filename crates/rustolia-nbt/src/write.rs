use super::read::Budget;
use super::{Compound, Error, Limits, MAX_ARRAY_LEN, MAX_DEPTH, NbtString, Tag};
use std::io::{self, Write};
use std::slice::Iter;

/// Encode a compound with an empty root name. Fail on oversized strings.
pub fn write_file(root: &Compound) -> Result<Vec<u8>, Error> {
    Writer::<false>::new(Limits::default()).file(root)
}

/// Match NbtIo.write's lossy fallback for strings over 65,535 modified
/// UTF-8 bytes. It also applies to compound keys and can cause collisions.
pub fn write_file_with_fallback(root: &Compound) -> Result<Vec<u8>, Error> {
    let mut writer = Writer::<false>::new(Limits::default());
    writer.fallback = true;
    writer.file(root)
}

/// Match level::read_gzip before publishing a snapshot. Heap charges, raw
/// file size and compressed file size are three independent limits.
pub fn encode_gzip_save(root: &Compound) -> io::Result<Vec<u8>> {
    checked_gzip(root, Limits::uncompressed())
}

pub fn checked_gzip(root: &Compound, limits: Limits) -> io::Result<Vec<u8>> {
    let raw = Writer::<true>::new(limits)
        .file(root)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let check = |len: usize| {
        if len as u64 > limits.max_bytes {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "save exceeds file size limit",
            ))
        } else {
            Ok(())
        }
    };
    check(raw.len())?;
    let compressed = gzip_encode(&raw)?;
    check(compressed.len())?;
    Ok(compressed)
}

fn gzip_encode(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes)?;
    encoder.finish()
}

pub fn write_named(name: &NbtString, root: &Tag) -> Result<Vec<u8>, Error> {
    let mut writer = Writer::<false>::new(Limits::default());
    writer.out.push(root.id());
    if !matches!(root, Tag::End) {
        name.write(&mut writer.out, false)?;
        writer.payload(root)?;
    }
    writer.finish()
}

pub fn write_network(root: &Tag) -> Result<Vec<u8>, Error> {
    let mut writer = Writer::<false>::new(Limits::default());
    writer.out.push(root.id());
    if !matches!(root, Tag::End) {
        writer.payload(root)?;
    }
    writer.finish()
}

enum Frame<'a> {
    Compound(Iter<'a, (NbtString, Tag)>),
    List { kind: u8, items: Iter<'a, Tag> },
    Wrapper,
}

// Packet and general-purpose NBT writers compile without the save checks.
struct Writer<'a, const CHECKED: bool> {
    out: Vec<u8>,
    stack: Vec<Frame<'a>>,
    fallback: bool,
    budget: Budget,
}

impl<'a, const CHECKED: bool> Writer<'a, CHECKED> {
    fn new(limits: Limits) -> Self {
        Self {
            out: Vec::new(),
            stack: Vec::new(),
            fallback: false,
            budget: Budget::new(limits),
        }
    }

    fn file(mut self, root: &'a Compound) -> Result<Vec<u8>, Error> {
        if CHECKED {
            self.budget.tag(10, 0)?;
        }
        self.out.extend_from_slice(&[10, 0, 0]);
        self.compound(root)?;
        self.finish()
    }

    fn push(&mut self, frame: Frame<'a>) -> Result<(), Error> {
        if self.stack.len() >= MAX_DEPTH {
            return Err(Error::DepthExceeded { limit: MAX_DEPTH });
        }
        self.stack.push(frame);
        Ok(())
    }

    fn array_length(&mut self, length: usize, width: u64) -> Result<(), Error> {
        if length > MAX_ARRAY_LEN {
            return Err(Error::ArrayTooLong(length));
        }
        if CHECKED {
            self.budget.charge(length as u64 * width)?;
        }
        self.out.extend_from_slice(&(length as i32).to_be_bytes());
        Ok(())
    }

    fn compound(&mut self, compound: &'a Compound) -> Result<(), Error> {
        self.push(Frame::Compound(compound.0.ordered.iter()))
    }

    fn payload(&mut self, tag: &'a Tag) -> Result<(), Error> {
        if CHECKED {
            self.budget.tag(tag.id(), self.stack.len())?;
        }
        match tag {
            Tag::End => return Err(Error::UnexpectedEnd),
            Tag::Byte(v) => self.out.push(*v as u8),
            Tag::Short(v) => self.out.extend_from_slice(&v.to_be_bytes()),
            Tag::Int(v) => self.out.extend_from_slice(&v.to_be_bytes()),
            Tag::Long(v) => self.out.extend_from_slice(&v.to_be_bytes()),
            Tag::Float(bits) => self.out.extend_from_slice(&bits.to_be_bytes()),
            Tag::Double(bits) => self.out.extend_from_slice(&bits.to_be_bytes()),
            Tag::ByteArray(values) => {
                self.array_length(values.len(), 1)?;
                self.out.extend_from_slice(values);
            }
            Tag::String(value) => {
                if CHECKED {
                    self.budget.string(value)?;
                }
                value.write(&mut self.out, self.fallback)?;
            }
            Tag::List(values) => {
                let len =
                    i32::try_from(values.len()).map_err(|_| Error::ListTooLong(values.len()))?;
                if CHECKED {
                    self.budget.list(values.len())?;
                }
                let first = values.first().map_or(0, Tag::id);
                let kind = if values.iter().all(|v| v.id() == first) {
                    first
                } else {
                    10
                };
                self.out.push(kind);
                self.out.extend_from_slice(&len.to_be_bytes());
                self.push(Frame::List {
                    kind,
                    items: values.iter(),
                })?;
            }
            Tag::Compound(entries) => self.compound(entries)?,
            Tag::IntArray(values) => {
                self.array_length(values.len(), 4)?;
                for value in values {
                    self.out.extend_from_slice(&value.to_be_bytes());
                }
            }
            Tag::LongArray(values) => {
                self.array_length(values.len(), 8)?;
                for value in values {
                    self.out.extend_from_slice(&value.to_be_bytes());
                }
            }
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Vec<u8>, Error> {
        while let Some(frame) = self.stack.pop() {
            match frame {
                Frame::Compound(mut entries) => {
                    if let Some((key, tag)) = entries.next() {
                        if CHECKED {
                            // Compound keys are unique by construction.
                            self.budget.key(key.as_utf16().len())?;
                            self.budget.new_entry()?;
                        }
                        self.stack.push(Frame::Compound(entries));
                        self.out.push(tag.id());
                        key.write(&mut self.out, self.fallback)?;
                        self.payload(tag)?;
                    } else {
                        self.out.push(0);
                    }
                }
                Frame::List { kind, mut items } => {
                    if let Some(tag) = items.next() {
                        self.stack.push(Frame::List { kind, items });
                        // Minecraft encodes heterogeneous lists as compounds.
                        // Escape actual empty-key wrappers with one extra layer.
                        if kind == 10 && !matches!(tag, Tag::Compound(c) if !c.is_wrapper()) {
                            if CHECKED {
                                self.budget.tag(10, self.stack.len())?;
                                self.budget.key(0)?;
                                self.budget.new_entry()?;
                            }
                            self.push(Frame::Wrapper)?;
                            self.out.extend_from_slice(&[tag.id(), 0, 0]);
                        }
                        self.payload(tag)?;
                    }
                }
                Frame::Wrapper => self.out.push(0),
            }
        }
        Ok(self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read_file;

    #[test]
    fn save_quota_matches_reader_for_layers_and_list_wrappers() {
        let layer = Tag::Compound(
            [
                ("pattern", Tag::String("minecraft:stripe_center".into())),
                ("color", Tag::String("blue".into())),
            ]
            .into_iter()
            .collect(),
        );
        let wrapped = Tag::Compound([("", Tag::Int(1))].into_iter().collect());
        let root = [
            ("layers", Tag::List(vec![layer; 3])),
            (
                "mixed",
                Tag::List(vec![Tag::Byte(2), wrapped, Tag::IntArray(vec![5; 7])]),
            ),
            ("a", Tag::ByteArray(vec![0; 15])),
            ("b", Tag::LongArray(vec![3; 3])),
        ]
        .into_iter()
        .collect();
        let raw = write_file(&root).unwrap();
        // Find each minimum from the reader rather than copying its accounting.
        for set_limit in [
            (|l: &mut Limits, n: usize| l.max_bytes = n as u64) as fn(&mut Limits, usize),
            |l, n| l.max_tags = n,
            |l, n| l.max_depth = n,
        ] {
            let mut limits = Limits::uncompressed();
            let (mut low, mut high) = (0, 4096);
            while low + 1 < high {
                let mid = (low + high) / 2;
                set_limit(&mut limits, mid);
                if read_file(&raw, limits).is_ok() {
                    high = mid;
                } else {
                    low = mid;
                }
            }
            set_limit(&mut limits, high);
            assert_eq!(read_file(&raw, limits).unwrap(), root);
            assert_eq!(Writer::<true>::new(limits).file(&root).unwrap(), raw);
            set_limit(&mut limits, low);
            assert_eq!(
                Writer::<true>::new(limits).file(&root).unwrap_err(),
                read_file(&raw, limits).unwrap_err()
            );
            assert!(checked_gzip(&root, limits).is_err());
        }
        assert_eq!(encode_gzip_save(&root).unwrap(), gzip_encode(&raw).unwrap());
    }

    #[test]
    fn save_quota_also_bounds_uncompressed_wire_bytes() {
        // These UTF-16 units use three bytes each in modified UTF-8.
        let root = [("text", Tag::String("雪".repeat(400).into()))]
            .into_iter()
            .collect();
        let limits = Limits {
            max_bytes: 1024,
            ..Limits::default()
        };
        let raw = write_file(&root).unwrap();
        assert!(raw.len() > limits.max_bytes as usize);
        assert_eq!(read_file(&raw, limits).unwrap(), root);
        assert_eq!(
            checked_gzip(&root, limits).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
