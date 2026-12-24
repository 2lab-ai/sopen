//! The link to a browser's host, and its way back by itself (`.prd/19-reconnect.md` §2).
//!
//! A [`Link`] has a thread of its own as long as its browser lives; the browser asks it on each
//! pass, and a hidden window, which runs none, catches up at its next. Every [`TICK`] the thread
//! looks at what this machine can say without the network — the master's control socket, the
//! machine's addresses, whether it slept, whether a request ended without an answer ([`report`])
//! — and only when one of them says so at the host: a new session over the master that is there.
//! Where that fails the link is `Down`, and a new master takes the old one's place, again and
//! again at growing waits. Nothing here asks for a password or a key: that is `NeedsLogin`, and
//! the person's to mend.

use super::sftp::{
    needs_login, quiet, renew, running, ssh_config_within, SshConfig, LINK_LIMIT, LOCAL_LIMIT,
};
use super::{RemoteFs, SftpRemote};
use crate::target::RemoteSpec;
use anyhow::Result;
use std::collections::BTreeSet;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(crate) use super::sftp::Renewed;

/// How often the thread looks at this machine's side of the link.
const TICK: Duration = Duration::from_secs(2);
/// The wall clock this far ahead of the one that stands still in sleep: the machine slept.
const SLEPT: Duration = Duration::from_secs(10);
/// How long a new session over the master that gave one before may take until the link counts as
/// lost.
const LOOK_LIMIT: Duration = Duration::from_secs(5);
/// …and over a master not looked through before, which had an answer from the host to start: what
/// any session has. A slow host, or a machine under load, would have two browsers on one path
/// take each other's new masters for dead, one after another.
const NEW_LIMIT: Duration = super::sftp::META_TIMEOUT;

/// Requests of this process that ended without the server's answer.
static REPORTS: AtomicU64 = AtomicU64::new(0);

/// A request ended without the server's answer (19 §4), whoever sent it: a process shows one
/// host's files at a time, so it is the link's.
pub(crate) fn report() {
    REPORTS.fetch_add(1, Ordering::Relaxed);
}

/// How many requests ended without the server's answer so far.
pub(crate) fn reports() -> u64 {
    REPORTS.load(Ordering::Relaxed)
}

/// A connection to the host, for the lists.
pub(crate) type Session = Box<dyn RemoteFs + Send>;

/// Which control socket is at the path: its device, inode and change time.
pub(crate) type Socket = (u64, u64, i64, i64);

/// The link, as the browser sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    Up,
    /// The host does not answer; `trying`: it is tried again without anybody's doing.
    Down {
        trying: bool,
    },
    /// ssh would have asked, or refuses the host's key: its words for the status row.
    NeedsLogin(String),
}

/// What the link sees and does: this machine's clocks and addresses, the master's socket, ssh.
/// The tests give one of their own, so a sleep and a change of network are said, not waited for.
pub(crate) trait World: Send {
    /// A clock that stands still while the machine sleeps, and the wall clock.
    fn clocks(&mut self) -> (Duration, Duration);
    /// The addresses this machine has.
    fn addresses(&mut self) -> BTreeSet<IpAddr>;
    /// The control socket at the host's path.
    fn socket(&mut self) -> Option<Socket>;
    /// The requests that ended without an answer so far ([`reports`]).
    fn reports(&mut self) -> u64;
    /// A new session over the master that is there, and over nothing else, within `limit`.
    fn look(&mut self, limit: Duration) -> Result<Session>;
    /// A new master in place of the one last looked through, unless another took its place — or
    /// that one is `full`: it answered, if only to refuse one session more, and stays.
    fn renew(&mut self, full: bool) -> Result<Renewed>;
}

/// What the browser and the thread tell each other. The lock is held for a look or a store only.
#[derive(Default)]
struct Shared {
    now: Mutex<Now>,
    told: Condvar,
}

struct Now {
    state: State,
    /// Raised each time the host is reached over another master, or again after a loss.
    generation: u64,
    /// How many looks found the host there.
    looks: u64,
    /// The session that raised it, until the browser takes it for its lists.
    session: Option<Session>,
    /// Try now ([`Link::kick`]); the lists' own session was lost ([`Link::lost`]).
    kicked: bool,
    lost: bool,
    closed: bool,
    wake: Option<crate::stream::Waker>,
}

