//! F-window-refusal's tests: a listing whose session died and whose new one is refused — a
//! master's start that could not ask once the TUI had held the terminal, as while a window it
//! switched to has the screen (F-ssh-tty, `src/remote/sftp/master.rs`) — says the refusal on the
//! status row, what to do before ssh's words, then what the old session said; a session the
//! server refuses, as an open says it; a new one that connects still lists. The terminal's half
//! is `gui::term`'s `a_refused_reconnect_is_on_the_terminals_status_row`.

use super::*;
use std::sync::atomic::AtomicBool;

/// What ssh said where it would have asked for a password, the host named as ssh names it.
const ASKED: &str = "box: Permission denied (publickey,password).";

/// What to do, as the refusal's status-row line says it first.
const TODO: &str = "box: ssh cannot ask here — open it with sopen in another shell first";

/// What every request on the dead session says.
const DEAD: &str = "the session is closed";

/// The browser's own session after it died: every request ends without an answer, as on an SFTP
/// session whose channel closed.
pub(super) struct Dead;

fn dead<T>() -> Result<T> {
    Err(crate::remote::link_lost(DEAD))
}

impl RemoteFs for Dead {
    fn stat_opt(&mut self, _: &str) -> Result<Option<Stat>> {
        dead()
    }
    fn lstat_opt(&mut self, _: &str) -> Result<Option<Stat>> {
        dead()
    }
    fn realpath(&mut self, _: &str) -> Result<String> {
        dead()
    }
    fn read_head(&mut self, _: &str, _: usize) -> Result<Vec<u8>> {
        dead()
    }
    fn list_dir(&mut self, _: &str) -> Result<Vec<String>> {
        dead()
    }
    fn list_entries(&mut self, _: &str) -> Result<Vec<crate::remote::Entry>> {
        dead()
    }
    fn read_to(&mut self, _: &str, _: &mut dyn Write, _: &mut dyn FnMut(u64)) -> Result<u64> {
        dead()
    }
    fn create_from(
        &mut self,
        _: &Path,
        _: &str,
        _: Option<crate::remote::Like>,
    ) -> std::result::Result<crate::remote::Uploaded, crate::remote::CreateError> {
        let created = crate::remote::Created::No;
        Err(crate::remote::CreateError::new(
            created,
            anyhow::anyhow!(DEAD),
        ))
    }
    fn set_mode(&mut self, _: &str, _: u32) -> Result<()> {
        dead()
    }
    fn rename_over(&mut self, _: &str, _: &str) -> Result<()> {
        dead()
    }
    fn link_new(&mut self, _: &str, _: &str) -> Result<()> {
        dead()
    }
    fn remove(&mut self, _: &str) -> Result<()> {
        dead()
    }
}

impl Browser {
    /// Tests (here and the terminal's): the browser's own session dies — its next listing fails,
    /// and so does the request that tells the folder's fault from the session's.
    pub(crate) fn session_died(&mut self) {
        *self.conn.lock().unwrap() = Box::new(Dead);
    }
}

/// A `Connect` refused while `refused` is set — as a master's start that could not ask refuses,
/// ssh having said [`ASKED`] — that connects to this machine once it is not.
fn refusing(refused: &Arc<AtomicBool>) -> Connect {
    let refused = refused.clone();
    Arc::new(move || {
        if refused.load(Ordering::SeqCst) {
            return Err(crate::remote::unasked_refusal("box", ASKED));
        }
        Ok(Box::new(LocalFs::new()) as Box<dyn RemoteFs + Send>)
    })
}

/// The window's status row as its cells show it: on a 1000 × 700 window, the row above the
/// F-keys'.
fn status_row(fx: &Fx) -> String {
    let row = Rect::from_min_max(
        Pos2::new(0.0, 700.0 - 32.0),
        Pos2::new(1000.0, 700.0 - 16.0),
    );
    let rows: Vec<String> = fx.drv.column(row).into_iter().map(|(_, t)| t).collect();
    rows.join("\n")
}

/// Enter on `alpha`, the bar first put on it, and the listing it starts ended.
fn enter_alpha(fx: &mut Fx) {
    fx.select("alpha");
    fx.key(Key::Enter);
    fx.settle();
}

/// In the window — one a switch from the TUI opened: from then on a master's start refuses where
/// ssh would have asked — the folder's session died and the new one is refused. The status row
/// says what to do first, as the refusal's own line does (F-ssh-tty), then what the old session
/// said, in the error colour; the panel stays where it was. Once the host is opened elsewhere,
/// Enter again lists it and the line goes.
#[test]
fn a_refused_reconnect_is_on_the_windows_status_row() {
    let refused = Arc::new(AtomicBool::new(true));
    let mut fx = fixture_with(Some("box"), refusing(&refused), None);
    fx.b.session_died();
    enter_alpha(&mut fx);
    let said = fx.b.status_line();
    let refusal = format!("{TODO} · Permission denied (publickey,password).");
    assert_eq!(said.text, format!("left panel: {refusal} · {DEAD}"));
    assert!(said.error, "in the error colour");
    let row = status_row(&fx);
    assert!(
        row.contains(&format!("left panel: {TODO}")),
        "what to do, on the window's row: {row:?}"
    );
    assert_eq!(fx.b.panels[0].dir, fx.root, "the panel stays where it was");
    refused.store(false, Ordering::SeqCst);
    enter_alpha(&mut fx);
    assert_eq!(fx.b.panels[0].dir, format!("{}/alpha", fx.root));
    assert_eq!(fx.names(0), ["..", "inner.txt"]);
    let row = status_row(&fx);
    assert!(!row.contains(TODO), "the line went: {row:?}");
}

/// …and a new session the server refuses (sshd's MaxSessions) is said as an open says it (06
/// §6's line, not ssh's words, as `w8a_v10_a_refused_session_at_open_is_said_on_the_status_row`),
/// before what the old session said.
#[test]
fn a_session_refused_on_the_reconnect_is_said_as_at_an_open() {
    let connect: Connect = Arc::new(|| {
        anyhow::bail!(
            "cannot start sftp on box: mux_client_request_session: session request failed: \
             Session open refused by peer"
        )
    });
    let mut fx = fixture_with(Some("box"), connect, None);
    fx.b.session_died();
    enter_alpha(&mut fx);
    let refused = crate::stream::SESSION_REFUSED;
    let said = fx.b.status_line();
    assert_eq!(said.text, format!("left panel: {refused} · {DEAD}"));
    assert!(said.error, "in the error colour");
}

/// The folder's session died and the new one connects: the listing runs on it as before — the
/// folder listed, no error on the status row.
#[test]
fn a_reconnect_that_connects_still_lists() {
    let refused = Arc::new(AtomicBool::new(false));
    let mut fx = fixture_with(Some("box"), refusing(&refused), None);
    fx.b.session_died();
    enter_alpha(&mut fx);
    assert_eq!(fx.b.panels[0].dir, format!("{}/alpha", fx.root));
    assert_eq!(fx.names(0), ["..", "inner.txt"]);
    assert_eq!(fx.b.list_errors, [None, None]);
    assert!(!fx.b.status_line().error, "{:?}", fx.b.status_line().text);
}
