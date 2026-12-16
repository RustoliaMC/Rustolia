use rustls::crypto::CryptoProvider;
use sha2::{Digest, Sha256};
use std::sync::{Arc, OnceLock};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub(crate) fn tls_provider() -> Arc<CryptoProvider> {
    static PROVIDER: OnceLock<Arc<CryptoProvider>> = OnceLock::new();
    // The ring provider is an explicit deployment requirement.
    #[allow(deprecated)]
    PROVIDER
        .get_or_init(|| rustls::crypto::ring::default_provider().into())
        .clone()
}

pub(crate) fn http_tls(roots: RootCerts) -> TlsConfig {
    TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(tls_provider())
        .root_certs(roots)
        .build()
}

pub(crate) fn system_http_tls() -> TlsConfig {
    static ROOTS: OnceLock<RootCerts> = OnceLock::new();
    http_tls(ROOTS.get_or_init(system_roots).clone())
}

fn system_roots() -> RootCerts {
    use rustls_pki_types::{CertificateDer, pem::PemObject};
    use std::{env, fs, path::PathBuf};
    use ureq::tls::Certificate;

    let file = env::var_os("SSL_CERT_FILE");
    let dirs = env::var_os("SSL_CERT_DIR");
    let mut paths: Vec<PathBuf> = file.iter().map(PathBuf::from).collect();
    if let Some(dirs) = &dirs {
        for dir in env::split_paths(dirs).filter(|path| !path.as_os_str().is_empty()) {
            if let Ok(entries) = fs::read_dir(dir) {
                paths.extend(
                    entries
                        .flatten()
                        .map(|entry| entry.path())
                        .filter(|path| path.is_file()),
                );
            }
        }
    }
    if file.is_none() && dirs.is_none() {
        // System CA bundles on Debian, Fedora, SUSE, Alpine and BSD.
        if let Some(bundle) = [
            "/etc/ssl/certs/ca-certificates.crt",
            "/etc/pki/tls/certs/ca-bundle.crt",
            "/etc/ssl/ca-bundle.pem",
            "/etc/ssl/cert.pem",
        ]
        .into_iter()
        .find(|path| std::path::Path::new(path).is_file())
        {
            paths.push(PathBuf::from(bundle));
        } else {
            return RootCerts::WebPki;
        }
    }
    let certs = paths
        .into_iter()
        .filter_map(|path| CertificateDer::pem_file_iter(path).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|cert| Certificate::from_der(cert.as_ref()).to_owned())
        .collect::<Vec<_>>();
    if certs.is_empty() && file.is_none() && dirs.is_none() {
        return RootCerts::WebPki;
    }
    RootCerts::new_with_certs(&certs)
}
