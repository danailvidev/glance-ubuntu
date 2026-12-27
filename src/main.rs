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
fn main() -> Result<()> {
    ensure!(unsafe { libc::getuid() } != 0, "do not run as root");
    ensure!(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } == 0);
    let mode = std::env::args().nth(1).unwrap_or_default();
    let mode = mode.as_str();
    ensure!(
        matches!(mode, "enroll" | "check" | "doctor" | "watch" | "run"),
        "usage: glance enroll|check|doctor|watch|run"
    );
    let home = std::env::var_os("HOME").context("no home")?;
    let dir = Path::new(&home).join(".local/share/glance");
    let path = dir.join("face.v1");
    let entry = keyring::Entry::new("org.glance.Ubuntu", "face-v1")?;
    let desktop = Desktop::new()?;
    let mut engine = vision::Engine::new()?;
    if mode == "doctor" {
        desktop.locked()?;
        desktop.idle()?;
        fs::metadata(vision::DEVICE)?;
        if path.try_exists()? {
            vault::restore(&path, &entry)?;
            println!("Enrollment verified")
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
    if mode == "check" {
        ensure!(!desktop.locked()?);
        let face = vault::restore(&path, &entry)?;
        println!("Look ahead, then turn slightly.");
        engine.capture(Some(&face))?;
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
        let ok = engine.capture(Some(&reference)).is_ok();
        if ok {
            ensure!(
                *vault::restore(&path, &entry)? == *reference,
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
fn no_overwrite() {
    assert!(can_enroll("enroll", false, false, true));
    for mode in ["run", "watch", "check", "doctor"] {
        assert!(!can_enroll(mode, false, false, true));
    }
    assert!(!can_enroll("enroll", true, false, true));
    assert!(!can_enroll("enroll", false, true, true));
    assert!(!can_enroll("enroll", false, false, false));
}
