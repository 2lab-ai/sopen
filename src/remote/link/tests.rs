//! The link's triggers, tries and states in a [`World`] the tests write: its clock moves as they
//! say, and what is run is counted. The browser's tests give their lists a link in it too.

use super::*;
use crate::remote::{link_lost, unasked_refusal, LocalFs};

/// What ssh finds at the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Host {
    Answers,
    /// No way to it: a start fails.
    Gone,
    /// It wants a password.
    Asks,
    /// It is there and refuses one session more (sshd's MaxSessions).
    Full,
}

pub(crate) struct Told {
    pub ran: Duration,
    /// How long the machine has slept.
    pub slept: Duration,
    pub addresses: BTreeSet<IpAddr>,
    /// The master at the path, by its socket's inode, and whether its link is dead.
    pub master: Option<(u64, bool)>,
    pub reports: u64,
    pub host: Host,
    /// Another run's start, done before the next one here has the lock.
    pub raced: Option<(u64, bool)>,
    /// How long each look and each start takes.
    pub takes: Duration,
    /// What was run, and when it began; the seconds each look was given.
    pub runs: Vec<(u64, &'static str)>,
    pub limits: Vec<u64>,
    /// How many masters were told to let go of the path.
    pub stops: usize,
    /// Makes a session.
    pub session: Box<dyn Fn() -> Session + Send>,
}

impl Link {
    fn now(&self) -> (State, u64) {
        let now = self.0.lock();
        (now.state.clone(), now.generation)
    }

    fn session(&self) -> Option<Session> {
        self.news().2
    }
}

#[derive(Clone)]
pub(crate) struct Script(Arc<Mutex<Told>>);

impl Script {
    pub(crate) fn new() -> Script {
        Script(Arc::new(Mutex::new(Told {
            ran: Duration::from_secs(1000),
            slept: Duration::ZERO,
            addresses: BTreeSet::from([IpAddr::from([10, 0, 0, 1])]),
            master: Some((1, false)),
            reports: 7,
            host: Host::Answers,
            raced: None,
            takes: Duration::ZERO,
            runs: Vec::new(),
            limits: Vec::new(),
            stops: 0,
            session: Box::new(|| Box::new(LocalFs::new())),
        })))
    }

    pub(crate) fn told(&self) -> MutexGuard<'_, Told> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The link to the host goes silent: the master stays, its sessions answer nothing, and no
    /// new one connects.
    pub(crate) fn cut(&self) {
        let mut told = self.told();
        told.host = Host::Gone;
        told.master = told.master.map(|(ino, _)| (ino, true));
    }

    fn move_to(&self, last: u8) {
        self.told().addresses = BTreeSet::from([IpAddr::from([10, 0, 0, last])]);
    }

    /// What was run since the last call, each with the seconds from `from`.
    fn runs(&self, from: u64) -> Vec<(u64, &'static str)> {
        let runs = std::mem::take(&mut self.told().runs);
        runs.into_iter().map(|(at, run)| (at - from, run)).collect()
    }

