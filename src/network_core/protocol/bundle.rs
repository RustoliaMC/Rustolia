use super::{Packet, PacketType};
use crate::network_core::{NetworkError, Result};
use std::sync::Arc;

type BundleConstructor<P> = dyn Fn(Vec<P>) -> P + Send + Sync;
type BundleContents<P> = dyn Fn(&P) -> Option<&[P]> + Send + Sync;
type DelimiterMatch<P> = dyn Fn(&P, &P) -> bool + Send + Sync;

pub struct BundlerInfo<P> {
    bundle_type: PacketType,
    delimiter: P,
    construct: Arc<BundleConstructor<P>>,
    contents: Arc<BundleContents<P>>,
    is_delimiter: Arc<DelimiterMatch<P>>,
}

impl<P: Clone> Clone for BundlerInfo<P> {
    fn clone(&self) -> Self {
        Self {
            bundle_type: self.bundle_type,
            delimiter: self.delimiter.clone(),
            construct: self.construct.clone(),
            contents: self.contents.clone(),
            is_delimiter: self.is_delimiter.clone(),
        }
    }
}

impl<P: Packet + Clone> BundlerInfo<P> {
    pub const BUNDLE_SIZE_LIMIT: usize = 4096;

    /// Supply an identity predicate for a reference-counted delimiter, or a
    /// variant predicate for a unit delimiter.
    pub fn create_for_packet(
        bundle_type: PacketType,
        delimiter: P,
        construct: impl Fn(Vec<P>) -> P + Send + Sync + 'static,
        contents: impl Fn(&P) -> Option<&[P]> + Send + Sync + 'static,
        is_delimiter: impl Fn(&P, &P) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            bundle_type,
            delimiter,
            construct: Arc::new(construct),
            contents: Arc::new(contents),
            is_delimiter: Arc::new(is_delimiter),
        }
    }

    pub fn bundle_type(&self) -> PacketType {
        self.bundle_type
    }

    pub fn delimiter(&self) -> &P {
        &self.delimiter
    }

    pub fn is_delimiter(&self, packet: &P) -> bool {
        (self.is_delimiter)(packet, &self.delimiter)
    }

    pub fn unbundle_packet(&self, packet: &P, mut output: impl FnMut(&P)) {
        if packet.metadata().packet_type == self.bundle_type
            && let Some(packets) = (self.contents)(packet)
        {
            output(&self.delimiter);
            for packet in packets {
                output(packet);
            }
            output(&self.delimiter);
        } else {
            output(packet);
        }
    }

    pub fn start_packet_bundling(&self, packet: &P) -> Option<Bundler<P>> {
        self.is_delimiter(packet).then(|| Bundler {
            info: self.clone(),
            packets: Some(Vec::new()),
        })
    }
}

pub struct Bundler<P> {
    info: BundlerInfo<P>,
    packets: Option<Vec<P>>,
}

impl<P: Packet + Clone> Bundler<P> {
    pub fn add_packet(&mut self, packet: P) -> Result<Option<P>> {
        let packets = self.packets.as_mut().ok_or(NetworkError::BundleClosed)?;
        if self.info.is_delimiter(&packet) {
            return Ok(self
                .packets
                .take()
                .map(|packets| (self.info.construct)(packets)));
        }
        NetworkError::check_limit(
            "bundle",
            packets.len() + 1,
            BundlerInfo::<P>::BUNDLE_SIZE_LIMIT,
        )?;
        packets.push(packet);
        Ok(None)
    }
}
