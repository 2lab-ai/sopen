//! The browser's side of its host's link (`.prd/19-reconnect.md` §3): what it says while the host
//! does not answer, and the lists, the preview, the viewer, the tree and the git panel that come
//! back by themselves once it does. The link itself is
//! [`crate::remote::link`]'s, on a thread of its own; here it is asked on each pass, so a hidden
//! window, which runs none, catches up at its next.

use super::*;
use crate::remote::link::{Link, Session, State, Watch};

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

/// What a tree knows of its host's link ([`Browser::tree_follow`]).
pub(super) struct TreeLink {
    /// The link's generation and looks as the tree was last told of them.
    seen: (u64, u64),
    /// The looks when its worker's connection was asked for, and whether a look had it asked for:
    /// then no other has.
    asked: u64,
    looked: bool,
    /// The host is back, and the folders are being listed again.
    pub again: bool,
    /// Its status row's line is of a request the host gave no answer to.
    pub said: bool,
}

impl TreeLink {
    /// Whether a worker that could not connect, by `e`, waits for the host: any reason but its
    /// server's refusal of one session more, which is an answer. The link is told, so that it
    /// looks.
    pub fn waits(&self, e: &anyhow::Error) -> bool {
        let waits = !self.looked && !crate::stream::session_refused(&format!("{e:#}"));
        if waits {
            crate::remote::link::report();
        }
        waits
    }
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
        self.tree_follow(ctx, &watch);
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

    /// The tree on each pass (19 §3): while the host is away its rows stay, and Enter on a link
    /// waits no longer for its target. Back, its worker connects again and the open folders are
    /// listed again; one that lost its connection alone does so once a look has found the host. A
    /// tree put away under the editor catches up when it is shown.
    fn tree_follow(&mut self, ctx: &egui::Context, watch: &Watch) {
        let away = self.host_away();
        let connect = self.tree_connect.clone();
        let Some(t) = self.tree.as_mut() else {
            return;
        };
        if away {
            t.target = None;
            return;
        }
        let seen = watch.seen();
        let was = std::mem::replace(&mut t.linked.seen, seen);
        let raised = seen.0 != was.0;
        if raised && std::mem::take(&mut t.linked.said) {
            t.said = None;
        }
        let again = match &mut t.model {
            TreeModel::Open(model) => {
                if raised {
                    model.back(crate::tree::Back::Raised);
                    t.linked.again = true;
                } else if seen.1 != was.1 {
                    model.back(crate::tree::Back::Looked);
                }
                false
            }
            // Made over the old connection, whatever it still waits for.
            TreeModel::Connecting(_) => raised,
            TreeModel::Cut => raised || seen.1 != t.linked.asked,
        };
        if again {
            (t.linked.asked, t.linked.looked) = (seen.1, !raised);
            (t.model, t.closed) = tree_dialled(connect, ctx.clone());
        }
    }

    /// What a tree opened now knows of the link.
    pub(super) fn tree_linked(&self) -> TreeLink {
        let seen = self.host_watch().map_or((0, 0), |watch| watch.seen());
        TreeLink {
            seen,
            asked: seen.1,
            looked: false,
            again: false,
            said: false,
        }
    }

    /// The host's link as its readers see it, where one is kept.
    pub(super) fn host_watch(&self) -> Option<Watch> {
        Some(self.link.as_ref()?.link.watch())
    }

    /// Whether what a key of the tree's asks needs the host.
    pub(super) fn tree_needs_host(&self, action: &tree::TreeAction) -> bool {
        use tree::TreeAction as A;
        let Some(TreeModel::Open(model)) = self.tree.as_ref().map(|t| &t.model) else {
            return false;
        };
        match *action {
            A::GoTo(_) | A::SizeNow(_) | A::Reread(_) => true,
            A::Expand(id) => model.lists_on_expand(tree::model_id(id)),
            A::Help | A::Close | A::Collapse(_) | A::Jump(_) => false,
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