    fn ran(&self, run: &'static str) -> MutexGuard<'_, Told> {
        let mut told = self.told();
        let at = told.ran.as_secs();
        told.runs.push((at, run));
        let takes = told.takes;
        told.ran += takes;
        told
    }
}

impl World for Script {
    fn clocks(&mut self) -> (Duration, Duration) {
        let told = self.told();
        (told.ran, told.ran + told.slept)
    }
    fn addresses(&mut self) -> BTreeSet<IpAddr> {
        self.told().addresses.clone()
    }
    fn socket(&mut self) -> Option<Socket> {
        self.told().master.map(|(ino, _)| (0, ino, 0, 0))
    }
    fn reports(&mut self) -> u64 {
        self.told().reports
    }
    fn look(&mut self, limit: Duration) -> Result<Session> {
        let mut told = self.ran("look");
        told.limits.push(limit.as_secs());
        match (told.master, told.host) {
            (Some((_, false)), Host::Full) => anyhow::bail!("Session open refused by peer"),
            (Some((_, false)), _) => Ok((told.session)()),
            _ => {
                // As the real one's failed request would be.
                told.reports += 1;
                Err(link_lost("no session in 5s"))
            }
        }
    }
    fn renew(&mut self, full: bool) -> Result<Renewed> {
        let mut told = self.ran("renew");
        if let Some(raced) = told.raced.take() {
            told.master = Some(raced);
            return Ok(Renewed::Another);
        }
        if full && told.master.is_some() {
            return Ok(Renewed::Another);
        }
        told.stops += usize::from(told.master.take().is_some());
        match told.host {
            Host::Gone => Err(link_lost("ssh: connect to host box port 22: no route")),
            Host::Asks => Err(unasked_refusal("box", "box: Permission denied (password).")),
            Host::Answers | Host::Full => {
                told.master = Some((told.ran.as_nanos() as u64 | 1 << 60, false));
                Ok(Renewed::Started)
            }
        }
    }
}

/// Turns as the thread makes them until the clock has run on for `secs`.
pub(crate) fn run(script: &Script, worker: &mut Worker<Script>, secs: u64) {
    let until = script.told().ran + Duration::from_secs(secs);
    while script.told().ran < until {
        let wait = worker.turn();
        assert!(wait <= TICK, "looks at the socket every 2 s");
        script.told().ran += wait.max(Duration::from_millis(1));
    }
}

fn made() -> (Script, Link, Worker<Script>) {
    let script = Script::new();
    let (link, worker) = Link::stepped(script.clone());
    (script, link, worker)
}

const DOWN: State = State::Down { trying: true };

/// 19 §2: while nothing happens nothing is run — no process, no session — for an hour, and the
/// link says nothing.
#[test]
fn nc_an_idle_hour_runs_nothing() {
    let (script, link, mut worker) = made();
    run(&script, &mut worker, 3600);
    assert_eq!(script.runs(0), []);
    assert_eq!(link.now(), (State::Up, 0));
    assert!(link.session().is_none());
}

/// 19 §2's four triggers, and what each leads to: a look over the lists' own master that works
/// changes nothing for them; over another one, or theirs lost, its session is theirs and the
/// generation goes up; and it is looked at once, not again at the next turn. The master that gave
/// a session before has 5 s for another, a new one what any session has.
#[test]
fn nc_each_trigger_looks_once() {
    type Happens = fn(&Script, &Link);
    let slept: Happens = |s, _| s.told().slept += SLEPT + TICK;
    /// What happens; what is run for it, the looks' limits, and the generation then.
    type Case = (
        &'static str,
        Happens,
        &'static [&'static str],
        &'static [u64],
        u64,
    );
    let cases: [Case; 9] = [
        ("moved", |s, _| s.move_to(2), &["look"], &[5], 0),
        ("slept", slept, &["look"], &[5], 0),
        ("dozed", |s, _| s.told().slept += SLEPT, &[], &[], 0),
        ("reported", |s, _| s.told().reports += 3, &["look"], &[5], 0),
        ("the lists' lost", |_, l| l.lost(), &["look"], &[5], 1),
        (
            "replaced",
            |s, _| s.told().master = Some((2, false)),
            &["look"],
            &[30],
            1,
        ),
        (
            "gone",
            |s, _| s.told().master = None,
            &["renew", "look"],
            &[30],
            1,
        ),
        (
            "silent, then reported",
            |s, _| {
                s.told().master = Some((1, true));
                s.told().reports += 1;
            },
            &["look", "renew", "look"],
            &[5, 30],
            1,
        ),
        ("a window in front", |_, l| l.kick(), &[], &[], 0),
    ];
    for (what, happens, runs, limits, generation) in cases {
        let (script, link, mut worker) = made();
        let woken = Arc::new(AtomicU64::new(0));
        let count = woken.clone();
        link.wake_with(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        run(&script, &mut worker, 10);
        happens(&script, &link);
        run(&script, &mut worker, 60);
        let ran: Vec<_> = script.runs(0).into_iter().map(|(_, run)| run).collect();
        assert_eq!(ran, runs, "{what}");
        assert_eq!(script.told().limits, limits, "{what}");
        assert_eq!(link.now(), (State::Up, generation), "{what}");
        assert_eq!(link.session().is_some(), generation > 0, "{what}");
        assert!(link.session().is_none(), "{what}: once");
        // A look that raised nothing gives a pass too: a viewer's stream may have lost its own
        // session, and the host is known to be there since (NET-view).
        let looks = u64::from(!runs.is_empty());
        assert_eq!(woken.load(Ordering::SeqCst) > 0, looks > 0, "{what}");
        assert_eq!(link.watch().seen(), (generation, looks), "{what}");
        assert!(!link.watch().away(), "{what}");
    }
}

/// 19 §2's times: at once, then after 1, 2, 4, 8 and every 15 s, each from the end of the one
/// before; after five minutes every 60 s; after an hour none by itself, and the link says so.
#[test]
fn nc_the_tries_times() {
    let (script, link, mut worker) = made();
    script.cut();
    script.told().master = None;
    let from = script.told().ran.as_secs();
    worker.turn();
    assert_eq!(link.now(), (DOWN, 0));
    run(&script, &mut worker, 3 * 3600);
    let at: Vec<u64> = script.runs(from).into_iter().map(|(at, _)| at).collect();
    assert_eq!(at[..8], [0, 1, 3, 7, 15, 30, 45, 60]);
    let gaps: Vec<u64> = at.windows(2).map(|w| w[1] - w[0]).collect();
    let later = at.iter().position(|at| *at >= 300).unwrap();
    assert!(gaps[5..later].iter().all(|gap| *gap == 15), "{gaps:?}");
    assert!(gaps[later..].iter().all(|gap| *gap == 60), "{gaps:?}");
    assert!((3600..3660).contains(at.last().unwrap()), "{at:?}");
    assert_eq!(link.now(), (State::Down { trying: false }, 0));
    // Each from the end of the one before.
    let (script, _link, mut worker) = made();
    script.cut();
    (script.told().master, script.told().takes) = (None, Duration::from_secs(10));
    let from = script.told().ran.as_secs();
    run(&script, &mut worker, 60);
    let at: Vec<u64> = script.runs(from).into_iter().map(|(at, _)| at).collect();
    assert_eq!(at, [0, 11, 23, 37, 55]);
}

/// 19 §2: a change of address, a wake, and somebody there try at once, the count from the start,
/// also when no try was coming; and once the host answers the lists have a session and one
/// generation more.
#[test]
fn nc_what_happens_while_down_tries_at_once() {
    type Happens = fn(&Script, &Link);
    let cases: [(&str, Happens); 3] = [
        ("moved", |s, _| s.move_to(2)),
        ("slept", |s, _| s.told().slept += Duration::from_secs(600)),
        ("somebody there", |_, l| l.kick()),
    ];
    for (what, happens) in cases {
        for down in [200, 2 * 3600] {
            let (script, link, mut worker) = made();
            script.cut();
            script.told().master = None;
            run(&script, &mut worker, down);
            script.runs(0);
            happens(&script, &link);
            let from = script.told().ran.as_secs();
            run(&script, &mut worker, 14);
            let at: Vec<u64> = script.runs(from).into_iter().map(|(at, _)| at).collect();
            assert_eq!(at, [0, 1, 3, 7], "{what} after {down}");
            script.told().host = Host::Answers;
            run(&script, &mut worker, 5);
            assert_eq!(link.now(), (State::Up, 1), "{what}");
            assert!(link.session().is_some(), "{what}");
        }
    }
}

/// 19 §2: where ssh would have asked no more tries are made by themselves, nor for a key, but on
/// another network or a wake; ssh's words are the row's. The master the person starts elsewhere
/// is seen, and looked through.
#[test]
fn nc_a_host_that_asks_needs_the_person() {
    let (script, link, mut worker) = made();
    script.told().host = Host::Asks;
    script.told().master = None;
    run(&script, &mut worker, 3600);
    assert_eq!(script.runs(0).len(), 1, "one start");
    let State::NeedsLogin(row) = link.now().0 else {
        panic!("{:?}", link.now());
    };
    let todo = "box: ssh cannot ask here — open it with sopen in another shell first";
    assert!(row.starts_with(todo), "{row}");
    link.kick();
    run(&script, &mut worker, 60);
    assert_eq!(script.runs(0), [], "a key asks nothing");
    script.move_to(2);
    run(&script, &mut worker, 60);
    assert_eq!(script.runs(0).len(), 1, "another network");
    script.told().master = Some((9, false));
    run(&script, &mut worker, 10);
    let ran: Vec<_> = script.runs(0).into_iter().map(|(_, run)| run).collect();
    assert_eq!((ran, link.now()), (vec!["look"], (State::Up, 1)));
}

/// What a request on the dead link says while it is down starts no look and moves no try, and
/// what it said by then starts none once the link is up again.
#[test]
fn nc_reports_while_down_say_nothing_new() {
    let tried = |reports: u64| {
        let (script, _link, mut worker) = made();
        script.cut();
        script.told().master = None;
        let from = script.told().ran.as_secs();
        for _ in 0..30 {
            script.told().reports += reports;
            run(&script, &mut worker, 2);
        }
        script.told().host = Host::Answers;
        run(&script, &mut worker, 60);
        script.runs(from)
    };
    assert_eq!(tried(5), tried(0));
}

/// 19 §2: a master another run put at the path meanwhile is looked through, none started over it;
/// one that gives no session either is replaced in the same try.
#[test]
fn nc_another_runs_master_is_looked_through() {
    for (dead, runs) in [
        (false, &["renew", "look"][..]),
        (true, &["renew", "look", "renew", "look"]),
    ] {
        let (script, link, mut worker) = made();
        (script.told().master, script.told().raced) = (None, Some((5, dead)));
        worker.turn();
        let ran: Vec<_> = script.runs(0).into_iter().map(|(_, run)| run).collect();
        assert_eq!((ran.as_slice(), link.now()), (runs, (State::Up, 1)));
    }
}

/// A server that refuses one session more answered: the link is up, its master left alone.
#[test]
fn nc_a_refused_session_is_an_answer() {
    let (script, link, mut worker) = made();
    script.told().host = Host::Full;
    script.told().reports += 1;
    run(&script, &mut worker, 60);
    let ran: Vec<_> = script.runs(0).into_iter().map(|(_, run)| run).collect();
    assert_eq!((ran, link.now()), (vec!["look"], (State::Up, 0)));
}

/// More sopens than the server lets sessions on one connection: another run's new master that
/// refuses this one's answered, so it is never told to let go — that run would do the same to the
/// next, without end. It is asked again at the tries' times, and has the lists once it has room;
/// one that stops answering is replaced like any other.
#[test]
fn nc_another_runs_full_master_is_left_alone() {
    let (script, link, mut worker) = made();
    (script.told().host, script.told().master) = (Host::Full, Some((5, false)));
    run(&script, &mut worker, 120);
    let stops = script.told().stops;
    assert_eq!((stops, link.now()), (0, (DOWN, 0)), "told to let go");
    script.told().host = Host::Answers;
    run(&script, &mut worker, 16);
    let told = script.told();
    assert_eq!((told.stops, told.master), (0, Some((5, false))));
    drop(told);
    assert_eq!(link.now(), (State::Up, 1), "room again");

    let (script, link, mut worker) = made();
    (script.told().host, script.told().master) = (Host::Full, Some((5, false)));
    run(&script, &mut worker, 60);
    (script.told().host, script.told().master) = (Host::Answers, Some((5, true)));
    run(&script, &mut worker, 16);
    let stops = script.told().stops;
    assert_eq!((stops, link.now()), (1, (State::Up, 1)), "silent since");
}

/// The addresses a change of network is told by: none of the loopback's, none link-local.
#[test]
fn nc_this_machines_addresses() {
    let found = addresses();
    assert!(!found.iter().any(IpAddr::is_loopback), "{found:?}");
    assert_eq!(found, addresses(), "the same, asked twice");
}
