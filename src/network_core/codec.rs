//! Composable stream codecs with ordered VarInt dispatch.

use super::{NetworkError, PacketReader, PacketWriter, Result};
use std::{collections::HashMap, fmt::Display, hash::Hash, sync::Arc};

pub trait StreamDecoder<T>: Send + Sync {
    fn decode(&self, input: &mut PacketReader<'_>) -> Result<T>;
}

impl<T, F> StreamDecoder<T> for F
where
    F: Fn(&mut PacketReader<'_>) -> Result<T> + Send + Sync,
{
    fn decode(&self, input: &mut PacketReader<'_>) -> Result<T> {
        self(input)
    }
}

pub trait StreamEncoder<T>: Send + Sync {
    fn encode(&self, output: &mut PacketWriter<'_>, value: &T) -> Result<()>;
}

impl<T, F> StreamEncoder<T> for F
where
    F: Fn(&mut PacketWriter<'_>, &T) -> Result<()> + Send + Sync,
{
    fn encode(&self, output: &mut PacketWriter<'_>, value: &T) -> Result<()> {
        self(output, value)
    }
}

pub trait StreamMemberEncoder<T>: Send + Sync {
    fn encode(&self, value: &T, output: &mut PacketWriter<'_>) -> Result<()>;
}

impl<T, F> StreamMemberEncoder<T> for F
where
    F: Fn(&T, &mut PacketWriter<'_>) -> Result<()> + Send + Sync,
{
    fn encode(&self, value: &T, output: &mut PacketWriter<'_>) -> Result<()> {
        self(value, output)
    }
}

pub struct StreamCodec<T> {
    decoder: Arc<dyn StreamDecoder<T>>,
    encoder: Arc<dyn StreamEncoder<T>>,
}

impl<T> Clone for StreamCodec<T> {
    fn clone(&self) -> Self {
        Self {
            decoder: self.decoder.clone(),
            encoder: self.encoder.clone(),
        }
    }
}

impl<T: 'static> StreamCodec<T> {
    pub fn new(
        decode: impl Fn(&mut PacketReader<'_>) -> Result<T> + Send + Sync + 'static,
        encode: impl Fn(&mut PacketWriter<'_>, &T) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self {
            decoder: Arc::new(decode),
            encoder: Arc::new(encode),
        }
    }

    pub fn of_member(
        write: impl StreamMemberEncoder<T> + 'static,
        read: impl StreamDecoder<T> + 'static,
    ) -> Self {
        Self::new(
            move |input| read.decode(input),
            move |output, value| write.encode(value, output),
        )
    }

    pub fn track_depth(self) -> Self {
        let decoder = self.clone();
        Self::new(
            move |input| input.track_codec_depth(|input| decoder.decode(input)),
            move |output, value| self.encode(output, value),
        )
    }

    pub fn increase_depth(self) -> Self {
        let decoder = self.clone();
        Self::new(
            move |input| {
                input.increase_codec_depth()?;
                decoder.decode(input)
            },
            move |output, value| self.encode(output, value),
        )
    }

    pub fn unit(value: T) -> Self
    where
        T: Clone + PartialEq + Send + Sync,
    {
        let decoded = value.clone();
        Self::new(
            move |_| Ok(decoded.clone()),
            move |_, other| {
                if &value == other {
                    Ok(())
                } else {
                    Err(NetworkError::Invalid("incorrect unit codec value"))
                }
            },
        )
    }

    pub fn decode(&self, input: &mut PacketReader<'_>) -> Result<T> {
        self.decoder.decode(input)
    }

    pub fn encode(&self, output: &mut PacketWriter<'_>, value: &T) -> Result<()> {
        self.encoder.encode(output, value)
    }
}

pub struct IdDispatchCodec<V, K> {
    type_getter: Arc<dyn Fn(&V) -> K + Send + Sync>,
    by_id: Vec<(K, StreamCodec<V>)>,
    to_id: HashMap<K, i32>,
}

pub struct IdDispatchBuilder<V, K> {
    type_getter: Arc<dyn Fn(&V) -> K + Send + Sync>,
    entries: Vec<(K, StreamCodec<V>)>,
}

impl<V: 'static, K: Clone + Eq + Hash + Display> IdDispatchCodec<V, K> {
    pub fn builder(
        type_getter: impl Fn(&V) -> K + Send + Sync + 'static,
    ) -> IdDispatchBuilder<V, K> {
        IdDispatchBuilder {
            type_getter: Arc::new(type_getter),
            entries: Vec::new(),
        }
    }

    pub fn decode(&self, input: &mut PacketReader<'_>) -> Result<V> {
        let id = input.read_var_i32()?;
        let (key, codec) = usize::try_from(id)
            .ok()
            .and_then(|index| self.by_id.get(index))
            .ok_or(NetworkError::UnknownPacketId(id))?;
        codec.decode(input).map_err(|err| err.decorate(false, key))
    }

    pub fn encode(&self, output: &mut PacketWriter<'_>, value: &V) -> Result<()> {
        let key = (self.type_getter)(value);
        let (id, codec) = self
            .to_id
            .get(&key)
            .and_then(|id| self.by_id.get(*id as usize).map(|(_, codec)| (*id, codec)))
            .ok_or_else(|| NetworkError::UnknownType(key.to_string()))?;
        output.write_var_i32(id);
        codec
            .encode(output, value)
            .map_err(|err| err.decorate(true, key))
    }

    pub fn keys(&self) -> impl ExactSizeIterator<Item = &K> {
        self.by_id.iter().map(|(key, _)| key)
    }
}

impl<V, K: Clone + Eq + Hash + Display> IdDispatchBuilder<V, K> {
    pub fn add(&mut self, key: K, codec: StreamCodec<V>) -> &mut Self {
        self.entries.push((key, codec));
        self
    }

    pub fn build(self) -> Result<IdDispatchCodec<V, K>> {
        let mut to_id = HashMap::with_capacity(self.entries.len());
        for (id, (key, _)) in self.entries.iter().enumerate() {
            let id = i32::try_from(id)
                .map_err(|_| NetworkError::Invalid("too many registered codecs"))?;
            if to_id.insert(key.clone(), id).is_some() {
                return Err(NetworkError::DuplicateType(key.to_string()));
            }
        }
        Ok(IdDispatchCodec {
            type_getter: self.type_getter,
            by_id: self.entries,
            to_id,
        })
    }
}
