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
    pub fn prompt(&self) -> Result<String> {
        let (token,): (String,) = self
            .user
            .with_proxy(
                "org.gnome.Shell",
                "/org/gnome/Shell/Glance",
                Duration::from_millis(400),
            )
            .method_call("org.gnome.Shell.Glance", "GetPrompt", ())?;
        Ok(token)
    }
    pub fn still_shown(&self, token: &str) -> bool {
        self.hint().unwrap_or(false)
            && self
                .prompt()
                .is_ok_and(|current| same_prompt(token, &current))
    }
    pub fn finish(&self, token: &str, start: i64, dry: bool) -> Result<bool> {
        if ready_to_unlock(
            || self.locked(),
            || self.still_shown(token),
            || vision::now() - start,
            dry,
        )? {
            let (): () =
                self.sys
                    .with_proxy(DEST, &self.path, TIME)
                    .method_call(IF, "Unlock", ())?;
            return Ok(true);
        }
        Ok(false)
    }
}
fn ready_to_unlock(
    locked: impl FnOnce() -> Result<bool>,
    shown: impl FnOnce() -> bool,
    elapsed: impl FnOnce() -> i64,
    dry: bool,
) -> Result<bool> {
    let session_locked = locked()?;
    Ok(allow(shown(), session_locked, elapsed(), dry))
}
fn allow(matched: bool, locked: bool, elapsed: i64, dry: bool) -> bool {
    matched && locked && (0..6500).contains(&elapsed) && !dry
}
#[derive(Default)]
pub struct Gate(String);
fn same_prompt(expected: &str, actual: &str) -> bool {
    !expected.is_empty() && expected == actual
}
impl Gate {
    pub fn trigger(&mut self, locked: bool, prompt: &str) -> bool {
        if !locked || prompt.is_empty() || self.0 == prompt {
            return false;
        }
        self.0 = prompt.to_owned();
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_new_prompt_can_trigger() {
        let mut g = Gate::default();
        assert!(!g.trigger(false, "first"));
        assert!(!g.trigger(true, ""));
        assert!(g.trigger(true, "first"));
        assert!(!g.trigger(true, "first"));
        assert!(!g.trigger(true, ""));
        assert!(g.trigger(true, "second"));
        assert!(g.trigger(true, "third"));
        assert!(!same_prompt("", ""));
        assert!(!same_prompt("first", "second"));
        assert!(same_prompt("first", "first"));
    }
    #[test]
    #[ignore]
    fn local_desktop() -> Result<()> {
        let d = Desktop::new()?;
        assert!(!d.locked()?);
        assert!(d.prompt()?.is_empty());
        Ok(())
    }
    #[test]
    fn dismissal_during_session_validation_blocks_unlock() -> Result<()> {
        let prompt = std::cell::Cell::new("first");
        assert!(!ready_to_unlock(
            || {
                prompt.set("");
                Ok(true)
            },
            || same_prompt("first", prompt.get()),
            || 100,
            false,
        )?);
        let age = std::cell::Cell::new(6400);
        assert!(!ready_to_unlock(
            || Ok(true),
            || {
                age.set(6500);
                true
            },
            || age.get(),
            false,
        )?);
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
