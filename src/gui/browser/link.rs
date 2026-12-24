//! The browser's side of its host's link (`.prd/19-reconnect.md` §3): what it says while the host
//! does not answer, and the lists, the preview, the viewer and the git panel that come back by
//! themselves once it does. The link itself is
//! [`crate::remote::link`]'s, on a thread of its own; here it is asked on each pass, so a hidden
//! window, which runs none, catches up at its next.

use super::*;
use crate::remote::link::{Link, Session, State};

/// The link, and what the last pass found of it.
pub(super) struct HostLink {
    link: Link,
    state: State,
    generation: u64,
    /// The window was in front.
    front: Option<bool>,
    /// When a key in a viewer last had the link tried.
    kicked: Option<std::time::Instant>,
}

impl HostLink {
    pub(super) fn new(link: Link) -> HostLink {
        HostLink {
            link,
            state: State::Up,
            generation: 0,
            front: None,
            kicked: None,
        }
    }
}

/// The link a browser started as `start` keeps. A test build keeps none but a test's own
/// ([`Browser::set_link`]): the hosts there are names, their files this machine's.
pub(super) fn of(start: &Start) -> Option<HostLink> {
    let spec = linked(
        start.label.as_deref(),
        crate::origin::from_origin().is_some(),
    )?;
    if cfg!(test) {
        return None;
    }
    Some(HostLink::new(Link::start(spec, start.state_dir.clone())))
}

/// The host whose link is kept: none for this machine's files, nor for a `--from-origin` run,
/// where the session's end is final (16 §6).
pub(super) fn linked(label: Option<&str>, from_origin: bool) -> Option<crate::target::RemoteSpec> {
    host_spec(label.filter(|_| !from_origin)?).ok()
}

impl Browser {
    /// Tests: the lists' host has this link.
    #[cfg(test)]
    pub(super) fn set_link(&mut self, link: Link) {
        self.link = Some(HostLink::new(link));
    }

    /// The link as it is now, each pass before anything lists: lost, a listing under way is given
    /// up; back, or over another master, the lists have its new session and both are read again,
    /// and so are the preview, the viewer's stream and the git panel, each as [`preview::Host`],
    /// [`crate::stream::Source::follow`] and [`Browser::git_back`] say. A hidden window, which saw
    /// none of it, has the state and the generation of now.
    pub(super) fn link_pass(&mut self, ctx: &egui::Context) {
        let Some(side) = self.link.as_mut() else {
            return;
        };
        let waker = ctx.clone();
        (side.link).wake_with(Arc::new(move || waker.request_repaint()));
        let front = ctx.input(|i| i.viewport().focused);
        if (side.front, front) == (Some(false), Some(true)) {
            side.link.kick();
        }
        side.front = front.or(side.front);
        // A key in a viewer is its stream's retry (06 §5), which is the link's while it is down.
        let used = ctx.input(|i| i.events.iter().any(crate::gui::user_input));
        let due = (side.kicked).is_none_or(|at| at.elapsed() >= crate::stream::RETRY_EVERY);
        let down = matches!(side.state, State::Down { .. });
        if self.viewer.is_some() && used && due && down {
            side.kicked = Some(std::time::Instant::now());
            side.link.kick();
        }
        let (state, generation, session) = side.link.news();
        let fell = side.state == State::Up && state != State::Up;
        let back = state == State::Up && generation != side.generation;
        if back {
            side.generation = generation;
        }
        side.state = state;
        let watch = side.link.watch();
        if fell {
            self.lists_down();
        }
        if back {
            self.lists_back(ctx, session);
            self.git_back(ctx);
        }
        self.preview.follow(&watch, self.host_away(), back);
        if let Some(viewer) = self.viewer.as_mut() {
            viewer.embedded.window.follow(&watch);
        }
    }

    /// The host does not answer now, or needs the person: nothing of the window's asks it by
    /// itself.
    pub(super) fn host_away(&self) -> bool {
        (self.link.as_ref()).is_some_and(|side| side.state != State::Up)
    }

    /// The host does not answer: a listing under way is given up — what it still brings is read by
    /// nobody, and the keys are free — and the lists have no session, so that what lists next is
    /// told so at once. The old one stays its worker's until its request ends.
    fn lists_down(&mut self) {
        self.given_overtaken();
        self.listing.clear();
        self.lists_over(Box::new(crate::remote::Lost("no connection".into())));
    }

    /// The host answers again: the lists go over `session`, and each side reads its folder again,
    /// the bar, the selection and the first row kept by name — or the folder a key asked for
    /// that is still on its way.
    fn lists_back(&mut self, ctx: &egui::Context, session: Option<Session>) {
        if let Some(session) = session {
            self.lists_over(session);
        }
        let asked = [0, 1].map(|i| {
            let l = (self.listing.iter()).find(|l| l.panel.is_none_or(|panel| panel == i))?;
            Some((l.dir.clone(), l.select.clone(), l.keep))
        });
        for (i, asked) in asked.into_iter().enumerate() {
            let panel = &self.panels[i];
            let top = panel.top(self.visible);
            let shown = || {
                let bar = panel.current().map(|e| e.name.clone());
                (panel.dir.clone(), bar, Some(panel.highlight))
            };
            let (dir, select, keep) = asked.unwrap_or_else(shown);
            let top = top.filter(|_| dir == panel.dir);
            self.relist(Some(i), dir, select, keep, By::Link, Some(ctx));
            if let Some(listing) = self.listing.last_mut() {
                listing.top = top;
            }
        }
    }

    /// `session` in the place of the lists' old one, which closes beside: that waits for the
    /// server, and here is a frame.
    fn lists_over(&mut self, session: Session) {
        let old = std::mem::replace(&mut self.conn, Arc::new(Mutex::new(session)));
        std::thread::spawn(move || drop(old));
    }

    /// A listing failed with `e`: a session that gave no answer is told to the link, which brings
    /// another.
    pub(super) fn lists_lost(&self, e: &anyhow::Error) {
        if let Some(side) = &self.link {
            if crate::remote::is_link_lost(e) || e.is::<ReconnectRefused>() {
                side.link.lost();
            }
        }
    }

    /// Whether `command` needs the host while it does not answer: nothing waits then — the status
    /// row says so — but the link is tried now. Not where the host needs a login: a key that lists
    /// connects as it always did, and may ask.
    pub(super) fn link_holds(&self, command: &Command) -> bool {
        let needs = matches!(
            command,
            Command::Open
                | Command::View
                | Command::Up
                | Command::Edit
                | Command::Reread
                | Command::SameFolder(_)
                | Command::Tree
                | Command::Rename
                | Command::Copy
                | Command::Move
                | Command::MakeFolder
                | Command::Delete
                | Command::DeleteNow
        );
        let down = (self.link.as_ref()).filter(|l| matches!(l.state, State::Down { .. }));
        let held = down.filter(|_| needs);
        if let Some(side) = held {
            side.link.kick();
        }
        held.is_some()
    }

    /// The status row's line while the host does not answer.
    pub(super) fn link_row(&self) -> Option<Status> {
        let host = self.label.as_deref()?;
        match &self.link.as_ref()?.state {
            State::Up => None,
            State::Down { trying: true } => {
                Some(Status::info(format!("{host}: no connection, trying again")))
            }
            State::Down { trying: false } => Some(Status::info(format!(
                "{host}: no connection; the next key that needs it tries again"
            ))),
            State::NeedsLogin(row) => Some(Status::error(row.clone())),
        }
    }
}
