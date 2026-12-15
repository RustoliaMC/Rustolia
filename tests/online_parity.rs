//! Loopback challenge and encrypted framing against the compiled Canvas codecs.

use rustolia::play::{LocalServer, PlaySettings};
use rustolia::protocol::online::{AuthenticatedProfile, ProfileProperty, SessionVerifier};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

struct LocalVerifier(PathBuf);

impl SessionVerifier for LocalVerifier {
    fn verify(
        &self,
        name: &str,
        server_hash: &str,
        peer: IpAddr,
    ) -> io::Result<Option<AuthenticatedProfile>> {
        let expected = fs::read_to_string(&self.0)?;
        fs::remove_file(&self.0)?;
        if !peer.is_loopback() || name != "OnlineProbe" || server_hash != expected {
            return Ok(None);
        }
        Ok(Some(AuthenticatedProfile {
            name: name.to_owned(),
            id: 0x00112233445546778899aabbccddeeff_u128.to_be_bytes(),
            properties: vec![ProfileProperty {
                name: "fixture".into(),
                value: "x".repeat(512),
                signature: Some("synthetic".into()),
            }],
        }))
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn gradle(script: &str, task: &str, options: &[String]) -> String {
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        script,
        task,
    ])
    .args(options)
    .output()
    .expect("start Gradle wrapper");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "Canvas {task} failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout.into_owned()
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_online_login_matches_the_fake_session_authority() {
    if RegistrySnapshot::needs_export(VANILLA_SNAPSHOT).unwrap() {
        gradle(
            "parity/registry/dump.gradle",
            ":canvas-server:rustoliaRegistryDump",
            &[],
        );
    }
    let registries = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("online-{}-{nonce}", std::process::id()));
    fs::create_dir(&base).unwrap();
    let directory = Scratch(base);
    let path = directory.0.join("session.txt");
    let settings = PlaySettings {
        verifier: Some(Arc::new(LocalVerifier(path.clone()))),
        ..PlaySettings::default()
    };
    let server =
        LocalServer::with_settings(directory.0.join("world"), 0, registries, settings).unwrap();
    let address = server.address();
    assert!(address.ip().is_loopback());
    let output = gradle(
        "parity/online/trace.gradle",
        ":canvas-server:rustoliaOnlineClient",
        &[
            format!("-PrustoliaPort={}", address.port()),
            format!("-PrustoliaExpectedHash={}", path.display()),
        ],
    );
    server.shutdown().unwrap();
    assert!(output.contains("TRACE authenticated synthetic profile, online join and 25 chunks"));
    assert!(!path.exists());
}
