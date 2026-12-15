use super::{Location, WAYPOINT, angle, remove, track, update};
use crate::protocol::put_varint;
use serde::Deserialize;
use std::{fs, io, path::Path, process::Command};

#[test]
fn compare_sent_bearings_without_wrapping_at_the_seam() {
    let start = Location::Azimuth(0.);
    let limit = 0.008726646_f32;
    assert!(!start.should_update(Location::Azimuth(limit)));
    assert!(start.should_update(Location::Azimuth(limit.next_up())));
    assert!(
        Location::Azimuth(angle(0., 1000.)).should_update(Location::Azimuth(angle(-0.01, 1000.)))
    );
}

#[derive(Deserialize)]
struct Step {
    operation: String,
    kind: String,
    color: Option<i32>,
    point: Option<[f64; 3]>,
    packet: Option<String>,
}

fn compare(path: &Path) -> io::Result<()> {
    let id = 0x00112233_4455_6677_8899_aabbccddeeff_u128.to_be_bytes();
    let mut sent: Option<Location> = None;
    let mut total = 0;
    let mut emitted = 0;
    for line in fs::read_to_string(path)?.lines() {
        let step: Step = serde_json::from_str(line)?;
        total += 1;
        let body = if let Some([x, y, z]) = step.point {
            let next = match step.kind.as_str() {
                "block" => Location::Block([x as i32, y as i32, z as i32]),
                "chunk" => Location::Chunk([x as i32, z as i32]),
                "angle" => Location::Azimuth(angle(x, z)),
                _ => panic!("{line}"),
            };
            match step.operation.as_str() {
                "track" => {
                    assert!(sent.replace(next).is_none());
                    Some(track(id, step.color, next))
                }
                "update" if sent.unwrap().should_update(next) => {
                    sent = Some(next);
                    Some(update(id, step.color, next))
                }
                "update" => None,
                _ => panic!("{line}"),
            }
        } else {
            assert_eq!(step.operation, "remove");
            assert!(sent.take().is_some());
            Some(remove(id))
        };
        let actual = body.map(|body| {
            emitted += 1;
            let mut packet = Vec::new();
            put_varint(&mut packet, WAYPOINT as usize);
            packet.extend(body);
            use std::fmt::Write;
            let mut encoded = String::new();
            for byte in packet {
                write!(encoded, "{byte:02x}").unwrap();
            }
            encoded
        });
        assert_eq!(actual, step.packet, "{line}");
    }
    assert_eq!((total, emitted), (27, 22));
    Ok(())
}

#[test]
#[ignore = "requires JDK 25 and assembled Canvas classes"]
fn waypoint_connections_and_packets_match_canvas() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("waypoints.jsonl");
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let output = Command::new(gradle)
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/waypoint/waypoint.gradle",
            ":canvas-server:rustoliaWaypointTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", path.display()))
        .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    compare(&path)
}
