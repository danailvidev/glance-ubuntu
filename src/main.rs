use anyhow::{ensure, Context, Result};
use std::{fs, path::Path};

fn load(path: &Path) -> Result<Vec<u8>> {
    Ok(fs::read(path)?)
}
#[test]
fn missing_never_enrolls() {
    assert!(load(Path::new("missing")).is_err());
}
type Face = [f32; 128];
mod desktop;
mod vault;
mod vision;
use desktop::{Desktop, Gate};
use std::{io::IsTerminal, os::unix::fs::DirBuilderExt, thread::sleep, time::Duration};
fn can_enroll(mode: &str, exists: bool, locked: bool, interactive: bool) -> bool {
    mode == "enroll" && !exists && !locked && interactive
}
fn can_calibrate(mode: &str, exists: bool, locked: bool, interactive: bool) -> bool {
    mode == "calibrate" && exists && !locked && interactive
}
fn main() -> Result<()> {
    ensure!(unsafe { libc::getuid() } != 0, "do not run as root");
    ensure!(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } == 0);
    let mode = std::env::args().nth(1).unwrap_or_default();
    let mode = mode.as_str();
    ensure!(
        matches!(
            mode,
            "ui" | "check-ui" | "enroll" | "calibrate" | "check" | "doctor" | "watch" | "run"
        ),
        "usage: glance ui|check-ui|enroll|calibrate|check|doctor|watch|run"
    );
    let home = std::env::var_os("HOME").context("no home")?;
    let dir = Path::new(&home).join(".local/share/glance");
    let path = dir.join("face.v1");
    let entry = keyring::Entry::new("org.glance.Ubuntu", "face-v1")?;
    let desktop = Desktop::new()?;
    let mut engine = vision::Engine::new()?;
    if matches!(mode, "ui" | "check-ui") {
        ensure!(!desktop.locked()?);
        let anchor = vault::restore(&path, &entry)?;
        let existing = vault::angles(&path, &entry, &anchor)?;
        return vision::ui::run(
            &mut engine,
            &desktop,
            &anchor,
            existing.as_deref(),
            mode == "check-ui",
            |poses| {
                ensure!(!desktop.locked()?);
                vault::save_angles(&path, &entry, &anchor, poses)
            },
        );
    }
    if mode == "doctor" {
        desktop.locked()?;
        desktop.idle()?;
        fs::metadata(vision::DEVICE)?;
        if path.try_exists()? {
            let anchor = vault::restore(&path, &entry)?;
            let extra = vault::angles(&path, &entry, &anchor)?;
            println!(
                "Enrollment verified: {}",
                if extra.is_some() {
                    "multi-angle"
                } else {
                    "original only"
                }
            )
        } else {
            println!("Not enrolled. Run glance enroll.")
        };
        println!("Desktop, models and device detected");
        return Ok(());
    }
    if mode == "enroll" {
        ensure!(
            can_enroll(
                mode,
                path.try_exists()?,
                desktop.locked()?,
                std::io::stdin().is_terminal()
            ),
            "requires an unlocked terminal and no existing enrollment"
        );
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        ensure!(
            matches!(entry.get_secret(), Err(keyring::Error::NoEntry)),
            "key already exists or keyring unavailable"
        );
        println!("Only your face should be visible. Look straight ahead. Press Enter to start, Ctrl+C to cancel.");
        let mut line = String::new();
        ensure!(std::io::stdin().read_line(&mut line)? > 0 && line.trim().is_empty());
        ensure!(!desktop.locked()?);
        let face = zeroize::Zeroizing::new(engine.capture(None)?);
        println!("Look straight, then turn slightly to one side and hold.");
        engine.capture(Some(&face))?;
        ensure!(!desktop.locked()?);
        vault::save(&path, &entry, &face)?;
        println!("Enrolled. Your service will detect the template automatically.");
        return Ok(());
    }
    if mode == "calibrate" {
        ensure!(
            can_calibrate(
                mode,
                path.try_exists()?,
                desktop.locked()?,
                std::io::stdin().is_terminal()
            ),
            "Calibration needs an existing enrollment and an unlocked local terminal"
        );
        let anchor = vault::restore(&path, &entry)?;
        println!("Keep only your face in view. First verify your original enrollment, then follow three pose prompts. Press Enter to start, Ctrl+C to cancel.");
        let mut line = String::new();
        ensure!(
            std::io::stdin().read_line(&mut line)? > 0 && line.trim().is_empty(),
            "Cancelled"
        );
        ensure!(!desktop.locked()?);
        println!("Verification: look straight until prompted.");
        engine.verify(&anchor, None, true)?;
        let angles = engine.calibrate(&anchor, &desktop)?;
        ensure!(!desktop.locked()?);
        println!("Final check: look straight until prompted.");
        engine.verify(&anchor, Some(&angles), true)?;
        ensure!(!desktop.locked()?);
        vault::save_angles(&path, &entry, &anchor, &angles)?;
        println!("Calibration saved. Glance will use it on the next scan.");
        return Ok(());
    }
    if mode == "check" {
        ensure!(!desktop.locked()?);
        let face = vault::restore(&path, &entry)?;
        println!("Look straight at the camera. Wait for the turn prompt.");
        let poses = vault::angles(&path, &entry, &face)?;
        engine.verify(&face, poses.as_deref(), true)?;
        println!("Matched (no unlock)");
        return Ok(());
    }
    if !path.try_exists()? {
        println!("Waiting for explicit enrollment; camera off");
        while !path.try_exists()? {
            sleep(Duration::from_secs(2))
        }
    }
    let reference = vault::restore(&path, &entry)?;
    println!("Loaded enrollment: {mode}");
    let mut gate = Gate::default();
    loop {
        let locked = desktop.hint()?;
        sleep(Duration::from_millis(if locked { 100 } else { 450 }));
        if !gate.trigger(locked, if locked { desktop.idle()? } else { 0 }) {
            continue;
        }
        if !desktop.locked().unwrap_or(false) {
            continue;
        }
        let start = vision::now();
        let poses = vault::angles(&path, &entry, &reference)?;
        let ok = engine.verify(&reference, poses.as_deref(), false).is_ok();
        if ok {
            ensure!(
                *vault::restore(&path, &entry)? == *reference
                    && vault::angles(&path, &entry, &reference)?.as_deref() == poses.as_deref(),
                "enrollment changed"
            );
            desktop.finish(ok, start, mode == "watch")?;
            println!("Matched ({mode})")
        } else {
            println!("Scan failed; password still available")
        }
    }
}
#[test]
fn calibration_is_explicit() {
    assert!(can_calibrate("calibrate", true, false, true));
    for mode in ["run", "watch", "enroll", "doctor", "check"] {
        assert!(!can_calibrate(mode, true, false, true));
    }
    assert!(!can_calibrate("calibrate", false, false, true));
    assert!(!can_calibrate("calibrate", true, true, true));
    assert!(!can_calibrate("calibrate", true, false, false));
}
#[test]
fn no_overwrite() {
    assert!(can_enroll("enroll", false, false, true));
    for mode in ["run", "watch", "check", "doctor"] {
        assert!(!can_enroll(mode, false, false, true));
    }
    assert!(!can_enroll("enroll", true, false, true));
    assert!(!can_enroll("enroll", false, true, true));
    assert!(!can_enroll("enroll", false, false, false));
}
