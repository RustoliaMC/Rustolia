//! VelocityProxy authenticated forwarding and decoded proxy data.

use std::net::IpAddr;

use openssl::{hash::MessageDigest, memcmp, pkey::PKey, sign::Signer};

use super::{
    Uuid,
    profile::{GameProfile, ProfileProperty},
};

pub const PLAYER_INFO_CHANNEL: &str = "velocity:player_info";
pub const SUPPORTED_FORWARDING_VERSION: u32 = 1;
pub const MODERN_FORWARDING_WITH_KEY: u32 = 2;
pub const MODERN_FORWARDING_WITH_KEY_V2: u32 = 3;
pub const MODERN_LAZY_SESSION: u32 = 4;
pub const MAX_SUPPORTED_FORWARDING_VERSION: u32 = MODERN_LAZY_SESSION;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForwardingError {
    Truncated,
    Malformed,
    InvalidSignature,
    InvalidAddress,
    UnsupportedVersion,
    Crypto,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyData {
    pub version: u32,
    pub address: IpAddr,
    pub profile: GameProfile,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardedKey {
    pub expires_at_millis: i64,
    pub public_key_der: Vec<u8>,
    pub signature: Vec<u8>,
}

pub struct VelocityProxy;

impl VelocityProxy {
    pub fn check_integrity<'a>(
        packet: &'a [u8],
        secret: &[u8],
    ) -> Result<&'a [u8], ForwardingError> {
        let (signature, payload) = packet
            .split_at_checked(32)
            .ok_or(ForwardingError::Truncated)?;
        let key = PKey::hmac(secret).map_err(|_| ForwardingError::Crypto)?;
        let mut signer =
            Signer::new(MessageDigest::sha256(), &key).map_err(|_| ForwardingError::Crypto)?;
        signer
            .update(payload)
            .map_err(|_| ForwardingError::Crypto)?;
        let expected = signer.sign_to_vec().map_err(|_| ForwardingError::Crypto)?;
        if expected.len() != signature.len() || !memcmp::eq(signature, &expected) {
            return Err(ForwardingError::InvalidSignature);
        }
        Ok(payload)
    }

    pub fn decode<'a>(
        packet: &'a [u8],
        secret: &[u8],
    ) -> Result<(ProxyData, ForwardedData<'a>), ForwardingError> {
        let mut payload = ForwardedData(Self::check_integrity(packet, secret)?);
        let version = payload.var_int()?;
        if !(SUPPORTED_FORWARDING_VERSION..=MAX_SUPPORTED_FORWARDING_VERSION).contains(&version) {
            return Err(ForwardingError::UnsupportedVersion);
        }
        let address = payload.read_address()?;
        let profile = payload.read_profile()?;
        Ok((
            ProxyData {
                version,
                address,
                profile,
            },
            payload,
        ))
    }
}

/// Cursor over data that passed Velocity's message authentication check.
pub struct ForwardedData<'a>(&'a [u8]);

impl<'a> ForwardedData<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], ForwardingError> {
        let (value, remainder) = self
            .0
            .split_at_checked(count)
            .ok_or(ForwardingError::Truncated)?;
        self.0 = remainder;
        Ok(value)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], ForwardingError> {
        self.take(N)?
            .try_into()
            .map_err(|_| ForwardingError::Truncated)
    }

    fn boolean(&mut self) -> Result<bool, ForwardingError> {
        Ok(self.array::<1>()?[0] != 0)
    }

    fn var_int(&mut self) -> Result<u32, ForwardingError> {
        let mut value = 0;
        for shift in (0..=28).step_by(7) {
            let [byte] = self.array()?;
            if shift == 28 && byte > 0x0f {
                return Err(ForwardingError::Malformed);
            }
            value |= u32::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(ForwardingError::Malformed)
    }

    fn bytes(&mut self, limit: usize) -> Result<&'a [u8], ForwardingError> {
        let len = self.var_int()? as usize;
        if len > limit {
            return Err(ForwardingError::Malformed);
        }
        self.take(len)
    }

    fn utf(&mut self, limit: usize) -> Result<&'a str, ForwardingError> {
        let value =
            std::str::from_utf8(self.bytes(limit * 3)?).map_err(|_| ForwardingError::Malformed)?;
        if value.encode_utf16().count() > limit {
            return Err(ForwardingError::Malformed);
        }
        Ok(value)
    }

    pub fn read_address(&mut self) -> Result<IpAddr, ForwardingError> {
        self.utf(i16::MAX as usize)?
            .parse()
            .map_err(|_| ForwardingError::InvalidAddress)
    }

    pub fn read_profile(&mut self) -> Result<GameProfile, ForwardingError> {
        let id = self.array()?;
        let name = self.utf(16)?.into();
        let count = self.var_int()? as usize;
        if count > self.0.len() / 3 {
            return Err(ForwardingError::Malformed);
        }
        let mut properties = Vec::new();
        for _ in 0..count {
            let name = self.utf(i16::MAX as usize)?.into();
            let value = self.utf(i16::MAX as usize)?.into();
            let signature = self
                .boolean()?
                .then(|| self.utf(i16::MAX as usize).map(str::to_owned))
                .transpose()?;
            properties.push(ProfileProperty {
                name,
                value,
                signature,
            });
        }
        Ok(GameProfile {
            id,
            name,
            properties,
        })
    }

    pub fn read_forwarded_key(&mut self) -> Result<ForwardedKey, ForwardingError> {
        let expires_at_millis = i64::from_be_bytes(self.array()?);
        let public_key_der = self.bytes(512)?.to_vec();
        PKey::public_key_from_der(&public_key_der).map_err(|_| ForwardingError::Malformed)?;
        let signature = self.bytes(4096)?.to_vec();
        Ok(ForwardedKey {
            expires_at_millis,
            public_key_der,
            signature,
        })
    }

    pub fn read_signer_uuid_or_else(&mut self, fallback: Uuid) -> Result<Uuid, ForwardingError> {
        if self.boolean()? {
            self.array()
        } else {
            Ok(fallback)
        }
    }

    pub fn remaining(&self) -> &[u8] {
        self.0
    }
}
