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
fn daemon_lock(runtime: &Path) -> Result<fs::File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};

    ensure!(runtime.is_absolute(), "expected absolute XDG_RUNTIME_DIR");
    let path = std::ffi::CString::new(runtime.as_os_str().as_bytes())?;
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC) as u64;
    how.resolve = libc::RESOLVE_NO_SYMLINKS;
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            libc::AT_FDCWD,
            path.as_ptr(),
            &how,
            std::mem::size_of_val(&how),
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error()).context("open XDG_RUNTIME_DIR");
    }
    let dir = unsafe { fs::File::from_raw_fd(fd as i32) };
    let uid = unsafe { libc::getuid() };
    let meta = dir.metadata()?;
    ensure!(
        meta.uid() == uid && meta.mode() & 0o777 == 0o700,
        "unsafe XDG_RUNTIME_DIR"
    );

    // Pin the validated directory and keep the same lock inode across restarts.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            c"glance.lock".as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
            0o600 as libc::mode_t,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error()).context("open Glance daemon lock");
    }
    let file = unsafe { fs::File::from_raw_fd(fd) };
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.uid() == uid && meta.mode() & 0o077 == 0,
        "unsafe Glance daemon lock"
    );
    file.try_lock()
        .context("Cannot claim Glance daemon lock; check systemctl --user status glance")?;
    Ok(file)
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
    let _guard = if matches!(mode, "run" | "watch") {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").context("missing XDG_RUNTIME_DIR")?;
        Some(daemon_lock(Path::new(&runtime))?)
    } else {
        None
    };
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
        match desktop.prompt() {
            Ok(_) => println!("GNOME prompt bridge connected"),
            Err(e) => {
                eprintln!("GNOME prompt bridge unavailable; face unlock paused until loaded: {e}")
            }
        }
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
    let mut unavailable = false;
    loop {
        let locked = desktop.hint()?;
        if !locked {
            sleep(Duration::from_millis(350));
            continue;
        }
        let token = match desktop.prompt() {
            Ok(token) => {
                unavailable = false;
                token
            }
            Err(e) => {
                if !unavailable {
                    eprintln!("GNOME prompt bridge unavailable; camera off: {e}");
                }
                unavailable = true;
                sleep(Duration::from_millis(500));
                continue;
            }
        };
        if token.is_empty() || !gate.trigger(locked, &token) || !desktop.locked().unwrap_or(false) {
            sleep(Duration::from_millis(80));
            continue;
        }
        let start = vision::now();
        let poses = vault::angles(&path, &entry, &reference)?;
        println!("Scan triggered; opening camera");
        if let Err(error) = engine.verify_prompt(&reference, poses.as_deref(), &|| {
            desktop.still_shown(&token)
        }) {
            eprintln!("{}", scan_failure(&error, vision::now() - start));
        } else {
            ensure!(
                *vault::restore(&path, &entry)? == *reference
                    && vault::angles(&path, &entry, &reference)?.as_deref() == poses.as_deref(),
                "enrollment changed"
            );
            if desktop.finish(&token, start, mode == "watch")? {
                println!("Matched; unlock requested");
            } else {
                println!("Matched; no unlock (dry run, stale scan or prompt closed)");
            }
        }
    }
}
fn scan_failure(error: &anyhow::Error, elapsed: i64) -> String {
    format!("Scan failed after {elapsed} ms: {error:#}; password still available")
}
#[test]
fn one_daemon_per_user() {
    use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
    let dir = std::env::temp_dir().join(format!("glance-test-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let lock = dir.join("glance.lock");
    let first = daemon_lock(&dir).unwrap();
    assert!(daemon_lock(&dir).is_err());
    drop(first);
    let metadata = lock.metadata().unwrap();
    assert_eq!(metadata.mode() & 0o777, 0o600);
    drop(daemon_lock(&dir).unwrap());
    assert_eq!(lock.metadata().unwrap().ino(), metadata.ino());
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(daemon_lock(&dir).is_err());
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    symlink(&dir, dir.join("alias")).unwrap();
    assert!(daemon_lock(&dir.join("alias")).is_err());
    fs::rename(&lock, dir.join("target")).unwrap();
    symlink("target", &lock).unwrap();
    assert!(daemon_lock(&dir).is_err());
    fs::remove_dir_all(dir).unwrap();
}
#[test]
fn camera_failure_reaches_service_log() {
    let error = anyhow::Error::from(std::io::Error::from_raw_os_error(libc::EBUSY))
        .context("camera stream start failed");
    let message = scan_failure(&error, 37);
    assert!(message.contains("camera stream start failed"));
    assert!(message.contains("os error 16"));
    assert!(message.contains("37 ms"));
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
