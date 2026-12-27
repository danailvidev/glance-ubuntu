use super::*;
use dbus::{
    blocking::{stdintf::org_freedesktop_dbus::Properties, Connection},
    Path as Obj,
};
use std::time::Duration;
const DEST: &str = "org.freedesktop.login1";
const IF: &str = "org.freedesktop.login1.Session";
const TIME: Duration = Duration::from_secs(2);
pub struct Desktop {
    sys: Connection,
    user: Connection,
    path: Obj<'static>,
}
impl Desktop {
    pub fn new() -> Result<Self> {
        let sys = Connection::new_system()?;
        let user = Connection::new_session()?;
        let sid: String = sys
            .with_proxy(DEST, "/org/freedesktop/login1/session/auto", TIME)
            .get(IF, "Id")?;
        let (path,) = sys
            .with_proxy(DEST, "/org/freedesktop/login1", TIME)
            .method_call("org.freedesktop.login1.Manager", "GetSession", (sid,))?;
        Ok(Self { sys, user, path })
    }
    pub fn locked(&self) -> Result<bool> {
        let p = self.sys.with_proxy(DEST, &self.path, TIME);
        let (uid, _): (u32, Obj) = p.get(IF, "User")?;
        let (seat, _): (String, Obj) = p.get(IF, "Seat")?;
        ensure!(
            uid == unsafe { libc::getuid() }
                && seat == "seat0"
                && p.get::<bool>(IF, "Active")?
                && !p.get::<bool>(IF, "Remote")?
                && p.get::<String>(IF, "Class")? == "user"
                && matches!(p.get::<String>(IF, "Type")?.as_str(), "wayland" | "x11"),
            "not an active local graphical session"
        );
        self.hint()
    }
    pub fn hint(&self) -> Result<bool> {
        Ok(self
            .sys
            .with_proxy(DEST, &self.path, TIME)
            .get(IF, "LockedHint")?)
    }
    pub fn idle(&self) -> Result<u64> {
        let (ms,) = self
            .user
            .with_proxy(
                "org.gnome.Mutter.IdleMonitor",
                "/org/gnome/Mutter/IdleMonitor/Core",
                TIME,
            )
            .method_call("org.gnome.Mutter.IdleMonitor", "GetIdletime", ())?;
        Ok(ms)
    }
    pub fn finish(&self, matched: bool, start: i64, dry: bool) -> Result<()> {
        if allow(matched, self.locked()?, vision::now() - start, dry) {
            let (): () =
                self.sys
                    .with_proxy(DEST, &self.path, TIME)
                    .method_call(IF, "Unlock", ())?;
        }
        Ok(())
    }
}
fn allow(matched: bool, locked: bool, elapsed: i64, dry: bool) -> bool {
    matched && locked && (0..6500).contains(&elapsed) && !dry
}
#[derive(Default)]
pub struct Gate(bool);
impl Gate {
    pub fn trigger(&mut self, locked: bool, idle: u64) -> bool {
        let fire = self.0 && locked && idle < 900;
        self.0 = locked && idle >= 2000;
        fire
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gate() {
        let mut g = Gate::default();
        for (locked, idle, expected) in [
            (false, 0, false),
            (true, 0, false),
            (true, 2000, false),
            (true, 10, true),
            (true, 20, false),
            (true, 2100, false),
            (false, 0, false),
            (true, 1, false),
        ] {
            assert_eq!(g.trigger(locked, idle), expected)
        }
    }
    #[test]
    #[ignore]
    fn local_desktop() -> Result<()> {
        let d = Desktop::new()?;
        assert!(!d.locked()?);
        d.idle()?;
        Ok(())
    }
    #[test]
    fn stale() {
        assert!(allow(true, true, 4800, false));
        assert!(!allow(false, true, 1, false));
        assert!(!allow(true, false, 1, false));
        assert!(!allow(true, true, 8000, false));
        assert!(!allow(true, true, 1, true));
    }
}
