//! [`HeldChild`]: a child held between its fork and its exec, for the tests of the locks sopen
//! lets go by unlocking (`cache::Locked`).

use std::io::{self, Read as _, Write as _};
use std::sync::atomic::{AtomicBool, Ordering};

/// The byte that lets a held child go on to its exec.
const GO: u8 = b'g';

/// Whether a [`HeldChild`] of this process is alive.
static ALIVE: AtomicBool = AtomicBool::new(false);

/// A child forked from this process, held between its fork and its exec until this drops: it
/// holds a copy of every descriptor open here meanwhile (its standard streams aside: null), as a
/// child another thread is starting (ssh, git, ffmpeg) does for that moment. A test that makes
/// one runs alone in a child process ([`super::rerun_alone`]): the held child would hold every
/// other test's descriptors too. One at a time (asserted): a second one's child would hold a copy
/// of the first one's release pipe, so the first one would end only after the second one. When
/// this process dies without dropping it (an abort, a signal), the held child ends too, without
/// its exec: its release pipe has no other writer left
/// ([`a_held_child_ends_when_its_test_process_dies`]).
pub struct HeldChild {
    go: io::PipeWriter,
    pid: libc::pid_t,
    child: Option<std::thread::JoinHandle<io::Result<std::process::ExitStatus>>>,
}

impl HeldChild {
    /// Returns once the child is forked: it says so, with its process id, on one pipe, then
    /// waits for [`GO`] on another. Before that it closes its own copy of that pipe's write end,
    /// so the pipe ends when this process lets go of it — dropping this, or dying.
    pub fn fork() -> HeldChild {
        use std::os::fd::AsRawFd as _;
        use std::os::unix::process::CommandExt as _;
        assert!(
            !ALIVE.load(Ordering::SeqCst),
            "one held child at a time in a process"
        );
        let (mut forked, said) = io::pipe().unwrap();
        let (wait, go) = io::pipe().unwrap();
        let (said_fd, wait_fd, go_fd) = (said.as_raw_fd(), wait.as_raw_fd(), go.as_raw_fd());
        // A `pre_exec` start returns only once its child has exec'd: started on a thread.
        let child = std::thread::spawn(move || {
            let mut cmd = std::process::Command::new("true");
            cmd.stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            // SAFETY: only close, getpid, write and read run in the child, all async-signal-safe
            // as `pre_exec` requires (errno is read, never allocated); `said` and `wait` stay
            // open in the child, their ends kept by this thread until it ends, and `go` is the
            // child's own copy of this process's write end.
            unsafe {
                cmd.pre_exec(move || {
                    libc::close(go_fd);
                    let pid = libc::getpid().to_ne_bytes();
                    let said = [b'f', pid[0], pid[1], pid[2], pid[3]];
                    while libc::write(said_fd, said.as_ptr().cast(), said.len()) < 0 {
                        let e = io::Error::last_os_error();
                        if e.kind() != io::ErrorKind::Interrupted {
                            return Err(e);
                        }
                    }
                    // Only GO lets it go on: a signal, or another byte, does not.
                    loop {
                        let mut byte = 0u8;
                        match libc::read(wait_fd, (&mut byte as *mut u8).cast(), 1) {
                            1 if byte == GO => return Ok(()),
                            1 => {}
                            // Nobody can say GO any more: this process is gone.
                            0 => return Err(io::Error::from_raw_os_error(libc::EPIPE)),
                            _ => {
                                let e = io::Error::last_os_error();
                                if e.kind() != io::ErrorKind::Interrupted {
                                    return Err(e);
                                }
                            }
                        }
                    }
                });
            }
            let status = cmd.status();
            drop((said, wait));
            status
        });
        let mut said = [0u8; 5];
        forked.read_exact(&mut said).expect("the child is forked");
        ALIVE.store(true, Ordering::SeqCst);
        HeldChild {
            go,
            pid: libc::pid_t::from_ne_bytes([said[1], said[2], said[3], said[4]]),
            child: Some(child),
        }
    }

    /// The held child's process id.
    pub fn pid(&self) -> libc::pid_t {
        self.pid
    }
}

impl Drop for HeldChild {
    fn drop(&mut self) {
        let _ = self.go.write_all(&[GO]);
        if let Some(child) = self.child.take() {
            let _ = child.join();
        }
        ALIVE.store(false, Ordering::SeqCst);
    }
}

/// Set in the child [`a_held_child_ends_when_its_test_process_dies`] starts.
const DIES: &str = "SOPEN_TEST_HELD_CHILD_DIES";

/// A held child ends when the process that made it dies without unwinding (an abort, a signal, a
/// kill: its [`HeldChild`] never dropped), instead of waiting for ever for its release and holding
/// the test's output open — which would hang [`super::rerun_alone`]'s wait for it. The test
/// process here is a child of this test's, which makes a held child and ends at once
/// (`_exit`), keeping a copy of its output that only the held child then holds. Its output ends
/// once the held child has: waited for that (a watchdog of 30 s; past it the held child is killed
/// and this fails).
#[test]
fn a_held_child_ends_when_its_test_process_dies() {
    use std::io::BufRead as _;
    use std::os::fd::AsFd as _;
    const TEST: &str = "testutil::held::a_held_child_ends_when_its_test_process_dies";
    if std::env::var_os(DIES).is_some() {
        // A copy of the output at a descriptor of its own: the held child keeps it as it keeps
        // every other, whatever it does with its own standard streams.
        let output = io::stdout().as_fd().try_clone_to_owned().unwrap();
        let child = HeldChild::fork();
        println!("held {}", child.pid());
        io::stdout().flush().unwrap();
        std::mem::forget((output, child));
        // SAFETY: ends this process at once, as a crash would: nothing runs after it.
        unsafe { libc::_exit(0) };
    }
    let mut inner = std::process::Command::new(std::env::current_exe().unwrap())
        .args([TEST, "--exact", "--nocapture", "--test-threads=1"])
        .env(DIES, "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let output = inner.stdout.take().unwrap();
    let (lines, said) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in io::BufReader::new(output).lines() {
            let Ok(line) = line else { break };
            let _ = lines.send(Some(line));
        }
        let _ = lines.send(None);
    });
    inner.wait().unwrap();
    let mut held = None;
    let watchdog = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let ended = loop {
        let left = watchdog.saturating_duration_since(std::time::Instant::now());
        match said.recv_timeout(left) {
            Ok(Some(line)) => {
                // After libtest's `test … ... ` on the same line.
                if let Some((_, pid)) = line.rsplit_once("held ") {
                    held = pid.parse::<libc::pid_t>().ok();
                }
            }
            Ok(None) => break true,
            Err(_) => break false,
        }
    };
    if let (false, Some(pid)) = (ended, held) {
        // SAFETY: a signal to the held child this test made, by its id.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    let held = held.expect("the test process made a held child");
    assert!(
        ended,
        "the held child {held} outlived its test process by 30 s"
    );
}
