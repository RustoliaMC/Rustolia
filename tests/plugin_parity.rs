//! Compare the same plugin JARs on both global schedulers, two region owners
//! and the Canvas and Rust service registries without running a game server.
#![cfg(any(target_os = "linux", target_os = "macos"))]

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn plugin_callbacks_and_requirements_match_on_java_and_rust_owners() {
    let run = std::process::Command::new("bash")
        .arg("parity/plugins/test.sh")
        .output()
        .expect("run the Folia plugin probe");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success()
            && stdout.contains("39 service observations and self-disable passed.")
            && !stdout.contains("Could not pass event")
            && !stderr.contains("Could not pass event"),
        "{stdout}\n{stderr}"
    );
}