impl Default for Now {
    fn default() -> Self {
        Now {
            state: State::Up,
            generation: 0,
            looks: 0,
            session: None,
            kicked: false,
            lost: false,
            closed: false,
            wake: None,
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for `limit`, or until the browser says something; `true` once it is gone.
    fn wait(&self, limit: Duration) -> bool {
        let idle = |now: &mut Now| !now.closed && !now.kicked && !now.lost;
        let now = (self.told)
            .wait_timeout_while(self.lock(), limit, idle)
            .unwrap_or_else(PoisonError::into_inner);
        now.0.closed
    }

    /// The browser's window gets a pass.
    fn wake(&self) {
        let wake = self.lock().wake.clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}

/// A browser's link to its host ([the module](self)); its thread ends when this goes.
pub(crate) struct Link(Arc<Shared>);

impl Drop for Link {
    fn drop(&mut self) {
        self.0.lock().closed = true;
        self.0.told.notify_all();
    }
}

impl Link {
    /// The link to `spec`'s host over the master of `state_dir` ([`SftpRemote::connect`]'s): up
    /// now, as the browser has a session. From here on no ssh of this process asks by itself.
    pub(crate) fn start(spec: RemoteSpec, state_dir: PathBuf) -> Link {
        quiet();
        let shared = Arc::<Shared>::default();
        let theirs = shared.clone();
        let spawned = (std::thread::Builder::new().name("sopen-link".into())).spawn(move || {
            // The control path is ssh's to say (`ssh -G`): here, not on the window's thread.
            let mut ssh = Ssh::new(spec, state_dir);
            if let Err(e) = ssh.read_again() {
                crate::debug!("the link: {e:#}");
            }
            let mut worker = Worker::new(ssh, theirs);
            loop {
                let wait = worker.turn();
                if worker.shared.wait(wait) {
                    return;
                }
            }
        });
        if let Err(e) = spawned {
            crate::debug!("the link's thread: {e}");
        }
        Link(shared)
    }

    /// Tests: a link in `world`, whose turns the test runs itself.
    #[cfg(test)]
    pub(crate) fn stepped<W: World>(world: W) -> (Link, Worker<W>) {
        let shared = Arc::<Shared>::default();
        (Link(shared.clone()), Worker::new(world, shared))
    }

    /// The link now, its generation, and — once — the session that raised it, the lists' from now
    /// on.
    pub(crate) fn news(&self) -> (State, u64, Option<Session>) {
        let mut now = self.0.lock();
        (now.state.clone(), now.generation, now.session.take())
    }

    /// Somebody is there — a key that needs the host, the window in front: a link that is down is
    /// tried now, its waits from the start.
    pub(crate) fn kick(&self) {
        self.0.lock().kicked = true;
        self.0.told.notify_all();
    }

    /// The lists' own session gave no answer: they need another, whatever a look says.
    pub(crate) fn lost(&self) {
        self.0.lock().lost = true;
        self.0.told.notify_all();
    }

    /// What gives the browser's window a pass from now on.
    pub(crate) fn wake_with(&self, wake: crate::stream::Waker) {
        self.0.lock().wake = Some(wake);
    }

    /// What the streams of the host's files ask of the link.
    pub(crate) fn watch(&self) -> Watch {
        Watch(self.0.clone())
    }
}

/// The link as a stream of a file on its host sees it (19 §3), from any thread; each look at it
/// takes its lock for a moment.
#[derive(Clone)]
pub struct Watch(Arc<Shared>);

impl Watch {
    /// The generation, and how many looks found the host there.
    pub(crate) fn seen(&self) -> (u64, u64) {
        let now = self.0.lock();
        (now.generation, now.looks)
    }

    /// The host does not answer, or wants the person: the link tries it, nobody else by itself.
    pub(crate) fn away(&self) -> bool {
        self.0.lock().state != State::Up
    }
}

/// The link's thread: one [`Worker::turn`] at a time.
pub(crate) struct Worker<W> {
    world: W,
    shared: Arc<Shared>,
    /// The control socket last looked through: the lists' master's, while the link is up.
    over: Option<Socket>,
    /// That master answered the last look, if only to refuse one session more (`MaxSessions`): it
    /// is nobody's to stop.
    full: bool,
    addresses: BTreeSet<IpAddr>,
    reports: u64,
    /// The clocks at the last turn.
    clocks: (Duration, Duration),
    /// When the tries running now were begun, how many there were, and when the next is due.
    began: Duration,
    tries: usize,
    next: Option<Duration>,
}

impl<W: World> Worker<W> {
    fn new(mut world: W, shared: Arc<Shared>) -> Self {
        Worker {
            over: world.socket(),
            full: false,
            addresses: world.addresses(),
            reports: world.reports(),
            clocks: world.clocks(),
            began: Duration::ZERO,
            tries: 0,
            next: None,
            shared,
            world,
        }
    }

    /// One look at this machine's side of the link, and what follows from it; how long until the
    /// next one.
    pub(crate) fn turn(&mut self) -> Duration {
        let (ran, wall) = self.world.clocks();
        let slept = wall.saturating_sub(self.clocks.1) > ran.saturating_sub(self.clocks.0) + SLEPT;
        self.clocks = (ran, wall);
        let addresses = self.world.addresses();
        let moved = std::mem::replace(&mut self.addresses, addresses) != self.addresses;
        let socket = self.world.socket();
        let another = socket != self.over;
        let (state, kicked, lost) = {
            let mut now = self.shared.lock();
            let told = (
                std::mem::take(&mut now.kicked),
                std::mem::take(&mut now.lost),
            );
            (now.state.clone(), told.0, told.1)
        };
        if state == State::Up {
            let reported = self.world.reports() != self.reports;
            if !(another || moved || slept || reported || lost) || self.look(another || lost) {
                return TICK;
            }
            self.begin(ran);
            self.say(State::Down { trying: true });
        } else {
            // One that somebody made meanwhile — by hand, where the link needs that.
            if another && socket.is_some() && self.look(true) {
                return TICK;
            }
            let person = kicked && !matches!(state, State::NeedsLogin(_));
            if moved || slept || person {
                self.begin(ran);
            }
        }
        if self.next.is_some_and(|at| at <= ran) {
            self.again();
        }
        let ran = self.world.clocks().0;
        (self.next).map_or(TICK, |at| at.saturating_sub(ran).min(TICK))
    }

    /// Tries from now on, the first at once.
    fn begin(&mut self, now: Duration) {
        (self.began, self.tries, self.next) = (now, 0, Some(now));
    }

    /// A new session over the master at the path, if there is one: the link is up, and `raise`
    /// — over another master than the lists', or theirs lost — it is the lists' from now on.
    fn look(&mut self, raise: bool) -> bool {
        let before = std::mem::replace(&mut self.over, self.world.socket());
        let limit = match self.over {
            None => return false,
            same if same == before => LOOK_LIMIT,
            _ => NEW_LIMIT,
        };
        let looked = self.world.look(limit);
        self.reports = self.world.reports();
        let refused = |e: &anyhow::Error| crate::stream::session_refused(&format!("{e:#}"));
        self.full = looked.as_ref().err().is_some_and(refused);
        match looked {
            Ok(session) => {
                self.next = None;
                self.up(session, raise);
                true
            }
            // It is there, and so is the lists' own session.
            Err(_) if self.full && !raise => true,
            Err(e) => {
                crate::debug!("the link: {e:#}");
                false
            }
        }
    }

    fn up(&mut self, session: Session, raise: bool) {
        let mut now = self.shared.lock();
        let raise = raise || now.state != State::Up;
        now.state = State::Up;
        now.looks += 1;
        let spare = match raise {
            true => {
                now.generation += 1;
                now.session.replace(session)
            }
            false => Some(session),
        };
        drop(now);
        // Closing one waits for the server: not under the lock.
        drop(spare);
        // One that raised nothing too: a viewer's stream may have lost its own session, which is
        // what the look was for.
        self.shared.wake();
    }

    /// A new master and a session over it — over the one another start put there meanwhile, where
    /// there is one, and past that too when it gives none, unless it is full; else the next try's
    /// time.
    fn again(&mut self) {
        let mut refused = None;
        for _ in 0..2 {
            match self.world.renew(self.full) {
                Ok(_) if self.look(true) => return,
                Ok(Renewed::Another) if !self.full => {}
                Ok(_) => break,
                Err(e) => {
                    crate::debug!("the link: {e:#}");
                    refused = needs_login(&e);
                    break;
                }
            }
        }
        let now = self.world.clocks().0;
        let wait = wait_after(self.tries, now.saturating_sub(self.began));
        self.tries += 1;
        self.next = wait.filter(|_| refused.is_none()).map(|wait| now + wait);
        self.say(match refused {
            Some(row) => State::NeedsLogin(row),
            None => State::Down {
                trying: self.next.is_some(),
            },
        });
    }

    /// The link is not up; a session nobody took meanwhile went with it.
    fn say(&self, state: State) {
        let mut now = self.shared.lock();
        let was = std::mem::replace(&mut now.state, state.clone());
        let gone = now.session.take();
        drop(now);
        drop(gone);
        if was != state {
            self.shared.wake();
        }
    }
}

/// The wait after the try numbered `tries` (from 0), `spent` after the first: 1, 2, 4, 8 and then
/// every 15 s, after five minutes every 60 s, after an hour none.
fn wait_after(tries: usize, spent: Duration) -> Option<Duration> {
    let secs = match spent.as_secs() {
        3600.. => return None,
        300.. => 60,
        _ => [1, 2, 4, 8].get(tries).copied().unwrap_or(15),
    };
    Some(Duration::from_secs(secs))
}

/// The [`World`] as it is.
struct Ssh {
    spec: RemoteSpec,
    state_dir: PathBuf,
    /// `None`: ssh has not said it yet. It is asked again by a look or a try only, at their times
    /// — never by an idle link.
    config: Option<SshConfig>,
    /// The master last looked through, by its pid.
    looked: Option<u32>,
    began: Instant,
}

impl Ssh {
    fn new(spec: RemoteSpec, state_dir: PathBuf) -> Ssh {
        Ssh {
            config: None,
            spec,
            state_dir,
            looked: None,
            began: Instant::now(),
        }
    }

    /// The host's config read again: another network may give it another way, and the control path
    /// (`%C`) another name. Where ssh does not say, the one before.
    fn read_again(&mut self) -> Result<SshConfig> {
        // The first time as long as the first connect's own: an idle link does not ask again.
        let limit = self.config.as_ref().map_or(LOCAL_LIMIT, |_| LINK_LIMIT);
        match ssh_config_within(&self.spec.destination(), &self.state_dir, limit) {
            Ok(config) => self.config = Some(config),
            Err(e) if self.config.is_none() => return Err(e),
            Err(_) => {}
        }
        Ok(self.config.clone().expect("read now or before"))
    }
}

impl World for Ssh {
    /// `Instant` is `CLOCK_UPTIME_RAW` on macOS and `CLOCK_MONOTONIC` on Linux, which stand still
    /// while the machine sleeps; std does not promise it.
    fn clocks(&mut self) -> (Duration, Duration) {
        let wall = SystemTime::now().duration_since(UNIX_EPOCH);
        (self.began.elapsed(), wall.unwrap_or_default())
    }

    fn addresses(&mut self) -> BTreeSet<IpAddr> {
        addresses()
    }

    fn socket(&mut self) -> Option<Socket> {
        use std::os::unix::fs::MetadataExt as _;
        let m = std::fs::symlink_metadata(&self.config.as_ref()?.control_path).ok()?;
        Some((m.dev(), m.ino(), m.ctime(), m.ctime_nsec()))
    }

    fn reports(&mut self) -> u64 {
        reports()
    }

    fn look(&mut self, limit: Duration) -> Result<Session> {
        let config = self.read_again()?;
        let dest = self.spec.destination();
        self.looked = running("ssh".as_ref(), &dest, &config, LINK_LIMIT);
        let session = SftpRemote::over_master("ssh".as_ref(), &self.spec, &config, limit)?;
        Ok(Box::new(session))
    }

    fn renew(&mut self, full: bool) -> Result<Renewed> {
        let config = self.read_again()?;
        let seen = self.looked.filter(|_| !full);
        renew(&self.spec.destination(), &config, seen)
    }
}

/// The addresses of this machine's interfaces that are up, without the loopback ones and the
/// link-local ones, which come and go by themselves.
fn addresses() -> BTreeSet<IpAddr> {
    let mut found = BTreeSet::new();
    let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs writes a list it owns into `first`, read below and freed once.
    if unsafe { libc::getifaddrs(&mut first) } != 0 {
        return found;
    }
    let mut at = first;
    while !at.is_null() {
        // SAFETY: a node of the list, not freed yet.
        let node = unsafe { &*at };
        at = node.ifa_next;
        let up = node.ifa_flags as libc::c_int & (libc::IFF_UP | libc::IFF_LOOPBACK);
        if up != libc::IFF_UP || node.ifa_addr.is_null() {
            continue;
        }
        // SAFETY: the address is a `sockaddr` of the family it names, and read as that one's.
        let ip = unsafe {
            match (*node.ifa_addr).sa_family as libc::c_int {
                libc::AF_INET => {
                    let v4 = &*(node.ifa_addr as *const libc::sockaddr_in);
                    IpAddr::from(v4.sin_addr.s_addr.to_ne_bytes())
                }
                libc::AF_INET6 => {
                    let v6 = &*(node.ifa_addr as *const libc::sockaddr_in6);
                    IpAddr::from(v6.sin6_addr.s6_addr)
                }
                _ => continue,
            }
        };
        let local = match ip {
            IpAddr::V4(ip) => ip.is_link_local(),
            IpAddr::V6(ip) => ip.is_unicast_link_local(),
        };
        if !local {
            found.insert(ip);
        }
    }
    // SAFETY: the list getifaddrs gave, freed once.
    unsafe { libc::freeifaddrs(first) };
    found
}

#[cfg(test)]
pub(crate) mod tests;
