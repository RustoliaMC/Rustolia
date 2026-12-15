//! After ./gradlew applyAllPatches, run cargo test --test status_parity -- --ignored.

use rustolia::status::serve_connection;
use std::{net::TcpListener, process::Command, thread};

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_codecs_read_rust_status_and_pong() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || serve_connection(listener.accept()?.0));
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
        "parity/status/client.gradle",
        ":canvas-server:rustoliaStatusClient",
    ])
    .arg(format!("-PrustoliaPort={port}"))
    .output()
    .expect("start Gradle wrapper");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("Canvas decoded Rustolia status and pong"),
        "Canvas client failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr),
    );
    server.join().unwrap().unwrap();
}
