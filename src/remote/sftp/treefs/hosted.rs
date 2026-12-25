//! A host for the tests of a lost link (19 §3): sessions to this machine's own `sftp-server`,
//! each through a [`Proxy`] of its own, which the test cuts, silences or refuses.

use super::*;
use crate::remote::sftp::Proxy;
use anyhow::{anyhow, bail};
use std::sync::atomic::Ordering;
use std::sync::Condvar;

#[derive(Clone, Default)]
pub(crate) struct Hosted(Arc<(Mutex<Sessions>, Condvar)>);

#[derive(Default)]
struct Sessions {
    /// The start folder, where the account's home is asked for.
    home: String,
    made: Vec<Proxy>,
    /// Connections asked for, those refused too.
    asked: usize,
    /// No session is made, for this reason.
    refused: Option<&'static str>,
    /// A connection asked for waits until this is let go.
    gated: bool,
    /// Requests of this packet type are never answered, but the first few: a folder that hangs.
    mute: Option<(u8, usize)>,
}

/// The proxy's replies held for good, or as they come.
fn hold(proxy: &Proxy, held: bool) {
    proxy.hold.store(held, Ordering::Relaxed);
}

impl Hosted {
    pub(crate) fn new(home: &str) -> Hosted {
        let host = Hosted::default();
        host.told().home = home.to_string();
        host
    }

    fn told(&self) -> std::sync::MutexGuard<'_, Sessions> {
        self.0 .0.lock().unwrap()
    }

    /// Whether this machine has a server to stand for the host.
    pub(crate) fn there(&self) -> bool {
        SftpRemote::local_server().is_some()
    }

    pub(crate) fn connect(&self) -> anyhow::Result<SftpRemote> {
        let mut told = self.told();
        told.asked += 1;
        self.0 .1.notify_all();
        while told.gated {
            told = self.0 .1.wait(told).unwrap();
        }
        if let Some(why) = told.refused {
            bail!("{why}");
        }
        let proxy = Proxy::default();
        proxy.rules.lock().unwrap().mute = told.mute;
        told.made.push(proxy.clone());
        let home = told.home.clone();
        drop(told);
        SftpRemote::local_server_run(Some(proxy), &["-d", &home], None)
            .ok_or_else(|| anyhow!("no sftp-server"))
    }

    /// The tree's worker over a session of this host, renewed by others.
    pub(crate) fn tree(&self) -> anyhow::Result<Box<dyn TreeFs>> {
        self.tree_with(Timing::default())
    }

    pub(super) fn tree_with(&self, timing: Timing) -> anyhow::Result<Box<dyn TreeFs>> {
        let again = self.clone();
        let conn = Box::new(self.connect()?);
        Ok(conn.into_tree_full(timing, Some(Box::new(move || again.connect()))))
    }

    /// Every session there is ends, and no other is made.
    pub(crate) fn cut(&self) {
        self.refuse(Some("cannot start sftp on box: Connection closed"));
        self.end_sessions();
    }

    /// Every session there is ends; another can be made.
    pub(crate) fn end_sessions(&self) {
        self.told().made.iter().for_each(|p| p.cut.notify_one());
    }

    /// The sessions there are answer nothing more, their connections kept.
    pub(crate) fn silence(&self) {
        self.told().made.iter().for_each(|p| hold(p, true));
    }

    pub(crate) fn refuse(&self, why: Option<&'static str>) {
        self.told().refused = why;
    }

    /// Connections asked for wait, or go on.
    pub(crate) fn gate(&self, gated: bool) {
        self.told().gated = gated;
        self.0 .1.notify_all();
    }

    /// Requests of `kind` are not answered from now on, on any session (`None`: all are).
    pub(crate) fn mute(&self, kind: Option<u8>) {
        self.mute_after(kind, 0);
    }

    /// [`Hosted::mute`], but that the first `passing` on each session are.
    pub(crate) fn mute_after(&self, kind: Option<u8>, passing: usize) {
        let mute = kind.map(|kind| (kind, passing));
        let mut told = self.told();
        told.mute = mute;
        (told.made.iter()).for_each(|p| p.rules.lock().unwrap().mute = mute);
    }

    /// Requests of `kind` the newest session was sent.
    pub(crate) fn sent(&self, kind: u8) -> usize {
        let told = self.told();
        let wire = told.made.last().unwrap().wire.lock().unwrap();
        wire.iter().filter(|w| !w.reply && w.kind == kind).count()
    }

    /// Connections asked for so far.
    pub(crate) fn asked(&self) -> usize {
        self.told().asked
    }

    /// Sessions open now.
    pub(crate) fn live(&self) -> usize {
        let ended = |p: &&Proxy| !p.ended.load(Ordering::Relaxed);
        self.told().made.iter().filter(ended).count()
    }
}
