use super::*;
use std::fmt::Write;
use std::slice::from_ref;

#[test]
fn boss_bar_tracker_retries_only_unsent_fields() -> io::Result<()> {
    let mut tracker = Tracker::default();
    let mut bar = Bar::new([3; 16], Tag::String("test".into()));
    tracker.sync(from_ref(&bar), |_, _| Ok(()))?;
    bar.progress = 0.5;
    bar.name = Tag::String("second".into());
    bar.overlay = Overlay::Notched20;
    bar.music = true;
    let mut actions = Vec::new();
    let retry = tracker.sync(from_ref(&bar), |_, data| {
        actions.push(data[16]);
        if data[16] == 3 {
            return Err(io::Error::other("send interrupted"));
        }
        Ok(())
    });
    assert!(retry.is_err());
    tracker.sync(from_ref(&bar), |_, data| {
        actions.push(data[16]);
        Ok(())
    })?;
    assert_eq!(actions, [2, 3, 3, 4, 5]);
    tracker.sync(from_ref(&bar), |_, _| panic!("unchanged"))?;
    assert!(
        tracker
            .sync(&[bar.clone(), bar], |_, _| panic!("duplicate"))
            .is_err()
    );
    tracker.sync(&[], |id, data| {
        assert_eq!(id, BOSS_EVENT);
        assert_eq!(data, remove_packet([3; 16]));
        Ok(())
    })
}

#[test]
#[ignore = "requires JDK 25 and assembled Canvas classes"]
fn boss_bar_visibility_and_packets_match_canvas() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("packets.tsv");
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let output = std::process::Command::new(gradle)
        .args([
            "--offline",
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/bossbar/packets.gradle",
            ":canvas-server:rustoliaBossBarPackets",
        ])
        .arg(format!("-PrustoliaTrace={}", path.display()))
        .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let trace = std::fs::read_to_string(path)?;
    let mut rows = trace.lines();
    let mut tracker = Tracker::default();
    let mut step = |name: &str, visible: &[Bar]| -> io::Result<()> {
        let mut actual = name.to_owned();
        tracker.sync(visible, |id, data| {
            write!(actual, "\t{id:02x}").unwrap();
            for byte in data {
                write!(actual, "{byte:02x}").unwrap();
            }
            Ok(())
        })?;
        assert_eq!(rows.next(), Some(actual.as_str()), "{name}");
        Ok(())
    };
    let mut bar = Bar::new(
        0x00112233445566778899aabbccddeeff_u128.to_be_bytes(),
        Tag::String("Garden 🌱".into()),
    );
    step("unassigned", &[])?;
    step("show", from_ref(&bar))?;
    step("duplicate", from_ref(&bar))?;
    bar.progress = 37. / 100.;
    step("value", from_ref(&bar))?;
    bar.progress = 37. / 150.;
    step("maximum", from_ref(&bar))?;
    step("unchanged", from_ref(&bar))?;
    bar.name = Tag::Compound(
        [("translate", Tag::String("container.lectern".into()))]
            .into_iter()
            .collect(),
    );
    step("rename", from_ref(&bar))?;
    step("same_name", from_ref(&bar))?;
    for color in Color::ALL {
        bar.color = Color::from_name(color.name()).unwrap();
        step(
            &format!("{}/{}", color.name(), color.formatting()),
            from_ref(&bar),
        )?;
    }
    for overlay in Overlay::ALL {
        bar.overlay = Overlay::from_name(overlay.name()).unwrap();
        step(overlay.name(), from_ref(&bar))?;
    }
    for flags in [1, 3, 2, 6, 7, 5, 4, 0] {
        bar.darken = flags & 1 != 0;
        bar.music = flags & 2 != 0;
        bar.fog = flags & 4 != 0;
        step(&format!("flags{flags}"), from_ref(&bar))?;
    }
    step("hide", &[])?;
    bar.progress = 1.;
    bar.color = Color::Yellow;
    bar.darken = true;
    bar.fog = true;
    step("hidden_edit", &[])?;
    step("reshow", from_ref(&bar))?;
    step("disconnect", &[])?;
    step("reconnect", from_ref(&bar))?;
    let mut region = Bar::new(7_u128.to_be_bytes(), Tag::String("Region".into()));
    region.progress = 1.;
    region.color = Color::Green;
    region.overlay = Overlay::Notched10;
    step("region", &[bar, region.clone()])?;
    step("remove", from_ref(&region))?;
    step("removed_login", from_ref(&region))?;
    region.progress = 0.125;
    step("region_tick", from_ref(&region))?;
    step("clear", &[])?;
    assert_eq!(rows.next(), None);
    Ok(())
}
