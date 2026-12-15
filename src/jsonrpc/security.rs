//! Management authentication and PKCS#12 TLS configuration.

use std::{env, fs, io, path::Path};

use openssl::{
    memcmp,
    pkcs12::Pkcs12,
    sha::sha256,
    ssl::{SslAcceptor, SslMethod},
};
use zeroize::Zeroizing;

pub struct SecurityConfig {
    digest: Zeroizing<[u8; 32]>,
}

impl SecurityConfig {
    pub fn new(secret: &str) -> io::Result<Self> {
        if !Self::is_valid(secret) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid management server secret, must be 40 alphanumeric characters",
            ));
        }
        Ok(Self {
            digest: Zeroizing::new(sha256(secret.as_bytes())),
        })
    }

    pub fn is_valid(secret: &str) -> bool {
        secret.len() == 40 && secret.bytes().all(|byte| byte.is_ascii_alphanumeric())
    }

    pub fn generate_secret_key() -> io::Result<Zeroizing<String>> {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
        let mut result = Zeroizing::new(String::with_capacity(40));
        let mut random = Zeroizing::new([0_u8; 64]);
        while result.len() < 40 {
            getrandom::fill(&mut *random)
                .map_err(|_| io::Error::other("OS randomness unavailable"))?;
            for &byte in random.iter().filter(|&&byte| byte < 248) {
                result.push(char::from(ALPHABET[usize::from(byte) % ALPHABET.len()]));
                if result.len() == 40 {
                    break;
                }
            }
        }
        Ok(result)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Authentication {
    Bearer,
    WebSocketSubprotocol,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unauthorized {
    InvalidApiKey,
    MissingApiKey,
    OriginNotAllowed,
}

impl Unauthorized {
    pub const fn reason(self) -> &'static str {
        match self {
            Self::InvalidApiKey => "Invalid API key",
            Self::MissingApiKey => "Missing API key",
            Self::OriginNotAllowed => "Origin Not Allowed",
        }
    }
}

pub struct AuthenticationHandler {
    config: SecurityConfig,
    allowed_origins: Vec<String>,
}

impl AuthenticationHandler {
    pub const BEARER_PREFIX: &str = "Bearer ";
    pub const SUBPROTOCOL: &str = "minecraft-v1";

    pub fn new(config: SecurityConfig, allowed_origins: &str) -> Self {
        Self {
            config,
            allowed_origins: allowed_origins.split(',').map(str::to_owned).collect(),
        }
    }

    pub fn is_valid_api_key(&self, supplied: &str) -> bool {
        // Both operands have fixed width independent of the configured token.
        // The amount of hashing depends only on the caller-supplied input.
        let supplied_digest = Zeroizing::new(sha256(supplied.as_bytes()));
        memcmp::eq(&*supplied_digest, &*self.config.digest)
    }

    pub fn authenticate(
        &self,
        authorization: Option<&str>,
        subprotocol: Option<&str>,
        origin: Option<&str>,
    ) -> Result<Authentication, Unauthorized> {
        let trim = |c| c <= '\u{20}';
        if let Some(token) = authorization.and_then(|value| value.strip_prefix(Self::BEARER_PREFIX))
        {
            return self
                .is_valid_api_key(token.trim_matches(trim))
                .then_some(Authentication::Bearer)
                .ok_or(Unauthorized::InvalidApiKey);
        }
        let token = subprotocol
            .and_then(|value| value.strip_prefix("minecraft-v1,"))
            .ok_or(Unauthorized::MissingApiKey)?;
        if !origin.is_some_and(|origin| {
            !origin.is_empty() && self.allowed_origins.iter().any(|allowed| allowed == origin)
        }) {
            return Err(Unauthorized::OriginNotAllowed);
        }
        self.is_valid_api_key(token.trim_matches(trim))
            .then_some(Authentication::WebSocketSubprotocol)
            .ok_or(Unauthorized::InvalidApiKey)
    }
}

pub struct JsonRpcSslContextProvider;

impl JsonRpcSslContextProvider {
    pub const PASSWORD_ENV: &str = "MINECRAFT_MANAGEMENT_TLS_KEYSTORE_PASSWORD";

    pub fn create_from(keystore: &Path, configured_password: &str) -> io::Result<SslAcceptor> {
        Self::create_with_password_override(keystore, configured_password, None)
    }

    /// Embedders can supply the equivalent of the Java system property
    /// management.tls.keystore.password as the middle-priority override.
    pub fn create_with_password_override(
        keystore: &Path,
        configured_password: &str,
        property_password: Option<&str>,
    ) -> io::Result<SslAcceptor> {
        if keystore.as_os_str().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "TLS is enabled but keystore is not configured",
            ));
        }
        let password = Zeroizing::new(
            env::var(Self::PASSWORD_ENV)
                .unwrap_or_else(|_| property_password.unwrap_or(configured_password).to_owned()),
        );
        if password.contains('\0') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "TLS keystore password contains a NUL byte",
            ));
        }
        let bytes = Zeroizing::new(fs::read(keystore)?);
        let certificate = Pkcs12::from_der(&bytes)
            .and_then(|keystore| keystore.parse2(&password))
            .map_err(io::Error::other)?;
        let pkey = certificate.pkey.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "Keystore has no private key")
        })?;
        let cert = certificate.cert.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "Keystore has no certificate")
        })?;
        let mut builder = SslAcceptor::mozilla_intermediate_v5(SslMethod::tls_server())
            .map_err(io::Error::other)?;
        builder.set_private_key(&pkey).map_err(io::Error::other)?;
        builder.set_certificate(&cert).map_err(io::Error::other)?;
        if let Some(chain) = certificate.ca {
            for cert in chain {
                builder
                    .add_extra_chain_cert(cert)
                    .map_err(io::Error::other)?;
            }
        }
        builder.check_private_key().map_err(io::Error::other)?;
        Ok(builder.build())
    }
}
