use rustolia::protocol::keepalive::{KeepAlive, Reply};
use std::process::Command;

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn keepalive_windows_timeouts_and_replies_match_both_canvas_paths() {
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
        "parity/keepalive/trace.gradle",
        ":canvas-server:rustoliaKeepAliveTrace",
    ])
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result = String::from_utf8(output.stdout).unwrap();
    let mut clock = KeepAlive::new(0, false);
    let mut last = i64::MAX;
    let mut count = 0;
    for line in result.lines().filter_map(|s| s.strip_prefix("TRACE ")) {
        let mut parts = line.split_ascii_whitespace();
        let alt = parts.next().unwrap().parse::<bool>().unwrap();
        let mut next = || parts.next().unwrap().parse::<i64>().unwrap();
        let (now, reply, sent, latency, minute) = (next(), next(), next(), next(), next());
        let disconnected = parts.next().unwrap().parse::<bool>().unwrap();
        if now < last {
            clock = KeepAlive::new(0, alt);
        }
        last = now;
        let (message, closed) = if reply < 0 {
            let event = clock.poll(now);
            (event.challenge.unwrap_or(-1), event.disconnect)
        } else {
            (
                -1,
                matches!(
                    clock.reply(now, reply),
                    Reply::OutOfOrder | Reply::Unexpected
                ),
            )
        };
        assert_eq!(
            (
                message,
                closed,
                clock.latency_ms() as i64,
                clock.minute_latency_ms() as i64
            ),
            (sent, disconnected, latency, minute),
            "{line}"
        );
        count += 1;
    }
    assert_eq!(count, 356);
}
