//! The lists of a host whose link is lost, an open viewer, the preview and the directory tree come
//! back by themselves (`.prd/19-reconnect.md` §6): `sopen --tui` on a pty on a folder of the
//! private sshd, behind a TCP proxy that goes silent, is cut and comes back. (A page is drawn in no
//! terminal: `gui::browser::tests::nt_page`, and on WebKit `gui::web::mac`.) The tests wait for
//! what they assert, up to a hang's ceiling.

use super::*;
use std::io::{Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The proxy's ways: bytes pass; they are held, the connections kept; every connection is closed
/// and none is taken.
const UP: u8 = 0;
const SILENT: u8 = 1;
const CUT: u8 = 2;

/// A TCP proxy on a free loopback port. Cut as it goes, so every master behind it ends.
struct Proxy {
    port: u16,
    way: Arc<AtomicU8>,
    live: Arc<Mutex<Vec<(TcpStream, TcpStream)>>>,
}

impl Proxy {
    fn to(target: u16) -> Proxy {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = Proxy {
            port: listener.local_addr().unwrap().port(),
            way: Arc::default(),
            live: Arc::default(),
        };
        let (way, live) = (proxy.way.clone(), proxy.live.clone());
        std::thread::spawn(move || {
            for client in listener.incoming() {
                let Ok(client) = client else { continue };
                let mut live = live.lock().unwrap();
                if way.load(Ordering::SeqCst) == CUT {
                    continue;
                }
                let Ok(server) = TcpStream::connect(("127.0.0.1", target)) else {
                    continue;
                };
                for (from, to) in [(&client, &server), (&server, &client)] {
                    let (from, to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
                    let way = way.clone();
                    std::thread::spawn(move || pump(from, to, &way));
                }
                live.push((client, server));
            }
        });
        proxy
    }

    fn set(&self, way: u8) {
        // Under the lock a connection is taken under: none slips past a cut.
        let live = self.live.lock().unwrap();
        self.way.store(way, Ordering::SeqCst);
        if way == CUT {
            for end in live.iter().flat_map(|(a, b)| [a, b]) {
                let _ = end.shutdown(Shutdown::Both);
            }
        }
    }

    /// The connections open through it now: one for each master.
    fn open(&self) -> usize {
        let mut live = self.live.lock().unwrap();
        live.retain(|(client, _)| {
            client.set_nonblocking(true).unwrap();
            let gone = matches!(client.peek(&mut [0]), Ok(0));
            client.set_nonblocking(false).unwrap();
            !gone
        });
        live.len()
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.set(CUT);
    }
}

fn pump(mut from: TcpStream, mut to: TcpStream, way: &AtomicU8) {
    let mut buf = [0; 16 * 1024];
    while let Ok(n @ 1..) = from.read(&mut buf) {
        while way.load(Ordering::SeqCst) == SILENT {
            std::thread::sleep(Duration::from_millis(5));
        }
        if to.write_all(&buf[..n]).is_err() {
            break;
        }
    }
    let _ = from.shutdown(Shutdown::Both);
    let _ = to.shutdown(Shutdown::Both);
}

/// A terminal's screen of 100×30, as much of one as sopen's output needs: the cursor put
/// somewhere, the screen cleared, a character in a cell.
struct Screen {
    cells: Vec<Vec<char>>,
    at: (usize, usize),
    /// An escape sequence begun, or a character's first bytes.
    pending: Vec<u8>,
}

impl Screen {
    fn new() -> Screen {
        Screen {
            cells: vec![vec![' '; 100]; 30],
            at: (0, 0),
            pending: Vec::new(),
        }
    }

    fn feed(&mut self, byte: u8) {
        self.pending.push(byte);
        let seq = std::mem::take(&mut self.pending);
        match seq.as_slice() {
            // CSI, to its final byte.
            [0x1b, b'[', args @ .., end @ 0x40..=0x7e] => {
                let args = String::from_utf8_lossy(args).into_owned();
                let mut n = args.split(';').map(|n| n.parse().unwrap_or(1));
                match end {
                    b'H' => self.at = (n.next().unwrap_or(1) - 1, n.next().unwrap_or(1) - 1),
                    b'J' => self.cells = Screen::new().cells,
                    _ => {}
                }
            }
            // OSC, DCS and APC, to their end.
            [0x1b, b']' | b'P' | b'_', .., 0x07] | [0x1b, b']' | b'P' | b'_', .., 0x1b, b'\\'] => {}
            [0x1b] | [0x1b, b'[' | b']' | b'P' | b'_', ..] => self.pending = seq,
            [0x1b, _] | [..=0x1f] => {}
            bytes => match std::str::from_utf8(bytes) {
                Ok(text) => {
                    let (row, col) = self.at;
                    let cell = self.cells.get_mut(row).and_then(|r| r.get_mut(col));
                    if let (Some(cell), Some(c)) = (cell, text.chars().next()) {
                        *cell = c;
                    }
                    self.at.1 += 1;
                }
                Err(_) if bytes.len() < 4 => self.pending = seq,
                Err(_) => {}
            },
        }
    }

    fn rows(&self) -> Vec<String> {
        self.cells.iter().map(|row| row.iter().collect()).collect()
    }
}

/// `sopen --tui` on a pty of its own, its keys the test's.
struct Tui {
    child: Reaped,
    keys: std::fs::File,
    screen: Arc<Mutex<Screen>>,
}

impl Tui {
    fn open(net: &Net, source: &str) -> Tui {
        let mut cmd = net.sopen();
        cmd.args(["--here", "--tui", source]);
        let (child, master) = started_on_a_terminal((100, 30), cmd, true);
        let keys = std::fs::File::from(master);
        let mut shown = keys.try_clone().unwrap();
        let screen = Arc::new(Mutex::new(Screen::new()));
        let theirs = screen.clone();
        std::thread::spawn(move || {
            let mut buf = [0; 4096];
            while let Ok(n @ 1..) = shown.read(&mut buf) {
                let mut screen = theirs.lock().unwrap();
                buf[..n].iter().for_each(|b| screen.feed(*b));
            }
        });
        Tui {
            child,
            keys,
            screen,
        }
    }

    fn press(&mut self, keys: &str) {
        self.keys.write_all(keys.as_bytes()).unwrap();
    }

    fn rows(&self) -> Vec<String> {
        self.screen.lock().unwrap().rows()
    }

    /// The screen once it is as `done` says.
    #[track_caller]
    fn until(&mut self, what: &str, done: impl Fn(&[String]) -> bool) -> Vec<String> {
        let until = Instant::now() + HANG_GUARD;
        loop {
            let rows = self.rows();
            if done(&rows) {
                return rows;
            }
            let ended = self.child.0.as_mut().unwrap().try_wait().unwrap();
            assert!(
                ended.is_none() && Instant::now() < until,
                "{what}: not on the screen ({ended:?})\n{}",
                rows.join("\n")
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[track_caller]
    fn shows(&mut self, what: &str) -> Vec<String> {
        self.until(what, |rows| rows.iter().any(|row| row.contains(what)))
    }

    /// Ctrl+Q ends it with 0.
    fn quit(mut self) {
        self.press("\x11");
        let status = ended(&mut self.child);
        assert_eq!(status.code(), Some(0));
    }
}

/// The left side's rows between its head and its rule.
fn left(rows: &[String]) -> Vec<String> {
    let side = rows[3..24].iter();
    side.map(|row| row.chars().take(49).collect()).collect()
}

/// The private sshd, with hosts reached through the proxy: `box`, and `far` behind the jump host
/// `gate`; a folder of 60 files and a folder.
struct Net {
    // Before the sshd: its cut ends the masters.
    proxy: Proxy,
    sshd: PrivateSshd,
    home: tempfile::TempDir,
    folder: PathBuf,
}

impl Net {
    fn start() -> Option<Net> {
        let home = tempfile::tempdir().unwrap();
        let served = std::fs::canonicalize(home.path()).unwrap();
        // The account's home is this folder, never the machine's own: a tree reads below it.
        let args = format!("-d {} -P expand-path", served.display());
        let sshd = PrivateSshd::start_with(&args)?;
        let dir = sshd.dir.path().to_path_buf();
        let config = std::fs::read_to_string(dir.join("sshd_config")).unwrap();
        let port: u16 = (config.lines())
            .find_map(|l| l.strip_prefix("Port ")?.parse().ok())
            .unwrap();
        let proxy = Proxy::to(port);
        let ssh_config = dir.join("ssh_config");
        let direct = std::fs::read_to_string(&ssh_config).unwrap();
        let user = (direct.lines())
            .find_map(|l| l.trim().strip_prefix("User "))
            .unwrap();
        let d = dir.display();
        let host = |name: &str, port: u16, extra: &str| {
            format!(
                "Host {name}\n  HostName 127.0.0.1\n  Port {port}\n  User {user}\n  {extra}\n  \
                 IdentityFile {d}/userkey\n  IdentitiesOnly yes\n  \
                 UserKnownHostsFile {d}/known\n  StrictHostKeyChecking no\n"
            )
        };
        let hosts = [
            host("box", proxy.port, ""),
            host("gate", proxy.port, ""),
            host("far", port, "ProxyJump gate"),
        ];
        std::fs::write(&ssh_config, direct.clone() + &hosts.concat()).unwrap();
        let folder = served.join("on-box");
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        for n in 0..60 {
            std::fs::write(folder.join(format!("f{n:02}")), "x\n").unwrap();
        }
        std::fs::write(folder.join("sub/inside"), "x\n").unwrap();
        let net = Net {
            proxy,
            sshd,
            home,
            folder,
        };
        let out = net.list("box");
        if !out.status.success() {
            // A machine whose sshd runs but will not let this user in: no receipt.
            let said = text(&out.stderr);
            assert!(
                std::env::var_os("SOPEN_REQUIRE_SSHD").is_none(),
                "SOPEN_REQUIRE_SSHD is set but the private sshd refused the login: {said}"
            );
            eprintln!("skipping: the private sshd refused the login: {said}");
            return None;
        }
        Some(net)
    }

    fn sopen(&self) -> Command {
        let mut cmd = sopen_command(self.home.path());
        cmd.env("PATH", &self.sshd.path)
            // Short: ssh's control socket path must fit 104 bytes.
            .env("SOPEN_STATE_DIR", self.sshd.dir.path().join("st"));
        cmd
    }

    fn source(&self, host: &str) -> String {
        format!("{host}:{}", self.folder.display())
    }

    /// The folder listed by a sopen of its own, as in another shell.
    fn list(&self, host: &str) -> Output {
        let mut cmd = self.sopen();
        cmd.args(["--here", &self.source(host)])
            .env("SOPEN_LIST", "1");
        finished(cmd, "sopen on the private sshd")
    }

    /// The master at the only path is told to let go of it, as another sopen's link does.
    fn stop_master(&self) {
        let state = std::fs::read_dir(self.sshd.dir.path().join("st")).unwrap();
        let control = state
            .map(|e| e.unwrap().path())
            .find(|p| text(p.file_name().unwrap().as_encoded_bytes()).starts_with("cm-"));
        let mut stop = self.sshd.ssh();
        stop.arg("-S").arg(control.expect("a master"));
        let out = finished(
            {
                stop.args(["-O", "stop", "box"]);
                stop
            },
            "ssh -O stop",
        );
        assert!(out.status.success(), "{}", text(&out.stderr));
    }

    fn logins(&self) -> usize {
        self.sshd.seen().1
    }
}

const NO_CONNECTION: &str = "box: no connection, trying again";

/// The real sequence, two browsers on one path: the link cut, both say so and keep what they
/// show, a key waits for nothing; it is back, and both list again without a key pressed, the
/// scrolled one with its bar, its selection and its first row — over one new master, no process
/// left with a connection of its own.
#[test]
fn nc_cut_links_come_back_by_themselves_over_one_master() {
    let Some(net) = Net::start() else { return };
    let mut a = Tui::open(&net, &net.source("box"));
    let mut b = Tui::open(&net, &net.source("box"));
    b.shows("f00");
    a.shows("f00");
    assert_eq!((net.logins(), net.proxy.open()), (1, 1), "one master");
    // Two pages down, one entry selected; its preview's title names the one under the bar.
    a.press("\x1b[6~\x1b[6~ ");
    a.shows("1 selected");
    let bar = |rows: &[String]| {
        let title = rows.iter().find(|row| row.contains("/on-box/f"));
        title.map(|t| t.split("/on-box/").last().unwrap()[..3].to_string())
    };
    let before = a.until("the bar's preview", |rows| bar(rows).is_some());
    assert!(!before.iter().any(|row| row.contains(" f00 ")), "scrolled");
    net.proxy.set(CUT);
    for tui in [&mut a, &mut b] {
        tui.shows(NO_CONNECTION);
    }
    std::fs::write(net.folder.join("a-new"), "x\n").unwrap();
    let name = bar(&before).unwrap();
    std::fs::write(net.folder.join(&name), "x".repeat(4321)).unwrap();
    a.press("\x1b[18~");
    let down = a.shows(NO_CONNECTION);
    assert_eq!(left(&down), left(&before), "what was shown stays");
    net.proxy.set(UP);
    b.shows("a-new");
    let after = a.until("the bar's file as it is now", |rows| {
        rows.iter()
            .any(|row| row.contains("4,321") || row.contains("4321"))
    });
    let names = |rows: &[String]| -> Vec<String> {
        let row = |row: &String| row.chars().skip(1).take(8).collect();
        left(rows).iter().map(row).collect()
    };
    assert_eq!(names(&after), names(&before), "the same rows");
    assert!(after.iter().any(|row| row.contains("1 selected")));
    assert_eq!(bar(&after), Some(name));
    assert!(!after.iter().any(|row| row.contains("no connection")));
    // Each master has a connection: the new one has the only one. A start the machine was too slow
    // for is killed and made again, and one told to let go of the path ends within its minute; a
    // process that lost the path would stay.
    assert!(net.logins() >= 2, "a new master");
    let until = Instant::now() + 2 * HANG_GUARD;
    while net.proxy.open() != 1 {
        assert!(Instant::now() < until, "left: {}", net.proxy.open());
        std::thread::sleep(Duration::from_millis(50));
    }
    a.quit();
    b.quit();
    // The start held the lock for itself, and its master does not: the next one waits for nobody.
    net.stop_master();
    let out = net.list("box");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(!text(&out.stderr).contains("waiting"), "the lock is held");
}

/// A first connect that saw a master there just before another sopen's link told it to let go of
/// the path makes a new one, and lists. One it started itself is not made again: a person asked
/// for it would be asked twice.
#[test]
fn nc_a_master_stopped_under_a_first_connect_is_made_again() {
    for there in [true, false] {
        let Some(net) = Net::start() else { return };
        let (dir, st) = (net.home.path().join("bin"), net.sshd.dir.path().join("st"));
        std::fs::create_dir_all(dir.join("once")).unwrap();
        assert_eq!(net.logins(), 1, "the fixture's own master");
        if !there {
            net.stop_master();
        }
        // Just before the session's own ssh, which names no host (`none`), the master lets go.
        let real = net.sshd.dir.path().join("ssh");
        let (real, d, st) = (real.display(), dir.display(), st.display());
        write_stub(
            dir.join("ssh"),
            format!(
                "#!/bin/sh\ncase \" $* \" in *' none '*) if rmdir '{d}/once' 2>/dev/null; then \
                 for ctl in '{st}'/cm-*; do '{real}' -S \"$ctl\" -O stop box 2>/dev/null; done; \
                 fi;; esac\nexec '{real}' \"$@\"\n"
            ),
        );
        let mut cmd = net.sopen();
        cmd.args(["--here", &net.source("box")])
            .env("PATH", format!("{d}:{}", net.sshd.path))
            .env("SOPEN_LIST", "1");
        let out = finished(cmd, "sopen on a master that lets go");
        assert!(!dir.join("once").exists(), "the master let go of the path");
        assert_eq!(out.status.success(), there, "{}", text(&out.stderr));
        assert_eq!(text(&out.stdout).contains("f00"), there);
        assert_eq!(net.logins(), 2, "there: {there}: one start of its own");
    }
}

/// A listing under way on a link gone silent is given up once the link is lost, and the keys are
/// free; the folder is listed again as the host comes back, and a key lists on.
#[test]
fn nc_a_listing_on_a_silent_link_is_given_up() {
    let Some(net) = Net::start() else { return };
    let mut tui = Tui::open(&net, &net.source("box"));
    tui.shows("sub");
    net.proxy.set(SILENT);
    tui.press("\x1b[B\r");
    tui.shows("listing ");
    net.proxy.set(CUT);
    tui.shows(NO_CONNECTION);
    std::fs::write(net.folder.join("a-new"), "x\n").unwrap();
    net.proxy.set(UP);
    // On both sides: a listing on its way holds the keys.
    let rows = tui.until("a-new, twice", |rows| {
        rows.iter().any(|row| row.matches("a-new").count() == 2)
    });
    assert!(!rows.iter().any(|row| row.contains("inside")));
    tui.press("\r");
    tui.shows("inside");
    tui.quit();
}

/// A host that has come to want a password, and one behind a jump host that has: the link needs
/// the person, says so in the status row and asks nothing; once the host is opened in another
/// shell, as the row says, the lists come back by themselves.
#[test]
fn nc_a_host_that_wants_a_password_waits_for_the_person() {
    let Some(net) = Net::start() else { return };
    let keys = net.sshd.dir.path().join("authorized_keys");
    let key = std::fs::read(&keys).unwrap();
    for host in ["box", "far"] {
        let mut tui = Tui::open(&net, &net.source(host));
        tui.shows("f00");
        std::fs::write(&keys, "").unwrap();
        net.proxy.set(CUT);
        tui.shows(&format!("{host}: no connection, trying again"));
        net.proxy.set(UP);
        tui.shows(&format!("{host}: ssh cannot ask here — open it with sopen"));
        std::fs::write(&keys, &key).unwrap();
        let new = format!("a-{host}");
        std::fs::write(net.folder.join(&new), "x\n").unwrap();
        let out = net.list(host);
        assert!(out.status.success(), "{}", text(&out.stderr));
        tui.shows(&new);
        tui.quit();
    }
}

/// A text viewer and the preview over the real thing. The viewer keeps its page and says why the
/// file's end does not come; once the host is back it comes with no key pressed. The bar moved
/// while the host is away: the preview says so, and is there once it is back.
#[test]
fn nv_a_viewer_and_the_preview_come_back() {
    let Some(net) = Net::start() else { return };
    let long: String = (0..1u32 << 17)
        .map(|n| format!("line {n:09} of a long file....\n"))
        .collect();
    std::fs::write(net.folder.join("z-long"), long).unwrap();
    std::fs::write(net.folder.join("z-next"), "the next one\n").unwrap();
    let mut tui = Tui::open(&net, &net.source("box"));
    tui.shows("f00");
    // The last entry but one, opened.
    tui.press("\x1b[F\x1b[A");
    tui.shows("line 000000000");
    tui.press("\r");
    tui.shows("back to the list");
    net.proxy.set(CUT);
    tui.shows(NO_CONNECTION);
    // Ctrl+End: read by nobody yet.
    tui.press("\x1b[1;5F");
    // Whichever: of the read that was cut off, or of the stream's own try to connect, refused
    // before the link knew.
    let rows = tui.until("the reason", |rows| {
        (rows.iter()).any(|row| row.starts_with(" lines 1–") && row.contains(" │ "))
    });
    assert!(rows.iter().any(|row| row.contains("line 000000000")));
    let logins = net.logins();
    net.proxy.set(UP);
    let rows = tui.shows("line 000131071");
    assert!(!rows.iter().any(|row| row.contains("no connection")));
    assert_eq!(net.logins(), logins + 1, "the link's master, none beside");

    tui.press("\x1b");
    tui.shows("line 000000000");
    net.proxy.set(CUT);
    tui.shows(NO_CONNECTION);
    tui.press("\x1b[B");
    tui.shows("z-next: no connection");
    net.proxy.set(UP);
    tui.shows("the next one");
    tui.quit();
}

/// The directory tree over the real thing, scrolled, two folders open: cut, its rows stay, none
/// unreadable; back, with no key pressed, what was made meanwhile is in the open ones, over the
/// link's one new master — the first row and the bar where they were.
#[test]
fn nt_the_tree_comes_back_where_it_was() {
    let Some(net) = Net::start() else { return };
    for n in 0..30 {
        let folder = net.folder.join(format!("t{n:02}"));
        std::fs::create_dir_all(folder.join(format!("in{n:02}"))).unwrap();
        // So that it is a row of its own (05 §3).
        std::fs::write(folder.join("file"), "x").unwrap();
    }
    let mut tui = Tui::open(&net, &net.source("box"));
    tui.shows("t00");
    tui.press("\x1b[21~");
    tui.shows(" on-box ");
    // Open; then, at its end, one of its last folders, the bar in the middle of the screen.
    tui.press("\x1b[C");
    tui.shows(" t10 ");
    tui.press("\x1b[F");
    tui.shows(" t29 ");
    tui.press(&("\x1b[A".repeat(5) + "\x1b[C"));
    let side = |rows: &[String]| -> Vec<String> {
        let name = |row: &String| row.chars().skip(1).take(24).collect();
        rows.iter().map(name).collect()
    };
    let before = tui.until("t24 open, and listed", |rows| {
        let open = |row: &String| row.contains("▼ t24 ") && row.contains("1 d ");
        rows.iter().any(open) && rows.iter().any(|row| row.contains(" in24 "))
    });
    assert!(!before.iter().any(|row| row.contains(" t00 ")), "scrolled");
    net.proxy.set(CUT);
    let down = tui.shows(NO_CONNECTION);
    assert_eq!(
        side(&down)[2..26],
        side(&before)[2..26],
        "what was shown stays"
    );
    // One above the screen, one between its first row and the bar, one in the open folder.
    for new in ["a-new", "t20-new", "t24/a-in"] {
        std::fs::create_dir(net.folder.join(new)).unwrap();
    }
    let logins = net.logins();
    tui.press("\x1b[C\x1b[18~ ");
    net.proxy.set(UP);
    let rows = tui.until("listed again", |rows| {
        let there = |name: &str| rows.iter().any(|row| row.contains(name));
        there(" a-in ") && there(" t20-new ")
    });
    assert_eq!(side(&rows)[2], side(&before)[2], "the first row");
    assert!(!rows.iter().any(|row| row.contains(" ? ")), "unreadable");
    assert!(!rows.iter().any(|row| row.contains("no connection")));
    assert_eq!(net.logins(), logins + 1, "the link's master, none beside");
    // The bar is on the folder it was on: ← closes it, Enter lists it.
    tui.press("\x1b[D");
    tui.until("closed", |rows| {
        !rows.iter().any(|row| row.contains(" a-in "))
    });
    tui.press("\r");
    tui.shows("a-in");
    tui.shows("/on-box/t24");
    tui.quit();
}
