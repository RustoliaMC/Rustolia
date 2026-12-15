//! Debug chart samples and their local and remote destinations.

use super::debug::{DebugStreamCodec, DebugSubscription, PlayerId, ServerDebugSubscribers};
use crate::protocol::{put_varint, varint};
use std::{collections::VecDeque, io};

pub trait SampleLogger {
    fn log_full_sample(&mut self, sample: &[i64]);
    fn log_sample(&mut self, sample: i64);
    fn log_partial_sample(&mut self, sample: i64, dimension: usize);
}

pub trait SampleStorage {
    fn capacity(&self) -> usize;
    fn size(&self) -> usize;
    fn get_dimension(&self, index: usize, dimension: usize) -> i64;
    fn reset(&mut self);

    fn get(&self, index: usize) -> i64 {
        self.get_dimension(index, 0)
    }
}

pub struct AbstractSampleLogger<S> {
    defaults: Vec<i64>,
    sample: Vec<i64>,
    sink: S,
}

impl<S> AbstractSampleLogger<S> {
    pub fn new(dimensions: usize, defaults: Vec<i64>, sink: S) -> Self {
        assert_eq!(dimensions, defaults.len(), "Defaults have incorrect length");
        Self {
            defaults,
            sample: vec![0; dimensions],
            sink,
        }
    }

    fn partial(&mut self, sample: i64, dimension: usize) {
        assert!(dimension > 0 && dimension < self.sample.len());
        self.sample[dimension] = sample;
    }

    fn fill(&mut self, sample: &[i64]) {
        self.sample[..sample.len()].copy_from_slice(sample);
    }

    fn emit(&mut self, use_sample: impl FnOnce(&mut S, &[i64])) {
        use_sample(&mut self.sink, &self.sample);
        self.sample.copy_from_slice(&self.defaults);
    }
}

impl<S: FnMut(&[i64])> SampleLogger for AbstractSampleLogger<S> {
    fn log_full_sample(&mut self, sample: &[i64]) {
        self.fill(sample);
        self.emit(|sink, sample| sink(sample));
    }

    fn log_sample(&mut self, sample: i64) {
        self.log_full_sample(&[sample]);
    }

    fn log_partial_sample(&mut self, sample: i64, dimension: usize) {
        self.partial(sample, dimension);
    }
}

pub struct LocalSampleLogger {
    logger: AbstractSampleLogger<VecDeque<Vec<i64>>>,
}

impl LocalSampleLogger {
    pub const CAPACITY: usize = 240;

    pub fn new(dimensions: usize) -> Self {
        Self::with_defaults(dimensions, vec![0; dimensions])
    }

    pub fn with_defaults(dimensions: usize, defaults: Vec<i64>) -> Self {
        Self {
            logger: AbstractSampleLogger::new(
                dimensions,
                defaults,
                VecDeque::with_capacity(Self::CAPACITY),
            ),
        }
    }
}

impl SampleLogger for LocalSampleLogger {
    fn log_full_sample(&mut self, sample: &[i64]) {
        self.logger.fill(sample);
        self.logger.emit(|ring, sample| {
            let mut next = if ring.len() == Self::CAPACITY {
                ring.pop_front().unwrap()
            } else {
                Vec::new()
            };
            next.clear();
            next.extend_from_slice(sample);
            ring.push_back(next);
        });
    }

    fn log_sample(&mut self, sample: i64) {
        self.log_full_sample(&[sample]);
    }

    fn log_partial_sample(&mut self, sample: i64, dimension: usize) {
        self.logger.partial(sample, dimension);
    }
}

impl SampleStorage for LocalSampleLogger {
    fn capacity(&self) -> usize {
        Self::CAPACITY
    }

    fn size(&self) -> usize {
        self.logger.sink.len()
    }

    fn get_dimension(&self, index: usize, dimension: usize) -> i64 {
        self.logger.sink[index][dimension]
    }

    fn reset(&mut self) {
        self.logger.sink.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteDebugSampleType {
    TickTime,
}

impl RemoteDebugSampleType {
    pub const fn subscription(self) -> DebugSubscription {
        match self {
            Self::TickTime => DebugSubscription::DedicatedServerTickTime,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpsDebugDimensions {
    FullTick,
    TickServerMethod,
    ScheduledTasks,
    Idle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugSamplePacket {
    pub sample: Vec<i64>,
    pub sample_type: RemoteDebugSampleType,
}

impl DebugStreamCodec for DebugSamplePacket {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        let count = varint(input, 5)? as usize;
        if count > input.len() / size_of::<i64>() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Truncated debug sample",
            ));
        }
        let sample = (0..count)
            .map(|_| i64::decode(input))
            .collect::<io::Result<_>>()?;
        let sample_type = match varint(input, 5)? {
            0 => RemoteDebugSampleType::TickTime,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Unknown debug sample type",
                ));
            }
        };
        Ok(Self {
            sample,
            sample_type,
        })
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        self.sample.encode(output)?;
        put_varint(output, self.sample_type as usize);
        Ok(())
    }
}

pub struct RemoteSampleLogger<'a, S> {
    logger: AbstractSampleLogger<S>,
    subscribers: &'a ServerDebugSubscribers,
    sample_type: RemoteDebugSampleType,
}

impl<'a, S> RemoteSampleLogger<'a, S> {
    pub fn new(
        dimensions: usize,
        subscribers: &'a ServerDebugSubscribers,
        sample_type: RemoteDebugSampleType,
        send: S,
    ) -> Self {
        Self::with_defaults(
            dimensions,
            vec![0; dimensions],
            subscribers,
            sample_type,
            send,
        )
    }

    pub fn with_defaults(
        dimensions: usize,
        defaults: Vec<i64>,
        subscribers: &'a ServerDebugSubscribers,
        sample_type: RemoteDebugSampleType,
        send: S,
    ) -> Self {
        Self {
            logger: AbstractSampleLogger::new(dimensions, defaults, send),
            subscribers,
            sample_type,
        }
    }

    pub fn set_subscribers(&mut self, subscribers: &'a ServerDebugSubscribers) {
        self.subscribers = subscribers;
    }
}

impl<S: FnMut(PlayerId, &DebugSamplePacket)> SampleLogger for RemoteSampleLogger<'_, S> {
    fn log_full_sample(&mut self, sample: &[i64]) {
        self.logger.fill(sample);
        let subscription = self.sample_type.subscription();
        self.logger.emit(|send, data| {
            if self.subscribers.has_any_subscriber_for(subscription) {
                let packet = DebugSamplePacket {
                    sample: data.to_vec(),
                    sample_type: self.sample_type,
                };
                self.subscribers
                    .broadcast_to_all(subscription, &packet, send);
            }
        });
    }

    fn log_sample(&mut self, sample: i64) {
        self.log_full_sample(&[sample]);
    }

    fn log_partial_sample(&mut self, sample: i64, dimension: usize) {
        self.logger.partial(sample, dimension);
    }
}
