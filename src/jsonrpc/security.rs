//! Management authentication and PKCS#12 TLS configuration.

use std::{env, fs, io, path::Path, sync::Arc};

use crate::crypto::sha256;
use p12_keystore::Pkcs12Archive;
use rustls::{
    ServerConfig,
    sign::{CertifiedKey, SingleCertAndKey},
};
use rustls_pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use subtle::ConstantTimeEq;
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
        bool::from(supplied_digest.ct_eq(&*self.config.digest))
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

    pub fn create_from(
        keystore: &Path,
        configured_password: &str,
    ) -> io::Result<Arc<ServerConfig>> {
        Self::create_with_password_override(keystore, configured_password, None)
    }

    /// Embedders can supply the equivalent of the Java system property
    /// management.tls.keystore.password as the middle-priority override.
    pub fn create_with_password_override(
        keystore: &Path,
        configured_password: &str,
        property_password: Option<&str>,
    ) -> io::Result<Arc<ServerConfig>> {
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
        // PKCS#12 bag IDs are optional. Match the first private key to the
        // leaf by public key and retain the remaining certificate bags.
        let archive = Pkcs12Archive::from_pkcs12(&bytes, &password).map_err(io::Error::other)?;
        let key = archive.keys.first().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "Keystore has no private key")
        })?;
        let key = PrivatePkcs8KeyDer::from(key.key.as_der().to_vec());
        let provider = crate::crypto::tls_provider();
        let signing_key = provider
            .key_provider
            .load_private_key(key.into())
            .map_err(io::Error::other)?;
        let mut certs: Vec<_> = archive
            .certs
            .iter()
            .map(|bag| CertificateDer::from(bag.cert.as_der().to_vec()))
            .collect();
        let leaf = certs
            .iter()
            .position(|cert| {
                CertifiedKey::new(vec![cert.clone()], signing_key.clone())
                    .keys_match()
                    .is_ok()
            })
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "Keystore has no certificate")
            })?;
        let mut chain = vec![certs.remove(leaf)];
        for cert in certs {
            if !chain.contains(&cert) {
                chain.push(cert);
            }
        }
        let identity = CertifiedKey::new(chain, signing_key);
        let tls = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(SingleCertAndKey::from(identity)));
        Ok(Arc::new(tls))
    }
}
