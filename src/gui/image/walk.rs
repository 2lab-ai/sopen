//! ← / → in the image window of its own (`.prd/08-viewer.md` §4a): the folder's previous / next
//! image in this window, in the order the file list shows the folder (its sort, `panel::sort`),
//! around the ends. The folder is listed once, at the first step — on this machine, or over a
//! connection of the file's own host, as the browser lists it — and kept. Each image opens as it
//! would on its own: an earlier session's journal looked for, its unsaved edits asking its close
//! prompt before the step goes on (Cancel stays), full screen and contain / fill kept, the window
//! titled after it. One that does not decode says so in place ([`Broken`]) and the arrows go on.
//! The listing and the next image's read (and decode, or its stream's open) run on a worker, as
//! the browser's opening does: the window draws on meanwhile — `opening <name>…` on black.
//!
//! The media window of its own walks its folder the same way with `<` / `>` (17 §5,
//! [`Walk::local_media`], [`Walk::remote_media`]): its videos and sounds (`panel::media_step`),
//! each probed on the worker — a remote one through a stream of its own — and its window made as
//! the first one was ([`crate::gui::media::Fresh`]), keeping full screen, contain / fill, the
//! speed and the mute. A video or a sound dropped on it (macOS, X11) replaces the one on screen
//! the same way, its close prompt first, and the walk goes on in the dropped file's folder on this
//! machine; anything else dropped is said on its status row.

use super::*;
use crate::gui::browser::panel;
use crate::kind::Kind;
use crate::remote::{Entry, LocalFs, RemoteFs};
use std::cell::RefCell;
use std::rc::Rc;

/// What a step's worker brings back: the next image as far as it can be made off the frame —
/// its window is made on the frame ([`made`]).
pub enum Ready {
    /// A local image, decoded.
    Decoded(Box<(ImageFile, Doc)>),
    /// A local image whose decode must be asked about first (06 §7.3).
    Asking(Box<ImageFile>),
    /// A remote image's stream, open.
    Stream(Box<(Origin, Source)>),
    /// A video or a sound, probed (17 §5).
    Media(Box<(Origin, crate::gui::media::Media)>),
    /// Why it cannot be shown: said in place.
    Broken(String, String),
}

/// A folder's entries, listed.
type Lister = Arc<dyn Fn(&str) -> Result<Vec<Entry>> + Send + Sync>;
/// The image at an absolute path, made ready on a worker.
type Opener = Arc<dyn Fn(&str) -> Ready + Send + Sync>;

/// The file browser's start on a folder (M40-esc), over a connection of its own: on this
/// machine (`true`), else on the walk's host. Made on a worker; `main.rs` gives it, so a walk
/// never learns how to connect.
pub type Folder = Arc<dyn Fn(&str, bool) -> Result<crate::gui::browser::Start> + Send + Sync>;

/// How a window of its own reaches its folder: its entries, and another image of it — or
/// another video or sound, each window given `media` (17 §5) — and the browser on it (`folder`,
/// M40-esc) on its host (`host`, `[user@]host`; `None`: this machine).
pub struct Walk {
    list: Lister,
    open: Opener,
    cache_root: PathBuf,
    hooks: Hooks,
    media: Option<crate::gui::media::Fresh>,
    host: Option<String>,
    folder: Option<Folder>,
}

impl Walk {
    /// A local image's folder: listed and read in place, as `sopen <file>` reads it.
    pub fn local(cache_root: PathBuf, hooks: Hooks) -> Walk {
        let cache = cache_root.clone();
        Walk {
            list: Arc::new(|dir| LocalFs::new().list_entries(dir)),
            open: Arc::new(move |abs| read_local(abs, &cache)),
            cache_root,
            hooks,
            media: None,
            host: None,
            folder: None,
        }
    }

    /// A local video's or sound's folder (17 §5): listed in place, each file probed in place.
    pub fn local_media(cache_root: PathBuf, hooks: Hooks) -> Walk {
        let fresh = crate::gui::media::Fresh::new(None, &hooks);
        Walk {
            list: Arc::new(|dir| LocalFs::new().list_entries(dir)),
            open: Arc::new(|abs| media_ready(abs, crate::gui::media::read_local(abs))),
            cache_root,
            hooks,
            media: Some(fresh),
            host: None,
            folder: None,
        }
    }

    /// A remote video's or sound's folder (`label`'s, 17 §5): listed over a connection `dial`
    /// makes, as the browser lists it, each file read through a stream of its own (06 §7.4).
    pub fn remote_media(
        dial: super::super::browser::Connect,
        label: String,
        cache_root: PathBuf,
        hooks: Hooks,
    ) -> Walk {
        let (lists, fresh) = (dial.clone(), crate::gui::media::Fresh::new(None, &hooks));
        let host = Some(label.clone());
        Walk {
            list: Arc::new(move |dir| lists()?.list_entries(dir)),
            open: Arc::new(move |abs| {
                let read = crate::gui::media::read_remote(&dial, &label, abs);
                media_ready(&format!("{label}:{abs}"), read)
            }),
            cache_root,
            hooks,
            media: Some(fresh),
            host,
            folder: None,
        }
    }

    /// A media walk whose windows are given `fresh` (the window it starts from was given it).
    pub fn with_media(mut self, fresh: crate::gui::media::Fresh) -> Walk {
        if self.media.is_some() {
            self.media = Some(fresh);
        }
        self
    }

    /// A window of its own that does not walk — the hex window (`--hex`): no step, its last Esc
    /// the browser on its file's folder on `host` (`None`: this machine), made by `folder`
    /// (M40-esc).
    pub fn still(host: Option<String>, hooks: Hooks, folder: Folder) -> Walk {
        let still = "a window that does not walk";
        Walk {
            list: Arc::new(move |_| anyhow::bail!(still)),
            open: Arc::new(move |abs| Ready::Broken(abs.to_string(), still.to_string())),
            cache_root: PathBuf::new(),
            hooks,
            media: None,
            host,
            folder: Some(folder),
        }
    }

    /// A walk whose last Esc opens the browser on the folder of the file on screen (M40-esc),
    /// made by `folder`; `None` keeps that Esc doing nothing.
    pub fn with_folder(mut self, folder: Option<Folder>) -> Walk {
        self.folder = folder;
        self
    }

    /// A remote image's folder (`label`'s): listed over a connection `dial` makes, each image
    /// read through a stream of its own, nothing fetched first (06 §7.3).
    pub fn remote(
        dial: super::super::browser::Connect,
        label: String,
        cache_root: PathBuf,
        hooks: Hooks,
    ) -> Walk {
        let (lists, host) = (dial.clone(), Some(label.clone()));
        Walk {
            list: Arc::new(move |dir| lists()?.list_entries(dir)),
            open: Arc::new(move |abs| {
                let opened = (dial.clone())().and_then(|conn| {
                    let dial = dial.clone();
                    super::super::streamed::standalone(conn, &label, abs, Kind::Image, 0, dial)
                });
                match opened {
                    Ok(super::super::streamed::Standalone::Image { origin, source, .. }) => {
                        Ready::Stream(Box::new((origin, source)))
                    }
                    Ok(_) => Ready::Broken(abs.to_string(), "not an image".to_string()),
                    Err(e) => Ready::Broken(format!("{label}:{abs}"), format!("{e:#}")),
                }
            }),
            cache_root,
            hooks,
            media: None,
            host,
            folder: None,
        }
    }
}

/// A video or a sound read for a step (`shown`: how it is named), or why not.
fn media_ready(shown: &str, read: Result<(Origin, crate::gui::media::Media)>) -> Ready {
    match read {
        Ok(read) => Ready::Media(Box::new(read)),
        Err(e) => Ready::Broken(shown.to_string(), format!("{e:#}")),
    }
}

/// A local image read and decoded, or why not (on the worker).
fn read_local(abs: &str, cache_root: &Path) -> Ready {
    let mut fs = LocalFs::new();
    let read = fs.stat(abs).and_then(|at| {
        Ok((
            at,
            std::fs::read(abs).with_context(|| format!("cannot read {abs}"))?,
        ))
    });
    let (at, bytes) = match read {
        Ok(read) => read,
        Err(e) => return Ready::Broken(abs.to_string(), format!("{e:#}")),
    };
    let origin = Origin::new(Box::new(fs), None, None, abs.to_string(), at);
    let file = ImageFile::new(origin, bytes, cache_root);
    match decode_unless_asking(file.original(), probe::BUDGET, true) {
        Ok(Some(doc)) => Ready::Decoded(Box::new((file, doc))),
        Ok(None) => Ready::Asking(Box::new(file)),
        Err(e) => Ready::Broken(abs.to_string(), format!("{e:#}")),
    }
}

/// An image the walk opened: its window, its title, and how its writes end (as [`open`] settles
/// them: printed and counted, waited for with `true`).
pub struct Opened {
    pub window: Box<dyn super::super::Window>,
    pub title: String,
    pub settle: Box<dyn FnMut(bool) -> Option<Outcome>>,
}

/// The window of what a worker made ready, made on the frame, as [`open`] makes it — a video's or
/// a sound's given `media` (17 §5).
fn made(
    ready: Ready,
    cache_root: &Path,
    hooks: &Hooks,
    media: Option<&crate::gui::media::Fresh>,
) -> Opened {
    let broken = |title: String, why: String| Opened {
        window: Box::new(match media {
            Some(_) => Broken::typed(title.clone(), why),
            None => Broken::new(title.clone(), why),
        }),
        title,
        settle: Box::new(|_| Some(Outcome::default())),
    };
    match ready {
        Ready::Media(parts) => {
            let (origin, probed) = *parts;
            match media {
                Some(fresh) => crate::gui::media::walked(origin, probed, cache_root, fresh),
                None => broken(origin.display(), "not an image".to_string()),
            }
        }
        Ready::Decoded(parts) => {
            let (file, doc) = *parts;
            let title = file.origin.display();
            let mut window =
                ImageWindow::new(file, doc, Selection::default(), DEFAULT_BLOCK, Vec::new());
            window.scripted = hooks.screenshot.is_some();
            let (outcome, leftover) = (window.outcome.clone(), window.leftover.clone());
            let journal_end = window.journal_end.clone();
            Opened {
                window: Box::new(window),
                title,
                settle: Box::new(move |wait| settle(&leftover, &journal_end, &outcome, wait)),
            }
        }
        Ready::Asking(file) => {
            let title = file.origin.display();
            match asking(*file, hooks, Vec::new(), probe::BUDGET) {
                Ok(window) => streaming_opened(window),
                Err(e) => broken(title, format!("{e:#}")),
            }
        }
        Ready::Stream(parts) => {
            let (origin, source) = *parts;
            let title = origin.display();
            let input = Input::Stream(source);
            match Streaming::new(input, origin, cache_root, hooks, Vec::new(), probe::BUDGET) {
                Ok(window) => streaming_opened(window),
                Err(e) => broken(title, format!("{e:#}")),
            }
        }
        Ready::Broken(title, why) => broken(title, why),
    }
}

fn streaming_opened(mut window: Streaming) -> Opened {
    window.standalone = true;
    let title = window.title.clone();
    let (outcome, leftover) = (window.outcome.clone(), window.leftover.clone());
    let journal_end = window.journal_end.clone();
    Opened {
        window: Box::new(window),
        title,
        settle: Box::new(move |wait| settle(&leftover, &journal_end, &outcome, wait)),
    }
}

/// How the images' writes end, the first one's and every one a step opened (as [`open`] settles
/// them): the window's opener runs them after the window ([`settle_all`]).
pub type Settles = Rc<RefCell<Vec<Box<dyn FnMut(bool) -> Option<Outcome>>>>>;

/// Every image's writes, ended: the outcome of them all (`true` waits for them).
pub fn settle_all(settles: &Settles, wait: bool) -> Outcome {
    let mut all = Outcome::default();
    for settle in settles.borrow_mut().iter_mut() {
        if let Some(outcome) = settle(wait) {
            all.merge(outcome);
        }
    }
    all
}

/// A step under way on a worker.
enum Pending {
    /// The folder being listed, for a step of `delta` (the first step).
    Listing(i8, Receiver<Result<Vec<Entry>>>),
    /// The image it goes to being read: its path; the image before has left.
    Opening(String, Receiver<Ready>),
    /// The browser's start on the folder of the file at the path, which its bar goes on, being
    /// made — a remote one connecting (M40-esc); the file has left.
    Folder(String, Receiver<Result<crate::gui::browser::Start>>),
}

/// Where the window goes once the close prompt of the file on screen is answered.
enum After {
    /// The file a step or a drop goes to — and whether it was dropped on the window (the walk
    /// goes on in its folder on this machine).
    File(String, bool),
    /// The browser on the folder of the file on screen (M40-esc).
    Folder,
}

/// The image window of its own that walks its folder: the image on screen, the folder as listed
/// once, a step on a worker or waiting on the close prompt, and every image's writes
/// ([`Settles`]).
pub struct Walking {
    current: Box<dyn super::super::Window>,
    abs: String,
    walk: Walk,
    listed: Option<Vec<Entry>>,
    pending: Option<Pending>,
    after: Option<After>,
    /// The file has asked something (its prompt, its Save) since `after` was set: once it asks
    /// no more, `after` goes — Cancel, or a Save that did not land. A close it answered "not
    /// yet" without asking (the media window keeping its newest edits first, 07 §3) keeps
    /// `after` until it closes by itself.
    after_asked: bool,
    settles: Settles,
    /// The window's title, to follow the image at the next pass.
    title_due: Option<String>,
    /// What the file on screen is called, when a step or a drop opened it (none: the file the
    /// window opened on): a media walk's video or sound of it that cannot be shown after all is
    /// said in place (08 §4a), where the first file's failure ends the window as before.
    stepped: Option<String>,
    /// The window's context, as its last pass had it: what a worker wakes.
    ctx: Option<egui::Context>,
    /// The file Esc left for its folder (M40-esc), held undrawn — its player stopped — until the
    /// browser has a connection of its own; then let go, with its session.
    leaving: Option<Box<dyn super::super::Window>>,
    /// The file browser the window became on Esc (M40-esc): from then on the window is it.
    browser: Option<Box<crate::gui::browser::Browser>>,
    /// A text field had the keyboard at the end of the last pass: an Esc that took it away was
    /// the field's (as the browser's `focused_before`).
    field_before: bool,
    /// The file `leaving` holds is its browser's preview (M40-esc: an image's, nothing read
    /// again) — whether its read was stopped, to read on there.
    previews: Option<bool>,
}

impl Walking {
    /// `current` — the image at `abs`, whose writes end by `settle` — walking `walk`'s folder.
    pub fn new(
        current: Box<dyn super::super::Window>,
        abs: String,
        walk: Walk,
        settle: Box<dyn FnMut(bool) -> Option<Outcome>>,
    ) -> (Self, Settles) {
        let settles: Settles = Rc::new(RefCell::new(vec![settle]));
        let walking = Self {
            current,
            abs,
            walk,
            listed: None,
            pending: None,
            after: None,
            after_asked: false,
            settles: settles.clone(),
            title_due: None,
            stepped: None,
            ctx: None,
            leaving: None,
            browser: None,
            field_before: false,
            previews: None,
        };
        (walking, settles)
    }

    /// ← (`-1`) or → (`1`): the folder listed first, on a worker, the first time.
    fn step(&mut self, ctx: &egui::Context, delta: i8) {
        if self.pending.is_some() {
            return;
        }
        if self.listed.is_none() {
            let (dir, list, wake) = (self.dir(), self.walk.list.clone(), ctx.clone());
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(list(&dir));
                wake.request_repaint();
            });
            self.pending = Some(Pending::Listing(delta, rx));
            return;
        }
        self.go(ctx, delta);
    }

    fn dir(&self) -> String {
        crate::remote::split_parent(&self.abs).0.to_string()
    }

    /// The listing is here: the image `delta` places on — a video or a sound in a media walk —
    /// once the one on screen has left (its close prompt answered first).
    fn go(&mut self, ctx: &egui::Context, delta: i8) {
        let (dir, name) = crate::remote::split_parent(&self.abs);
        let entries = self.listed.as_deref().unwrap_or_default();
        let (step, none) = match self.walk.media {
            Some(_) => (
                panel::media_step as fn(&[Entry], &str, isize) -> Option<usize>,
                super::super::browser::NO_OTHER_MEDIA,
            ),
            None => (
                panel::image_step as fn(&[Entry], &str, isize) -> Option<usize>,
                super::super::browser::NO_OTHER_IMAGE,
            ),
        };
        let Some(at) = step(entries, name, isize::from(delta)) else {
            return self.current.tell(Status::info(none));
        };
        let abs = crate::remote::join(dir, &entries[at].name);
        self.leave_for(ctx, abs, false);
    }

    /// `abs` from here — `dropped` on the window — once the one on screen has left (its close
    /// prompt answered first).
    fn leave_for(&mut self, ctx: &egui::Context, abs: String, dropped: bool) {
        if self.current.close_requested() {
            self.open(ctx, abs, dropped);
        } else {
            self.wait_for(After::File(abs, dropped));
        }
    }

    /// Where the window goes once the file on screen has closed — it answered "not yet".
    fn wait_for(&mut self, after: After) {
        self.after = Some(after);
        self.after_asked = false;
    }

    /// What the window is: the file on screen, or the browser Esc made of it (M40-esc).
    fn window(&self) -> &dyn super::super::Window {
        match &self.browser {
            Some(browser) => browser.as_ref(),
            None => self.current.as_ref(),
        }
    }

    fn window_mut(&mut self) -> &mut dyn super::super::Window {
        match &mut self.browser {
            Some(browser) => browser.as_mut(),
            None => self.current.as_mut(),
        }
    }

    /// Esc with nothing else left to do in the window (M40-esc): the file on screen leaves —
    /// its close prompt answered first, Cancel keeping it — for the browser on its folder. An
    /// image's with nothing to ask is that browser's preview of it: nothing it read is read
    /// again ([`super::super::Window::become_preview`]).
    fn esc(&mut self, ctx: &egui::Context) {
        let previews = self.current.become_preview();
        if previews.is_some() || self.current.close_requested() {
            self.leave_for_folder(ctx, previews);
        } else {
            self.wait_for(After::Folder);
        }
    }

    /// The file on screen has left for its folder (M40-esc) — the one a step still reads, if
    /// one does: the browser's start is made on a worker (a remote one connects there), the
    /// window saying so meanwhile; the file is held undrawn, its player stopped, until it comes.
    /// `previews`: the file became its preview there (`Window::become_preview`).
    fn leave_for_folder(&mut self, ctx: &egui::Context, previews: Option<bool>) {
        let Some(folder) = self.walk.folder.clone() else {
            return;
        };
        let abs = match &self.pending {
            Some(Pending::Opening(abs, _)) => abs.clone(),
            _ => self.abs.clone(),
        };
        let (dir, here) = (self.folder_of(&abs), self.walk.host.is_none());
        let line = match here {
            true => format!("opening {dir}…"),
            false => format!("{}: connecting…", self.on_host(&dir)),
        };
        let mut viewer = std::mem::replace(&mut self.current, Box::new(Waiting::new(line)));
        viewer.set_shown(false);
        self.leaving = Some(viewer);
        (self.after, self.previews) = (None, previews);
        let wake = ctx.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(folder(&dir, here));
            wake.request_repaint();
        });
        self.pending = Some(Pending::Folder(abs, rx));
    }

    fn folder_of(&self, abs: &str) -> String {
        crate::remote::split_parent(abs).0.to_string()
    }

    /// `abs` as the owner knows it: `host:/abs` on the walk's host.
    fn on_host(&self, abs: &str) -> String {
        match &self.walk.host {
            Some(host) => format!("{host}:{abs}"),
            None => abs.to_string(),
        }
    }

    /// The browser's start is here (M40-esc): the window becomes the browser on its folder, the
    /// bar on the file `abs` (listed, not opened), titled after the folder; the file it held and
    /// its session go now. Nothing of the run's state or keys is given it; what it may still be
    /// writing when the window closes is waited for with the files' writes ([`Settles`]).
    fn browse(&mut self, ctx: &egui::Context, abs: &str, start: crate::gui::browser::Start) {
        let title = match &start.label {
            Some(label) => format!("{label}:{}", start.abs),
            None => start.abs.clone(),
        };
        let mut browser = crate::gui::browser::Browser::new(start);
        let name = crate::remote::split_parent(abs).1;
        browser.bar_on(name.to_string());
        browser.keep_places(!self.walk.hooks.scripted());
        // An image's window is the preview of its file there, its session with it.
        if let (Some(stopped), Some(window)) = (self.previews.take(), self.leaving.take()) {
            browser.preview_given(name, window, stopped);
        }
        let left = browser.leftovers();
        self.settles
            .borrow_mut()
            .push(Box::new(move |wait| match wait {
                true => Some(left.finish()),
                false => {
                    left.settle();
                    None
                }
            }));
        self.browser = Some(Box::new(browser));
        self.leaving = None;
        self.title_due = Some(title);
        ctx.request_repaint();
    }

    /// The browser's start could not be made (M40-esc): why, said in place of the file at `abs`
    /// — Esc tries again, the arrows step on from it.
    fn no_folder(&mut self, abs: String, why: String) {
        let title = self.on_host(&self.folder_of(&abs));
        self.current = Box::new(match self.walk.media {
            Some(_) => Broken::typed(title, why),
            None => Broken::new(title, why),
        });
        (self.leaving, self.previews) = (None, None);
        self.abs = abs;
    }

    /// A file dropped on a media walk's window (17 §5; winit sends none on Wayland): a video or a
    /// sound — by its name, as `<` / `>` step — replaces the one on screen; anything else is said.
    /// Not while a step is under way; an image walk takes none.
    fn dropped(&mut self, ctx: &egui::Context) {
        if self.walk.media.is_none() || self.pending.is_some() {
            return;
        }
        let dropped = ctx.input_mut(|i| std::mem::take(&mut i.raw.dropped_files));
        let Some(file) = dropped.first() else {
            return;
        };
        let abs = file.path().to_str().map(str::to_string);
        let plays = |abs: &str| {
            let kind = crate::kind::by_extension(abs);
            matches!(kind, Some(Kind::Video | Kind::Audio))
        };
        match abs.filter(|abs| plays(abs) && abs.starts_with('/')) {
            Some(abs) => self.leave_for(ctx, abs, true),
            None => self.current.tell(Status::info(NOT_MEDIA)),
        }
    }

    /// The image on screen has left: `abs` is read on a worker, its place held by black with
    /// what it waits for, the view kept ([`Waiting`]). A file `dropped` on the window is this
    /// machine's: the walk goes on in its folder, listed here at the next step.
    fn open(&mut self, ctx: &egui::Context, abs: String, dropped: bool) {
        if let Some(fresh) = self.walk.media.clone().filter(|_| dropped) {
            let (cache, hooks) = (self.walk.cache_root.clone(), self.walk.hooks.clone());
            let folder = self.walk.folder.clone();
            self.walk = (Walk::local_media(cache, hooks).with_media(fresh)).with_folder(folder);
            self.listed = None;
        }
        self.after = None;
        let mut waiting = Waiting::new(format!("opening {abs}…"));
        super::super::Window::keep(&mut waiting, self.current.kept());
        self.current = Box::new(waiting);
        let (open, wake, at) = (self.walk.open.clone(), ctx.clone(), abs.clone());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(open(&at));
            wake.request_repaint();
        });
        self.pending = Some(Pending::Opening(abs, rx));
    }

    /// A worker's answer, if it has one.
    fn poll(&mut self, ctx: &egui::Context) {
        match self.pending.take() {
            Some(Pending::Listing(delta, rx)) => match rx.try_recv() {
                Ok(Ok(mut entries)) => {
                    panel::sort(&mut entries);
                    self.listed = Some(entries);
                    // An Esc pressed since, waiting on the close prompt, is the owner's last
                    // word: the step is not taken in its place (M40-esc).
                    if !matches!(self.after, Some(After::Folder)) {
                        self.go(ctx, delta);
                    }
                }
                Ok(Err(e)) => {
                    let line = format!("cannot list {}: {e:#}", self.dir());
                    self.current.tell(Status::error(line));
                }
                Err(mpsc::TryRecvError::Empty) => self.pending = Some(Pending::Listing(delta, rx)),
                Err(mpsc::TryRecvError::Disconnected) => {}
            },
            Some(Pending::Opening(abs, rx)) => {
                let ready = match rx.try_recv() {
                    Ok(ready) => ready,
                    Err(mpsc::TryRecvError::Empty) => {
                        self.pending = Some(Pending::Opening(abs, rx));
                        return;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Ready::Broken(abs.clone(), "its read stopped".to_string())
                    }
                };
                let Opened {
                    mut window,
                    title,
                    settle,
                } = made(
                    ready,
                    &self.walk.cache_root,
                    &self.walk.hooks,
                    self.walk.media.as_ref(),
                );
                window.keep(self.current.kept());
                self.stepped = Some(title.clone());
                self.title_due = Some(title);
                self.settles.borrow_mut().push(settle);
                self.current = window;
                self.abs = abs;
                ctx.request_repaint();
            }
            Some(Pending::Folder(abs, rx)) => match rx.try_recv() {
                Ok(Ok(start)) => self.browse(ctx, &abs, start),
                Ok(Err(e)) => self.no_folder(abs, format!("{e:#}")),
                Err(mpsc::TryRecvError::Empty) => self.pending = Some(Pending::Folder(abs, rx)),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.no_folder(abs, "its connection stopped".to_string())
                }
            },
            None => {}
        }
    }
}

#[cfg(test)]
impl Walking {
    /// Tests: the browser Esc made of the window (M40-esc), once it is the window — its active
    /// folder, the entry under its bar, and whether a viewer is open in it.
    pub(crate) fn browsing(&self) -> Option<(String, Option<String>, bool)> {
        self.browser.as_ref().map(|browser| browser.on_screen())
    }

    /// Tests: the browser's side shows an info card for its preview.
    pub(crate) fn preview_card(&self) -> bool {
        self.browser.as_ref().is_some_and(|b| b.preview_card())
    }
}

/// The loading window leaves its Esc to the walk around it, which opens the folder (M40-esc):
/// said to the pass of the file on screen.
#[derive(Clone, Copy)]
struct EscToFolder;

fn esc_to_folder_id() -> egui::Id {
    egui::Id::unique("sopen-walk-esc-to-folder")
}

/// Whether this pass's window is a walk's file whose last Esc opens its folder (M40-esc): the
/// image still loading leaves Esc to it, its read stopped by the walk's close (06 §8).
pub(crate) fn esc_to_folder(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<EscToFolder>(esc_to_folder_id()).is_some())
}

/// A plain Esc press this pass's input still holds, taken — exact modifiers, as the browser's
/// table matches keys, and not an auto-repeat: a held Esc that cleared the rectangle does not go
/// on to the folder.
fn esc_left(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| {
        let at = i.events.iter().position(|e| {
            matches!(e, egui::Event::Key { key: Key::Escape, pressed: true, repeat: false, modifiers, .. }
                if modifiers.is_none())
        });
        at.map(|at| i.events.remove(at)).is_some()
    })
}

/// A file dropped on a media window of its own that is not a video or a sound (17 §5).
pub const NOT_MEDIA: &str = "not a video or sound: open it from the browser";

/// Black where the next image will be, while a worker reads it — `opening <path>…` — or where
/// the browser will be while its start is made (M40-esc): the line, the view kept (`F` and Esc
/// are full screen's), not ready.
struct Waiting {
    line: String,
    kept: crate::gui::Kept,
}

impl Waiting {
    fn new(line: String) -> Self {
        Self {
            line,
            kept: crate::gui::Kept::default(),
        }
    }
}

impl super::super::Window for Waiting {
    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if zoom::pressed_once(&ctx, Key::F, egui::Modifiers::NONE) {
            self.kept.full = !self.kept.full;
        } else if self.kept.full && super::super::plain_key(&ctx, Key::Escape) {
            self.kept.full = false;
        }
        if self.kept.full {
            super::super::full_screen(&ctx, super::super::Display::Current);
        }
        super::super::own_keys_shown(ui, &[], !self.kept.full);
        let status = Status::info(self.line.clone());
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.add_space(2.0);
            ui.horizontal(|ui| status.show(ui));
            ui.add_space(2.0);
        });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let rect = ui.max_rect();
                ui.painter()
                    .rect_filled(rect, 0.0, super::super::chrome::PALETTE.picture_back);
            });
    }

    fn ready(&self) -> bool {
        false
    }

    fn full_screen(&self) -> bool {
        self.kept.full
    }

    fn view_state(&mut self) -> crate::view_keys::State {
        match self.kept.full {
            true => crate::view_keys::State::FullScreen,
            false => crate::view_keys::State::Free,
        }
    }

    fn kept(&self) -> crate::gui::Kept {
        self.kept
    }

    fn keep(&mut self, kept: crate::gui::Kept) {
        self.kept = kept;
    }
}

impl super::super::Window for Walking {
    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.ctx = Some(ctx.clone());
        // Before anything else this pass: did this frame's Esc take the keyboard from a field?
        let fields_esc = self.field_before && ctx.memory(|m| m.focused()).is_none();
        self.poll(&ctx);
        if let Some(title) = self.title_due.take() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(crate::origin::title(&title)));
        }
        // The browser Esc made of the window (M40-esc) is all of it from then on.
        if let Some(browser) = &mut self.browser {
            browser.ui(ui);
            return;
        }
        // A step or the folder waiting on the file's close: once it has asked, Cancel lets it
        // go; its Save is waited for; a close it answered without asking is waited for.
        let asking = self.current.view_state() == crate::view_keys::State::Question;
        if self.after.is_some() {
            match asking || self.current.hold() == crate::views::Hold::Saving {
                true => self.after_asked = true,
                false if self.after_asked => self.after = None,
                false => {}
            }
        }
        self.dropped(&ctx);
        // The file's last Esc opens its folder (M40-esc), but while that is under way.
        let to_folder =
            self.walk.folder.is_some() && !matches!(self.pending, Some(Pending::Folder(..)));
        // A popup open as the pass begins (a colour picker) closes on Esc without taking it.
        let popup = egui::Popup::is_any_open(&ctx);
        if to_folder {
            ctx.data_mut(|d| d.insert_temp(esc_to_folder_id(), EscToFolder));
        }
        self.current.ui(ui);
        ctx.data_mut(|d| d.remove::<EscToFolder>(esc_to_folder_id()));
        if let Some(delta) = self.current.take_step() {
            self.step(&ctx, delta);
        }
        // An Esc the pass left is the window's last — not one a question, a popup or a field
        // had, before the pass or after it.
        let free = !asking && !popup && !fields_esc;
        let asked = self.current.view_state() == crate::view_keys::State::Question;
        if to_folder && free && !asked && esc_left(&ctx) {
            self.esc(&ctx);
        }
        self.field_before = ctx.text_edit_focused();
    }

    fn ready(&self) -> bool {
        self.pending.is_none() && self.window().ready()
    }

    fn keys(&self) -> &'static [super::super::chrome::FKey] {
        self.window().keys()
    }

    /// The image's prompt answered (Save landed, Discard): a step waiting on it goes on, or the
    /// folder an Esc asked for opens (M40-esc), and the window stays; else the image is asked as
    /// ever. A file a step or a drop opened that asked to close because it cannot be shown after
    /// all (a video none of whose frames decode) stays, its reason said in place ([`Broken`]),
    /// `<` / `>` still stepping (08 §4a). The browser Esc made is asked as its own window is.
    fn close_requested(&mut self) -> bool {
        if let Some(browser) = &mut self.browser {
            return browser.close_requested();
        }
        let failed = self.current.failure().filter(|_| self.walk.media.is_some());
        if let (Some(title), Some(why)) = (&self.stepped, failed) {
            let why = why
                .strip_prefix(&format!("cannot show {title}: "))
                .unwrap_or(&why);
            let mut broken = Broken::typed(title.clone(), why.to_string());
            super::super::Window::keep(&mut broken, self.current.kept());
            self.current = Box::new(broken);
            self.after = None;
            return false;
        }
        let agreed = self.current.close_requested();
        // The shell's pass: the worker wakes the window when the image is read.
        let ctx = || self.ctx.clone().unwrap_or_default();
        match (agreed, self.after.take()) {
            (true, Some(After::File(abs, dropped))) => {
                let ctx = ctx();
                self.open(&ctx, abs, dropped);
                false
            }
            // As Esc's own way: a file that can be its preview there is (a Save landed, or
            // Discard took it back to the file's picture).
            (true, Some(After::Folder)) => {
                let ctx = ctx();
                let previews = self.current.become_preview();
                self.leave_for_folder(&ctx, previews);
                false
            }
            (agreed, _) => agreed,
        }
    }

    fn view_state(&mut self) -> crate::view_keys::State {
        self.window_mut().view_state()
    }

    fn full_screen(&self) -> bool {
        self.window().full_screen()
    }

    fn key_lines(&self) -> Vec<(String, String)> {
        self.window().key_lines()
    }

    fn tell(&mut self, line: Status) {
        self.window_mut().tell(line);
    }

    fn hold(&mut self) -> crate::views::Hold {
        self.window_mut().hold()
    }

    fn discard(&mut self) {
        self.window_mut().discard();
    }

    fn failure(&self) -> Option<String> {
        self.window().failure()
    }

    fn saves_landed(&self) -> u64 {
        self.window().saves_landed()
    }
}

#[cfg(test)]
mod tests {
    //! The window of its own walking its folder (08 §4a), driven by real keys through the test
    //! kit as the shell runs it: on this machine, and over this machine's `sftp-server`.

    use super::*;
    use crate::gui::testkit::Driver;
    use crate::gui::Window as _;
    use crate::remote::SftpRemote;
    use eframe::egui::{Key, Modifiers, PointerButton};

    /// A folder of three images and a text file, in the list's order 1, 2, 3 (their sizes in
    /// another): its path, canonical.
    fn folder() -> (tempfile::TempDir, String) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(tmp.path()).unwrap().join("pics");
        std::fs::create_dir(&dir).unwrap();
        for (name, side) in [("1.png", 40), ("2.png", 24), ("3.png", 32)] {
            image::RgbImage::from_pixel(side, side, image::Rgb([side as u8, 9, 9]))
                .save(dir.join(name))
                .unwrap();
        }
        std::fs::write(dir.join("note.txt"), "between the pictures\n").unwrap();
        (tmp, dir.to_str().unwrap().to_string())
    }

    /// The window on `name` of `dir`, walking it with `walk`, as `open` runs it.
    fn walking(dir: &str, name: &str, walk: Walk, cache: &Path) -> (Walking, Settles, Driver) {
        let abs = format!("{dir}/{name}");
        let first = made(read_local(&abs, cache), cache, &Hooks::default(), None);
        let (walking, settles) = Walking::new(first.window, abs, walk, first.settle);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        (walking, settles, drv)
    }

    fn name(w: &Walking) -> &str {
        crate::remote::split_parent(&w.abs).1
    }

    /// One arrow, then passes until the image it opened is ready.
    fn step(drv: &mut Driver, w: &mut Walking, key: Key) {
        drv.key(w, key, Modifiers::NONE);
        drv.until(w, 20, |w| w.ready());
    }

    /// From 3, → → → → visit 1, 2, 3, 1 (the text file skipped); ← from 1 is 3; the window's
    /// title follows the image; full screen and contain / fill are kept, the zoom starts again.
    #[test]
    fn arrows_walk_the_folder_in_a_window_of_its_own() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let walk = Walk::local(cache.clone(), Hooks::default());
        let (mut w, settles, mut drv) = walking(&dir, "3.png", walk, &cache);
        drv.until(&mut w, 20, |w| w.ready());
        drv.key(&mut w, Key::F, Modifiers::NONE);
        drv.key(&mut w, Key::Num0, Modifiers::NONE);
        drv.key(&mut w, Key::Plus, Modifiers::SHIFT);
        drv.take_viewport_commands();
        let mut seen = Vec::new();
        for _ in 0..4 {
            step(&mut drv, &mut w, Key::ArrowRight);
            seen.push(name(&w).to_string());
        }
        assert_eq!(seen, ["1.png", "2.png", "3.png", "1.png"]);
        step(&mut drv, &mut w, Key::ArrowLeft);
        assert_eq!(name(&w), "3.png");
        let titled = drv
            .take_viewport_commands()
            .into_iter()
            .any(|c| matches!(c, egui::ViewportCommand::Title(t) if t.ends_with("/pics/3.png")));
        assert!(titled, "the title follows the image");
        assert_eq!(
            w.current.kept(),
            crate::gui::Kept {
                full: true,
                fill: true,
                played: None,
            }
        );
        assert_eq!(drv.full_screen, Some(crate::gui::Display::Current));
        assert!(!drv.window_closed);
        drop(w);
        let _ = settle_all(&settles, true);
    }

    /// An edit, then →: the image's close prompt asks first; Cancel stays on it; Discard goes on
    /// to the next image and the window stays.
    #[test]
    fn an_edit_then_an_arrow_asks_its_close_prompt_first() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let walk = Walk::local(cache.clone(), Hooks::default());
        let (mut w, _settles, mut drv) = walking(&dir, "1.png", walk, &cache);
        drv.until(&mut w, 20, |w| w.ready());
        until_laid_out(&mut drv, &mut w);
        let picture = *drv.pictures().first().expect("the picture");
        let (a, b) = (picture.left_top() + Vec2::splat(3.0), picture.center());
        drv.drag(&mut w, PointerButton::Primary, a, b);
        drv.key(&mut w, Key::C, Modifiers::NONE);
        drv.until(&mut w, 20, |w| w.ready());
        drv.key(&mut w, Key::ArrowRight, Modifiers::NONE);
        // The folder listed first (on a worker), then the step waits on the prompt.
        drv.until(&mut w, 20, |w| w.after.is_some());
        drv.idle(&mut w, 1);
        assert!(drv.find_text("Discard").is_some(), "its close prompt");
        drv.click_text(&mut w, "Cancel");
        drv.idle(&mut w, 2);
        assert_eq!(name(&w), "1.png", "Cancel stays");
        assert!(w.after.is_none(), "the step dropped");
        drv.key(&mut w, Key::ArrowRight, Modifiers::NONE);
        drv.click_text(&mut w, "Discard");
        drv.until(&mut w, 20, |w| name(w) == "2.png" && w.ready());
        assert!(!drv.window_closed, "the window stays");
    }

    /// An edit, then →, then the prompt's Save: the step waits for the Save and goes on once it
    /// has landed; the file holds the edit and the window stays.
    #[test]
    fn the_prompts_save_then_the_step_goes_on() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let walk = Walk::local(cache.clone(), Hooks::default());
        let (mut w, settles, mut drv) = walking(&dir, "1.png", walk, &cache);
        drv.until(&mut w, 20, |w| w.ready());
        until_laid_out(&mut drv, &mut w);
        let picture = *drv.pictures().first().expect("the picture");
        let (a, b) = (picture.left_top() + Vec2::splat(3.0), picture.center());
        drv.drag(&mut w, PointerButton::Primary, a, b);
        drv.key(&mut w, Key::C, Modifiers::NONE);
        drv.until(&mut w, 20, |w| w.ready());
        drv.key(&mut w, Key::ArrowRight, Modifiers::NONE);
        drv.until(&mut w, 20, |w| w.after.is_some());
        drv.idle(&mut w, 1);
        drv.click_text_on_top(&mut w, "Save");
        drv.until(&mut w, 20, |w| name(w) == "2.png" && w.ready());
        assert!(!drv.window_closed, "the window stays");
        let saved = image::open(format!("{dir}/1.png")).unwrap();
        assert!(saved.width() < 40, "1.png saved cropped: {}", saved.width());
        drop(w);
        let _ = settle_all(&settles, true);
    }

    /// A local image whose decode is asked about first (06 §7.3: the memory line) walks its
    /// folder too, as `open` runs it: Continue, then → is the next image.
    #[test]
    fn continue_on_the_memory_question_then_an_arrow_steps() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let abs = format!("{dir}/1.png");
        let bytes = std::fs::read(&abs).unwrap();
        let mut fs = LocalFs::new();
        let at = fs.stat(&abs).unwrap();
        let origin = Origin::new(Box::new(fs), None, None, abs, at);
        let file = ImageFile::new(origin, bytes, &cache);
        // A budget of one byte: the 40×40 picture's decode is asked about first.
        let window = asking(file, &Hooks::default(), Vec::new(), 1).unwrap();
        let OwnHost { window, .. } = own_host(window, &Hooks::default(), None);
        let Own::Walking(w) = window else {
            panic!("a local file's window of its own walks its folder");
        };
        let mut w = *w;
        let mut drv = Driver::new(900.0, 600.0);
        drv.until(&mut w, 20, |w| w.ready());
        assert!(
            drv.text_starting_with("Continue (Enter)").is_some() || {
                let texts: Vec<String> = drv.texts().into_iter().map(|(_, _, t)| t).collect();
                texts.iter().any(|t| t.contains("Continue (Enter)"))
            }
        );
        drv.key(&mut w, Key::Enter, Modifiers::NONE);
        // Continued: the picture decodes, its status row comes.
        let began = std::time::Instant::now();
        while drv.text_starting_with("40×40").is_none() {
            assert!(began.elapsed() < crate::gui::testkit::HANG, "never decoded");
            drv.idle(&mut w, 1);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        drv.until(&mut w, 20, |w| w.ready());
        step(&mut drv, &mut w, Key::ArrowRight);
        assert_eq!(name(&w), "2.png");
        assert!(
            drv.text_starting_with("24×24").is_some(),
            "the next image on screen"
        );
    }

    /// Over SFTP (this machine's `sftp-server`): the folder is listed over a connection of its
    /// own, each image read through its stream.
    #[test]
    fn arrows_walk_a_remote_folder() {
        if SftpRemote::local_server().is_none() {
            assert!(
                std::env::var_os("SOPEN_REQUIRE_SFTP_SERVER").is_none(),
                "SOPEN_REQUIRE_SFTP_SERVER is set but there is no sftp-server"
            );
            return;
        }
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let dial: super::super::super::browser::Connect = Arc::new(|| {
            let server = SftpRemote::local_server().expect("sftp-server");
            Ok(Box::new(server) as Box<dyn RemoteFs + Send>)
        });
        let walk = Walk::remote(dial, "box".to_string(), cache.clone(), Hooks::default());
        let (mut w, _settles, mut drv) = walking(&dir, "2.png", walk, &cache);
        drv.until(&mut w, 20, |w| w.ready());
        step(&mut drv, &mut w, Key::ArrowRight);
        assert_eq!(name(&w), "3.png");
        step(&mut drv, &mut w, Key::ArrowRight);
        assert_eq!(name(&w), "1.png");
        assert!(
            drv.text_starting_with("40×40").is_some(),
            "the image read whole"
        );
    }

    // ---- the media window of its own: `<` / `>` and a dropped file (17 §5) ----

    use crate::gui::media::{fixtures, Fresh};
    use crate::gui::playback::{Recorder, Sink};
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::SeqCst};

    /// 2 s of `w`×`h` at 30 fps (FFV1) with a tone, at `path`.
    fn clip(tools: &crate::ffmpeg::Tools, path: &str, (w, h): (u32, u32)) {
        let picture = format!("testsrc2=size={w}x{h}:rate=30:duration=2");
        let args = [
            "-f",
            "lavfi",
            "-i",
            &picture,
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=2",
            "-c:v",
            "ffv1",
            "-c:a",
            "pcm_s16le",
        ];
        fixtures::make(tools, &args, Path::new(path));
    }

    /// A folder `clips` of two videos and a sound with an image and a text file between them, in
    /// the list's order a.mkv, b.png, c.txt, d.mkv, e.wav — and a video in another folder,
    /// `other/z.mkv`: the clips folder's path, canonical. `None` without ffmpeg.
    fn clips() -> Option<(tempfile::TempDir, String)> {
        let tools = fixtures::tools()?;
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        let dir = root.join("clips");
        std::fs::create_dir(&dir).unwrap();
        let dir = dir.to_str().unwrap().to_string();
        clip(&tools, &format!("{dir}/a.mkv"), (160, 90));
        image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3]))
            .save(format!("{dir}/b.png"))
            .unwrap();
        std::fs::write(format!("{dir}/c.txt"), "between the clips\n").unwrap();
        clip(&tools, &format!("{dir}/d.mkv"), (128, 72));
        fixtures::tone(&tools, Path::new(&format!("{dir}/e.wav")), 2);
        std::fs::create_dir(root.join("other")).unwrap();
        clip(&tools, root.join("other/z.mkv").to_str().unwrap(), (96, 54));
        Some((tmp, dir))
    }

    /// The media window of its own on `abs`, made as `open` makes it, walking with `walk` (given
    /// `fresh`, as `open` gives it).
    fn media_walking(abs: &str, walk: Walk, fresh: &Fresh, cache: &Path) -> (Walking, Settles) {
        let (origin, probed) = crate::gui::media::read_local(abs).unwrap();
        let first = crate::gui::media::walked(origin, probed, cache, fresh);
        let walk = walk.with_media(fresh.clone());
        Walking::new(first.window, abs.to_string(), walk, first.settle)
    }

    /// A volume of a test's own (17 §5 keeps the volume for the run: tests run at once).
    fn own_volume() -> &'static AtomicU32 {
        Box::leak(Box::new(AtomicU32::new(100)))
    }

    /// `c` typed as a terminal or an input method gives it: its text alone.
    fn typed(drv: &mut Driver, w: &mut Walking, c: &str) {
        drv.frame(w, vec![egui::Event::Text(c.into())], Modifiers::NONE);
    }

    /// Whether a text on screen holds `said`.
    fn says(drv: &Driver, said: &str) -> bool {
        drv.texts().into_iter().any(|(_, _, t)| t.contains(said))
    }

    /// One `c`, then passes until the file it opened is ready.
    fn media_step(drv: &mut Driver, w: &mut Walking, c: &str) {
        typed(drv, w, c);
        drv.until(w, 30, |w| w.pending.is_none() && w.ready());
    }

    /// 17 §5 in a window of its own: from a.mkv, `>` `>` `>` visit d.mkv, e.wav and a.mkv again
    /// (the image and the text skipped, around the end); `<` from a.mkv is e.wav. The title
    /// follows; the speed and the mute carry to every file, full screen to the next video (a
    /// sound has none); every window plays to the test's output, never a device.
    #[test]
    fn media_steps_walk_the_folder_in_a_window_of_its_own() {
        let Some((tmp, dir)) = clips() else {
            return;
        };
        let cache = tmp.path().join("cache");
        let rec = Recorder::new();
        let fresh = Fresh::with(Sink::Recording(rec), own_volume(), None);
        let walk = Walk::local_media(cache.clone(), Hooks::default());
        let (mut w, settles) = media_walking(&format!("{dir}/a.mkv"), walk, &fresh, &cache);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 30, |w| w.ready());
        typed(&mut drv, &mut w, "}");
        drv.key(&mut w, Key::M, Modifiers::SHIFT);
        drv.key(&mut w, Key::F, Modifiers::NONE);
        drv.take_viewport_commands();
        let played = Some(crate::gui::Played {
            speed: 2.0,
            muted: true,
        });
        let mut seen = Vec::new();
        for _ in 0..3 {
            media_step(&mut drv, &mut w, ">");
            let kept = w.current.kept();
            seen.push((name(&w).to_string(), kept.full, kept.played));
        }
        assert_eq!(
            seen,
            [
                ("d.mkv".to_string(), true, played),
                ("e.wav".to_string(), false, played),
                ("a.mkv".to_string(), false, played),
            ]
        );
        media_step(&mut drv, &mut w, "<");
        assert_eq!(name(&w), "e.wav");
        let titled = (drv.take_viewport_commands().into_iter())
            .any(|c| matches!(c, egui::ViewportCommand::Title(t) if t.ends_with("/clips/e.wav")));
        assert!(titled, "the title follows the file");
        // It plays to the walk's output: the recorder's, not a device.
        let opens = rec.opens.load(SeqCst);
        drv.key(&mut w, Key::Space, Modifiers::NONE);
        assert_eq!(rec.opens.load(SeqCst), opens + 1, "the test's output");
        drv.key(&mut w, Key::Space, Modifiers::NONE);
        assert!(!drv.window_closed);
        drop(w);
        let _ = settle_all(&settles, true);
    }

    /// A6 (17 §7): over SFTP (this machine's `sftp-server`) the folder is listed through the
    /// file's own host — one connection for the listing at the first step, one for each file's
    /// stream — never on this machine; the window reads each file where it is.
    #[test]
    fn media_steps_walk_a_remote_folder_through_its_host() {
        if SftpRemote::local_server().is_none() {
            assert!(
                std::env::var_os("SOPEN_REQUIRE_SFTP_SERVER").is_none(),
                "SOPEN_REQUIRE_SFTP_SERVER is set but there is no sftp-server"
            );
            return;
        }
        let Some((tmp, dir)) = clips() else {
            return;
        };
        let cache = tmp.path().join("cache");
        let dials = Arc::new(AtomicUsize::new(0));
        let counted = dials.clone();
        let dial: super::super::super::browser::Connect = Arc::new(move || {
            counted.fetch_add(1, SeqCst);
            let server = SftpRemote::local_server().expect("sftp-server");
            Ok(Box::new(server) as Box<dyn RemoteFs + Send>)
        });
        let fresh = Fresh::with(Sink::Null, own_volume(), None);
        let abs = format!("{dir}/d.mkv");
        let (origin, probed) = crate::gui::media::read_remote(&dial, "box", &abs).unwrap();
        assert_eq!(
            origin.display(),
            format!("box:{abs}"),
            "a stream of the host's"
        );
        let first = crate::gui::media::walked(origin, probed, &cache, &fresh);
        let walk = Walk::remote_media(dial.clone(), "box".to_string(), cache, Hooks::default());
        let walk = walk.with_media(fresh);
        let (mut w, _settles) = Walking::new(first.window, abs, walk, first.settle);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 30, |w| w.ready());
        let before = dials.load(SeqCst);
        media_step(&mut drv, &mut w, ">");
        assert_eq!(name(&w), "e.wav");
        assert_eq!(
            dials.load(SeqCst),
            before + 2,
            "listed, then read, through the host"
        );
        media_step(&mut drv, &mut w, ">");
        assert_eq!(name(&w), "a.mkv");
        assert_eq!(
            dials.load(SeqCst),
            before + 3,
            "the listing kept; read through the host"
        );
        assert!(
            drv.text_starting_with("160×90").is_some(),
            "a.mkv on screen"
        );
    }

    /// A file dropped on the media window of its own (17 §5): a video or a sound replaces the
    /// one on screen — its unsaved edits asking first (Cancel stays, Discard goes on) — and `<` /
    /// `>` then walk the dropped file's folder; anything else is said on the status row.
    #[test]
    fn a_dropped_file_replaces_the_media_windows_file() {
        let Some((tmp, dir)) = clips() else {
            return;
        };
        let cache = tmp.path().join("cache");
        let fresh = Fresh::with(Sink::Null, own_volume(), None);
        let walk = Walk::local_media(cache.clone(), Hooks::default());
        let (mut w, _settles) = media_walking(&format!("{dir}/a.mkv"), walk, &fresh, &cache);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 30, |w| w.ready());
        drv.drop_file(&mut w, Path::new(&format!("{dir}/c.txt")));
        until_said(&mut drv, &mut w, NOT_MEDIA);
        assert_eq!(name(&w), "a.mkv");
        // An edit: a piece removed (Right, I, Right, O... the selection then Delete).
        for key in [Key::I, Key::ArrowRight, Key::O, Key::Delete] {
            drv.key(&mut w, key, Modifiers::NONE);
        }
        assert_eq!(w.current.hold(), crate::views::Hold::Unsaved, "an edit");
        drv.drop_file(&mut w, Path::new(&format!("{dir}/e.wav")));
        until_labelled(&mut drv, &mut w, "Discard");
        drv.click_text(&mut w, "Cancel");
        drv.until(&mut w, 30, |w| w.after.is_none());
        assert_eq!(name(&w), "a.mkv", "Cancel stays");
        assert_eq!(
            w.current.hold(),
            crate::views::Hold::Unsaved,
            "its edits kept"
        );
        drv.drop_file(&mut w, Path::new(&format!("{dir}/e.wav")));
        until_labelled(&mut drv, &mut w, "Discard");
        drv.click_text(&mut w, "Discard");
        drv.until(&mut w, 30, |w| name(w) == "e.wav" && w.ready());
        // A file of another folder: the walk goes on there.
        let other = format!("{}/z.mkv", dir.replace("/clips", "/other"));
        drv.drop_file(&mut w, Path::new(&other));
        drv.until(&mut w, 30, |w| w.abs == other && w.ready());
        typed(&mut drv, &mut w, ">");
        // The other folder's one video: no other there.
        until_said(&mut drv, &mut w, crate::gui::browser::NO_OTHER_MEDIA);
        assert!(w.listed.is_some() && !drv.window_closed);
    }

    /// A file dropped on a remote file's window is this machine's: the walk goes on in its folder
    /// here — listed here, no connection to the host made for it.
    #[test]
    fn a_dropped_file_on_a_remote_walk_walks_this_machine() {
        let Some((tmp, dir)) = clips() else {
            return;
        };
        let cache = tmp.path().join("cache");
        let dials = Arc::new(AtomicUsize::new(0));
        let counted = dials.clone();
        let dial: super::super::super::browser::Connect = Arc::new(move || {
            counted.fetch_add(1, SeqCst);
            anyhow::bail!("no host in this test")
        });
        let fresh = Fresh::with(Sink::Null, own_volume(), None);
        let walk = Walk::remote_media(dial, "box".to_string(), cache.clone(), Hooks::default());
        let (mut w, _settles) = media_walking(&format!("{dir}/a.mkv"), walk, &fresh, &cache);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 30, |w| w.ready());
        drv.drop_file(&mut w, Path::new(&format!("{dir}/d.mkv")));
        drv.until(&mut w, 30, |w| name(w) == "d.mkv" && w.ready());
        media_step(&mut drv, &mut w, ">");
        assert_eq!(name(&w), "e.wav");
        assert_eq!(dials.load(SeqCst), 0, "nothing asked of the host");
    }

    /// A folder of a good video, `b.mkv` that does not probe (its bytes are text), `c.mkv` that
    /// probes but none of whose frames decode (cut short after its header) and a good `d.mkv`:
    /// its path, canonical. `None` without ffmpeg.
    fn with_bad_ones() -> Option<(tempfile::TempDir, String)> {
        let tools = fixtures::tools()?;
        let tmp = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(tmp.path()).unwrap().join("clips");
        std::fs::create_dir(&dir).unwrap();
        let dir = dir.to_str().unwrap().to_string();
        clip(&tools, &format!("{dir}/a.mkv"), (160, 90));
        std::fs::write(format!("{dir}/b.mkv"), "not a video at all\n").unwrap();
        clip(&tools, &format!("{dir}/c.mkv"), (128, 72));
        // The header alone: ffprobe reads a 128×72 video of 2 s, no frame decodes.
        let whole = std::fs::read(format!("{dir}/c.mkv")).unwrap();
        std::fs::write(format!("{dir}/c.mkv"), &whole[..1500]).unwrap();
        clip(&tools, &format!("{dir}/d.mkv"), (96, 54));
        Some((tmp, dir))
    }

    /// Passes until `said` is on screen or the window has closed.
    fn until_said(drv: &mut Driver, w: &mut Walking, said: &str) {
        until_shown(drv, w, said, |drv| says(drv, said));
        assert!(!drv.window_closed, "{said}: the window closed instead");
    }

    /// Passes until `shown` holds of what the last pass painted, or the window has closed — at
    /// most the hang's ceiling, whose panic says what the last pass showed ([`seen`]); a caller
    /// that waits for something on screen asserts the window is still there after it
    /// ([`until_said`], [`until_labelled`]). A prompt is painted invisibly in the first pass it
    /// is drawn in (egui sizes a new area first), and a line comes a pass after what asks for it:
    /// never a fixed count of passes after a key or a drop.
    fn until_shown(drv: &mut Driver, w: &mut Walking, what: &str, shown: impl Fn(&Driver) -> bool) {
        let began = std::time::Instant::now();
        while !shown(drv) && !drv.window_closed {
            assert!(
                began.elapsed() < crate::gui::testkit::HANG,
                "{what} never on screen: {}",
                seen(drv, w)
            );
            drv.idle(w, 1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// What a wait that never ended saw, for its panic — one failure on a runner its own
    /// diagnosis: the distinct texts the last pass drew, the first 40 (one that runs out of its
    /// clip, which [`Driver::find_text`] does not count, marked), and the walk's state.
    fn seen(drv: &Driver, w: &Walking) -> String {
        const SHOWN: usize = 40;
        let mut texts: Vec<String> = Vec::new();
        for (rect, clip, text) in drv.texts() {
            let cut = match clip.expand(0.5).contains_rect(rect) {
                true => "",
                false => " (cut by its clip)",
            };
            let text = format!("{text:?}{cut}");
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
        let more = texts.len().saturating_sub(SHOWN);
        texts.truncate(SHOWN);
        let drew = match (texts.is_empty(), more) {
            (true, _) => "nothing".to_string(),
            (false, 0) => texts.join(", "),
            (false, more) => format!("{} and {more} more", texts.join(", ")),
        };
        let after = match &w.after {
            None => "none".to_string(),
            Some(After::File(path, dropped)) => format!("the file {path} (dropped: {dropped})"),
            Some(After::Folder) => "the folder".to_string(),
        };
        format!(
            "the last pass drew {drew}; ready: {}, pending: {}, browser: {}, after: {after}, \
             window closed: {}",
            w.ready(),
            w.pending.is_some(),
            w.browser.is_some(),
            drv.window_closed
        )
    }

    /// [`until_shown`] for the control labelled `label` (a prompt's button).
    fn until_labelled(drv: &mut Driver, w: &mut Walking, label: &str) {
        until_shown(drv, w, label, |drv| drv.find_text(label).is_some());
        assert!(!drv.window_closed, "{label}: the window closed instead");
    }

    /// [`until_labelled`] for the image window's toolbar row its first pass does not show whole:
    /// that pass lays its bars out, and the picture's place moves after it — where a drag aims.
    fn until_laid_out(drv: &mut Driver, w: &mut Walking) {
        until_labelled(drv, w, "Background");
    }

    /// Passes until the window has closed, at most the hang's ceiling.
    fn until_closed(drv: &mut Driver, w: &mut Walking) {
        until_shown(drv, w, "the close", |_| false);
        assert!(drv.window_closed, "closed");
    }

    /// 08 §4a, 17 §5: a file a step reached that probes but cannot be shown after all (none of
    /// its frames decode) says why in place — the window stays, `<` / `>` step on from it, and its
    /// failure is not the run's — where the file the window opened on ends the window as before.
    #[test]
    fn a_stepped_file_that_does_not_decode_is_said_in_place() {
        let Some((tmp, dir)) = with_bad_ones() else {
            return;
        };
        let cache = tmp.path().join("cache");
        let fresh = Fresh::with(Sink::Null, own_volume(), None);
        let walk = Walk::local_media(cache.clone(), Hooks::default());
        let (mut w, settles) = media_walking(&format!("{dir}/d.mkv"), walk, &fresh, &cache);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 30, |w| w.ready());
        // d → a → b (no probe: said in place) → c.
        media_step(&mut drv, &mut w, ">");
        media_step(&mut drv, &mut w, ">");
        assert_eq!(name(&w), "b.mkv");
        typed(&mut drv, &mut w, ">");
        drv.until(&mut w, 30, |w| w.pending.is_none() && name(w) == "c.mkv");
        until_said(&mut drv, &mut w, "/clips/c.mkv: ");
        assert!(!drv.window_closed, "the window stays");
        assert_eq!(name(&w), "c.mkv");
        assert_eq!(
            drv.refused_closes, 1,
            "it probed, its window asked to close: the walk kept the window"
        );
        assert!(w.current.failure().is_none(), "said in place");
        media_step(&mut drv, &mut w, ">");
        assert_eq!(name(&w), "d.mkv", "and > steps on");
        until_shown(&mut drv, &mut w, "d.mkv", |drv| {
            drv.text_starting_with("96×54").is_some()
        });
        assert!(!drv.window_closed, "d.mkv: the window closed instead");
        // Back to it, and a real close there (Cmd/Ctrl+W, as the close button): the window closes
        // — the walk keeps a window only from its own file's failure, never from a close.
        typed(&mut drv, &mut w, "<");
        drv.until(&mut w, 30, |w| w.pending.is_none() && name(w) == "c.mkv");
        until_said(&mut drv, &mut w, "/clips/c.mkv: ");
        assert_eq!((drv.refused_closes, drv.window_closed), (2, false));
        drv.key(&mut w, Key::W, crate::gui::testkit::command(false));
        until_closed(&mut drv, &mut w);
        assert_eq!(drv.refused_closes, 2, "not refused");
        drop(w);
        let outcome = settle_all(&settles, true);
        assert_eq!(outcome.failed, None, "not the run's failure");
        // The file the window opened on: as before, its failure ends the window (`open` makes
        // that one with a settle of its own, which keeps the failure for the run).
        let walk = Walk::local_media(cache.clone(), Hooks::default());
        let (mut w, _settles) = media_walking(&format!("{dir}/c.mkv"), walk, &fresh, &cache);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        let began = std::time::Instant::now();
        while !drv.window_closed {
            assert!(began.elapsed() < crate::gui::testkit::HANG, "never closed");
            drv.idle(&mut w, 1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The speed and the mute carry across a file that cannot be shown (17 §5): muted and at 2×,
    /// `>` to a file that does not probe, then to one that does not decode, then to a good one —
    /// still muted, still 2×.
    #[test]
    fn the_speed_and_the_mute_carry_across_a_broken_file() {
        let Some((tmp, dir)) = with_bad_ones() else {
            return;
        };
        let cache = tmp.path().join("cache");
        let fresh = Fresh::with(Sink::Null, own_volume(), None);
        let walk = Walk::local_media(cache.clone(), Hooks::default());
        let (mut w, _settles) = media_walking(&format!("{dir}/a.mkv"), walk, &fresh, &cache);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 30, |w| w.ready());
        typed(&mut drv, &mut w, "}");
        drv.key(&mut w, Key::M, Modifiers::SHIFT);
        let played = Some(crate::gui::Played {
            speed: 2.0,
            muted: true,
        });
        media_step(&mut drv, &mut w, ">");
        assert_eq!((name(&w), w.current.kept().played), ("b.mkv", played));
        typed(&mut drv, &mut w, ">");
        drv.until(&mut w, 30, |w| w.pending.is_none() && name(w) == "c.mkv");
        until_said(&mut drv, &mut w, "/clips/c.mkv: ");
        assert_eq!(w.current.kept().played, played, "across the late failure");
        media_step(&mut drv, &mut w, ">");
        assert_eq!((name(&w), w.current.kept().played), ("d.mkv", played));
        assert!(!drv.window_closed);
    }

    /// A drop answered Cancel is not carried out later (17 §5): with the edit undone, the next
    /// close the window is asked for closes it on the file it shows — it does not open the
    /// dropped one.
    #[test]
    fn a_drop_cancelled_is_not_carried_out_by_a_later_close() {
        let Some((tmp, dir)) = clips() else {
            return;
        };
        let cache = tmp.path().join("cache");
        let fresh = Fresh::with(Sink::Null, own_volume(), None);
        let walk = Walk::local_media(cache.clone(), Hooks::default());
        let (mut w, _settles) = media_walking(&format!("{dir}/a.mkv"), walk, &fresh, &cache);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 30, |w| w.ready());
        for key in [Key::I, Key::ArrowRight, Key::O, Key::Delete] {
            drv.key(&mut w, key, Modifiers::NONE);
        }
        drv.drop_file(&mut w, Path::new(&format!("{dir}/e.wav")));
        until_labelled(&mut drv, &mut w, "Discard");
        drv.click_text(&mut w, "Cancel");
        drv.until(&mut w, 30, |w| w.after.is_none());
        drv.key(&mut w, Key::Z, crate::gui::testkit::command(false));
        assert_eq!(w.current.hold(), crate::views::Hold::Clean, "undone");
        drv.key(&mut w, Key::W, crate::gui::testkit::command(false));
        // (Its journal is written first: the close waits for it.)
        let began = std::time::Instant::now();
        while !drv.window_closed && w.pending.is_none() {
            assert!(began.elapsed() < crate::gui::testkit::HANG, "never closed");
            drv.idle(&mut w, 1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(drv.window_closed, "closed");
        assert_eq!(name(&w), "a.mkv", "never the dropped file");
        assert!(w.pending.is_none());
    }

    /// PL-tracks (17 §5): the stream `#` chose is the window's, not carried by `>` — the next
    /// file, one stream of its own, plays its first pick (its tone heard; a second stream's
    /// `-map 0:a:1` would match nothing there) and its row names no stream.
    #[test]
    fn the_next_file_plays_its_first_pick_after_hash() {
        let Some(tools) = fixtures::tools() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(tmp.path()).unwrap().join("pl");
        std::fs::create_dir(&dir).unwrap();
        let tone = fixtures::Tone::of;
        let two = [tone(440, 2, true), tone(880, 2, false)];
        fixtures::tracks(&tools, &dir.join("a.mkv"), 4, true, &two);
        fixtures::tracks(&tools, &dir.join("b.mkv"), 4, true, &[tone(660, 2, true)]);
        let cache = tmp.path().join("cache");
        let rec = Recorder::new();
        let fresh = Fresh::with(Sink::Recording(rec), own_volume(), None);
        let walk = Walk::local_media(cache.clone(), Hooks::default());
        let a = dir.join("a.mkv");
        let (mut w, _settles) = media_walking(a.to_str().unwrap(), walk, &fresh, &cache);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 30, |w| w.ready());
        typed(&mut drv, &mut w, "#");
        until_said(&mut drv, &mut w, "audio 2/2");
        media_step(&mut drv, &mut w, ">");
        assert_eq!(name(&w), "b.mkv");
        drv.key(&mut w, Key::Space, Modifiers::NONE);
        let from = rec.written();
        drv.until(&mut w, 20, |_| rec.written() >= from + 19_200);
        let heard = fixtures::tone_hz(&rec.since(from));
        assert!((heard - 660.0).abs() < 40.0, "its own stream: {heard} Hz");
        assert!(!says(&drv, "audio 2/"), "no stream named");
    }

    // ---- Esc opens the folder (M40-esc) ----

    /// What a walk asked its browser maker: each folder, whether on this machine, and the
    /// thread it was made on.
    type Asked = Arc<Mutex<Vec<(String, bool, std::thread::ThreadId)>>>;

    /// The browser's start on `dir` on this machine, as `main.rs` makes one, with no editor.
    fn start_on(dir: &str, cache: &Path) -> crate::gui::browser::Start {
        let connect: crate::gui::browser::Connect =
            Arc::new(|| Ok(Box::new(LocalFs::new()) as Box<dyn RemoteFs + Send>));
        crate::gui::browser::Start {
            fs: Box::new(LocalFs::new()),
            connect,
            label: None,
            destination: None,
            abs: dir.to_string(),
            cache: cache.to_path_buf(),
            state_dir: cache.join("state"),
            launch: Arc::new(|abs: &str, _| Ok(format!("opened {abs}"))),
            git: None,
        }
    }

    /// A browser maker on this machine whatever host it is asked for, and what it was asked.
    fn folder_maker(cache: &Path) -> (Folder, Asked) {
        let asked: Asked = Arc::default();
        let (seen, cache) = (asked.clone(), cache.to_path_buf());
        let folder: Folder = Arc::new(move |dir: &str, here: bool| {
            let thread = std::thread::current().id();
            seen.lock().unwrap().push((dir.to_string(), here, thread));
            Ok(start_on(dir, &cache))
        });
        (folder, asked)
    }

    /// What the maker was asked: each folder and whether on this machine.
    fn folders(asked: &Asked) -> Vec<(String, bool)> {
        let asked = asked.lock().unwrap();
        asked
            .iter()
            .map(|(dir, here, _)| (dir.clone(), *here))
            .collect()
    }

    /// Passes until the window is the browser, listed and settled.
    fn until_browsing(drv: &mut Driver, w: &mut Walking) {
        drv.until(w, 30, |w| w.browser.is_some() && w.ready());
    }

    /// The browser's active folder, the entry under its bar, and whether a viewer is open in it.
    fn browsing(w: &Walking) -> (String, Option<String>, bool) {
        w.browsing().expect("the browser")
    }

    /// One plain Esc, then two passes: the window is still the file, nothing asked of the maker.
    fn esc_stays(drv: &mut Driver, w: &mut Walking, asked: &Asked, why: &str) {
        drv.key(w, Key::Escape, Modifiers::NONE);
        drv.idle(w, 2);
        assert!(
            w.browser.is_none() && w.pending.is_none(),
            "{why}: the file stays"
        );
        assert!(folders(asked).is_empty(), "{why}: no folder asked for");
    }

    /// M40-esc in the image window of its own: Esc leaves full screen first, closes the key help
    /// first and clears a rectangle first; with nothing else to do it turns the window into the
    /// browser on the image's folder on this machine — its start made on a worker — the bar on
    /// the image (listed, not opened), titled after the folder; the list's Esc is the browser's.
    #[test]
    fn esc_with_nothing_else_to_do_opens_the_images_folder() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let (maker, asked) = folder_maker(&cache);
        let walk = Walk::local(cache.clone(), Hooks::default()).with_folder(Some(maker));
        let (mut w, settles, mut drv) = walking(&dir, "2.png", walk, &cache);
        drv.until(&mut w, 20, |w| w.ready());
        drv.key(&mut w, Key::F, Modifiers::NONE);
        assert!(w.full_screen());
        esc_stays(&mut drv, &mut w, &asked, "full screen");
        assert!(!w.full_screen(), "full screen left");
        drv.key(&mut w, Key::F1, Modifiers::NONE);
        assert!(crate::gui::help::is_open(&drv.ctx), "the key help");
        esc_stays(&mut drv, &mut w, &asked, "the key help");
        assert!(!crate::gui::help::is_open(&drv.ctx), "the help closed");
        let picture = *drv.pictures().first().expect("the picture");
        let (a, b) = (picture.left_top() + Vec2::splat(3.0), picture.center());
        drv.drag(&mut w, PointerButton::Primary, a, b);
        esc_stays(&mut drv, &mut w, &asked, "the rectangle");
        drv.take_viewport_commands();
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_browsing(&mut drv, &mut w);
        assert_eq!(
            browsing(&w),
            (dir.clone(), Some("2.png".to_string()), false)
        );
        assert_eq!(folders(&asked), [(dir.clone(), true)]);
        let thread = asked.lock().unwrap()[0].2;
        assert_ne!(thread, std::thread::current().id(), "made on a worker");
        let titled = (drv.take_viewport_commands().into_iter())
            .any(|c| matches!(c, egui::ViewportCommand::Title(t) if t == dir));
        assert!(titled, "titled after the folder");
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        drv.idle(&mut w, 2);
        assert!(w.browser.is_some() && !drv.window_closed, "the list's Esc");
        assert_eq!(folders(&asked).len(), 1);
        drop(w);
        let _ = settle_all(&settles, true);
    }

    /// M40-esc after ← / →: the folder opened is the stepped-to image's, the bar on it.
    #[test]
    fn esc_after_a_step_puts_the_bar_on_the_image_on_screen() {
        for (key, landed) in [(Key::ArrowRight, "3.png"), (Key::ArrowLeft, "1.png")] {
            let (tmp, dir) = folder();
            let cache = tmp.path().join("cache");
            let (maker, asked) = folder_maker(&cache);
            let walk = Walk::local(cache.clone(), Hooks::default()).with_folder(Some(maker));
            let (mut w, _settles, mut drv) = walking(&dir, "2.png", walk, &cache);
            drv.until(&mut w, 20, |w| w.ready());
            step(&mut drv, &mut w, key);
            assert_eq!(name(&w), landed);
            drv.key(&mut w, Key::Escape, Modifiers::NONE);
            until_browsing(&mut drv, &mut w);
            let bar = Some(landed.to_string());
            assert_eq!(browsing(&w), (dir.clone(), bar, false), "{key:?}");
            assert_eq!(folders(&asked), [(dir.clone(), true)]);
        }
    }

    /// M40-esc with an edit: Esc asks the close prompt; Esc there is the prompt's, Cancel stays
    /// on the image with its edit; Discard goes on to the folder, the file as it was.
    #[test]
    fn esc_on_an_edited_image_asks_its_close_prompt_first() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let (maker, asked) = folder_maker(&cache);
        let walk = Walk::local(cache.clone(), Hooks::default()).with_folder(Some(maker));
        let (mut w, _settles, mut drv) = walking(&dir, "1.png", walk, &cache);
        drv.until(&mut w, 20, |w| w.ready());
        until_laid_out(&mut drv, &mut w);
        let picture = *drv.pictures().first().expect("the picture");
        let (a, b) = (picture.left_top() + Vec2::splat(3.0), picture.center());
        drv.drag(&mut w, PointerButton::Primary, a, b);
        drv.key(&mut w, Key::C, Modifiers::NONE);
        drv.until(&mut w, 20, |w| w.ready());
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_labelled(&mut drv, &mut w, "Discard");
        assert!(
            matches!(w.after, Some(After::Folder)),
            "the folder waits on it"
        );
        esc_stays(&mut drv, &mut w, &asked, "the prompt's Esc");
        assert!(drv.find_text("Discard").is_none() && w.after.is_none());
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_labelled(&mut drv, &mut w, "Discard");
        drv.click_text(&mut w, "Cancel");
        drv.idle(&mut w, 2);
        assert!(w.browser.is_none() && w.pending.is_none() && w.after.is_none());
        assert_eq!(
            w.current.hold(),
            crate::views::Hold::Unsaved,
            "Cancel stays"
        );
        assert!(folders(&asked).is_empty());
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_labelled(&mut drv, &mut w, "Discard");
        drv.click_text(&mut w, "Discard");
        until_browsing(&mut drv, &mut w);
        assert_eq!(
            browsing(&w),
            (dir.clone(), Some("1.png".to_string()), false)
        );
        assert!(!drv.window_closed, "the window stays");
        let kept = image::open(format!("{dir}/1.png")).unwrap();
        assert_eq!(kept.width(), 40, "Discard: the file as it was");
    }

    /// M40-esc: an Esc that takes the keyboard from a text field (the block size) is the
    /// field's; the next opens the folder.
    #[test]
    fn esc_leaving_a_text_field_is_the_fields() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let (maker, asked) = folder_maker(&cache);
        let walk = Walk::local(cache.clone(), Hooks::default()).with_folder(Some(maker));
        let (mut w, _settles, mut drv) = walking(&dir, "1.png", walk, &cache);
        drv.until(&mut w, 20, |w| w.ready());
        until_labelled(&mut drv, &mut w, "16");
        drv.click_text(&mut w, "16");
        assert!(drv.ctx.text_edit_focused(), "editing the block size");
        esc_stays(&mut drv, &mut w, &asked, "the field");
        assert!(!drv.ctx.text_edit_focused(), "the field let go");
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_browsing(&mut drv, &mut w);
        assert_eq!(
            browsing(&w),
            (dir.clone(), Some("1.png".to_string()), false)
        );
    }

    /// M40-esc on a local image asking about its memory (06 §7.3, still loading): the line says
    /// Esc opens the folder, and it does — the window the folder's preview of the image, still
    /// asking nothing as a preview; and where the line's Hex view (H) was taken, the hex view's
    /// last Esc opens the folder too, the hex window gone with its loader.
    #[test]
    fn esc_at_the_memory_line_and_in_its_hex_view_opens_the_folder() {
        for hex in [false, true] {
            let (tmp, dir) = folder();
            let cache = tmp.path().join("cache");
            let (maker, asked) = folder_maker(&cache);
            let abs = format!("{dir}/1.png");
            let bytes = std::fs::read(&abs).unwrap();
            let mut fs = LocalFs::new();
            let at = fs.stat(&abs).unwrap();
            let origin = Origin::new(Box::new(fs), None, None, abs, at);
            let file = ImageFile::new(origin, bytes, &cache);
            let window = asking(file, &Hooks::default(), Vec::new(), 1).unwrap();
            let load = Arc::downgrade(&window.load);
            let walk = Walk::local(cache.clone(), Hooks::default()).with_folder(Some(maker));
            let OwnHost { window, .. } = own_host(window, &Hooks::default(), Some(walk));
            let Own::Walking(w) = window else {
                panic!("a local file's window of its own walks its folder");
            };
            let mut w = *w;
            let mut drv = Driver::new(900.0, 600.0);
            drv.as_shell();
            until_said(
                &mut drv,
                &mut w,
                "Continue (Enter) · Hex view (H) · Folder (Esc)",
            );
            if hex {
                drv.key(&mut w, Key::H, Modifiers::NONE);
                // The hex view's first row: the PNG's bytes after its first.
                until_shown(&mut drv, &mut w, "the hex view", |drv| {
                    drv.find_text("50 4E 47 0D 0A 1A 0A").is_some()
                });
                // Its Go to field's Esc is the field's (Cmd/Ctrl+G gives it the keyboard).
                drv.key(&mut w, Key::G, crate::gui::testkit::command(false));
                drv.idle(&mut w, 1);
                assert!(drv.ctx.text_edit_focused(), "Go to has the typing");
                esc_stays(&mut drv, &mut w, &asked, "the Go to field");
                assert!(!drv.ctx.text_edit_focused(), "Go to let go");
            }
            drv.key(&mut w, Key::Escape, Modifiers::NONE);
            until_browsing(&mut drv, &mut w);
            let bar = Some("1.png".to_string());
            assert_eq!(browsing(&w), (dir.clone(), bar, false), "hex: {hex}");
            assert_eq!(folders(&asked), [(dir.clone(), true)], "hex: {hex}");
            assert!(!drv.window_closed);
            match hex {
                false => {
                    drv.until(&mut w, 30, |w| {
                        w.browser.as_ref().is_some_and(|b| b.preview_shown())
                    });
                    assert!(load.upgrade().is_some(), "the preview is the window");
                }
                true => assert!(load.upgrade().is_none(), "the loader is gone"),
            }
        }
    }

    /// M40-esc over SFTP (this machine's `sftp-server`): Esc on a remote video opens its folder
    /// on its host through a start made on a worker — `connecting…` said meanwhile, the window
    /// still drawn and the video's stream still held — and once the browser has its own
    /// connection the video and its stream are let go: no session of the walk's is left. A
    /// video is not handed to the browser's preview (M40-esc's brief): what the preview reads of
    /// it again is measured on the browser's own metered connections and printed.
    #[test]
    fn esc_on_a_remote_file_connects_on_a_worker_and_lets_its_stream_go() {
        if SftpRemote::local_server().is_none() {
            assert!(
                std::env::var_os("SOPEN_REQUIRE_SFTP_SERVER").is_none(),
                "SOPEN_REQUIRE_SFTP_SERVER is set but there is no sftp-server"
            );
            return;
        }
        for name in ["d.mkv", "e.wav"] {
            esc_on_a_remote_media_file(name);
        }
    }

    /// [`esc_on_a_remote_file_connects_on_a_worker_and_lets_its_stream_go`] on `name` of
    /// [`clips`].
    fn esc_on_a_remote_media_file(name: &str) {
        let Some((tmp, dir)) = clips() else {
            return;
        };
        let cache = tmp.path().join("cache");
        let meter = crate::gui::testkit::Meter::new(u64::MAX, u64::MAX);
        let dial = meter.connect(|| {
            let server = SftpRemote::local_server().expect("sftp-server");
            Ok(Box::new(server) as Box<dyn RemoteFs + Send>)
        });
        // The browser's start, on a connection of its own, waits for the test's word.
        let (go, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let asked: Asked = Arc::default();
        let (seen, browser_cache) = (asked.clone(), cache.clone());
        let browsed = crate::gui::testkit::Meter::new(u64::MAX, u64::MAX);
        let server = browsed.connect(|| {
            let server = SftpRemote::local_server().expect("sftp-server");
            Ok(Box::new(server) as Box<dyn RemoteFs + Send>)
        });
        let maker: Folder = Arc::new(move |folder: &str, here: bool| {
            let thread = std::thread::current().id();
            seen.lock()
                .unwrap()
                .push((folder.to_string(), here, thread));
            let _ = gate.lock().unwrap().recv();
            let mut start = start_on(folder, &browser_cache);
            start.fs = server()?;
            start.connect = server.clone();
            start.label = Some("box".to_string());
            Ok(start)
        });
        let fresh = Fresh::with(Sink::Null, own_volume(), None);
        let abs = format!("{dir}/{name}");
        let (origin, probed) = crate::gui::media::read_remote(&dial, "box", &abs).unwrap();
        let first = crate::gui::media::walked(origin, probed, &cache, &fresh);
        let walk = Walk::remote_media(dial, "box".to_string(), cache, Hooks::default());
        let walk = walk.with_media(fresh).with_folder(Some(maker));
        let (mut w, settles) = Walking::new(first.window, abs.clone(), walk, first.settle);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 30, |w| w.ready());
        let held = meter.live.load(SeqCst);
        assert!(held >= 1, "the file's stream: {held}");
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_said(&mut drv, &mut w, &format!("box:{dir}: connecting…"));
        drv.idle(&mut w, 3);
        assert!(
            w.browser.is_none(),
            "the start is not made on the window's pass"
        );
        assert_eq!(
            meter.live.load(SeqCst),
            held,
            "held until the browser has its own"
        );
        go.send(()).unwrap();
        until_browsing(&mut drv, &mut w);
        assert_eq!(browsing(&w), (dir.clone(), Some(name.to_string()), false));
        assert_eq!(folders(&asked), [(dir.clone(), false)], "on the host");
        assert_ne!(asked.lock().unwrap()[0].2, std::thread::current().id());
        let began = std::time::Instant::now();
        while meter.live.load(SeqCst) != 0 {
            assert!(
                began.elapsed() < crate::gui::testkit::HANG,
                "the stream kept"
            );
            drv.idle(&mut w, 1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        drv.until(&mut w, 30, |w| {
            w.browser.as_ref().is_some_and(|b| b.preview_shown()) && w.ready()
        });
        let again = browsed.reads_of(&abs);
        let bytes: u64 = again.iter().map(|(_, len)| u64::from(*len)).sum();
        let size = std::fs::metadata(&abs).unwrap().len();
        eprintln!(
            "M40-esc: the browser's preview of {name} ({size} bytes) read {} ranges, {bytes} \
             bytes again after the swap",
            again.len()
        );
        drop(w);
        let _ = settle_all(&settles, true);
    }

    /// M40-esc in the media window of its own: a selection's Esc clears it; then Esc opens the
    /// video's folder, the bar on it, and the video playing stops — no sound once the window is
    /// the browser.
    #[test]
    fn esc_in_the_media_window_clears_the_selection_then_opens_the_folder() {
        let Some((tmp, dir)) = clips() else {
            return;
        };
        let cache = tmp.path().join("cache");
        let (maker, asked) = folder_maker(&cache);
        let rec = Recorder::new();
        let fresh = Fresh::with(Sink::Recording(rec), own_volume(), None);
        let walk = Walk::local_media(cache.clone(), Hooks::default()).with_folder(Some(maker));
        let (mut w, settles) = media_walking(&format!("{dir}/a.mkv"), walk, &fresh, &cache);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 30, |w| w.ready());
        drv.key(&mut w, Key::Space, Modifiers::NONE);
        let from = rec.written();
        drv.until(&mut w, 20, |_| rec.written() >= from + 9_600);
        for key in [Key::I, Key::ArrowRight, Key::O] {
            drv.key(&mut w, key, Modifiers::NONE);
        }
        esc_stays(&mut drv, &mut w, &asked, "the selection");
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_browsing(&mut drv, &mut w);
        assert_eq!(
            browsing(&w),
            (dir.clone(), Some("a.mkv".to_string()), false)
        );
        let at = rec.written();
        for _ in 0..30 {
            drv.idle(&mut w, 1);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(rec.written(), at, "no sound left playing");
        drop(w);
        let _ = settle_all(&settles, true);
    }

    /// M40-esc after a drop on a remote media walk: the dropped file is this machine's, so the
    /// folder opened is its folder here, the bar on it — never the first file's host.
    #[test]
    fn esc_after_a_drop_opens_the_dropped_files_folder_here() {
        let Some((tmp, dir)) = clips() else {
            return;
        };
        let cache = tmp.path().join("cache");
        let (maker, asked) = folder_maker(&cache);
        let dial: super::super::super::browser::Connect =
            Arc::new(|| anyhow::bail!("no host in this test"));
        let fresh = Fresh::with(Sink::Null, own_volume(), None);
        let walk = Walk::remote_media(dial, "box".to_string(), cache.clone(), Hooks::default());
        let walk = walk.with_folder(Some(maker));
        let (mut w, _settles) = media_walking(&format!("{dir}/a.mkv"), walk, &fresh, &cache);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 30, |w| w.ready());
        let other = dir.replace("/clips", "/other");
        drv.drop_file(&mut w, Path::new(&format!("{other}/z.mkv")));
        drv.until(&mut w, 30, |w| name(w) == "z.mkv" && w.ready());
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_browsing(&mut drv, &mut w);
        assert_eq!(
            browsing(&w),
            (other.clone(), Some("z.mkv".to_string()), false)
        );
        assert_eq!(folders(&asked), [(other, true)]);
    }

    /// M40-esc: an Esc that closes a popup (the background colour's picker, no rectangle drawn)
    /// is the popup's; the next opens the folder.
    #[test]
    fn esc_closing_a_popup_is_the_popups() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let (maker, asked) = folder_maker(&cache);
        let walk = Walk::local(cache.clone(), Hooks::default()).with_folder(Some(maker));
        let (mut w, _settles, mut drv) = walking(&dir, "1.png", walk, &cache);
        drv.until(&mut w, 20, |w| w.ready());
        until_labelled(&mut drv, &mut w, "Background");
        let row = drv.find_text("Background").expect("the label").center().y;
        let swatch = (drv.rects().into_iter())
            .find(|(r, fill, _)| *fill == Color32::WHITE && (r.center().y - row).abs() < 3.0)
            .expect("the white background swatch")
            .0;
        drv.click(&mut w, swatch.center());
        drv.idle(&mut w, 1);
        assert!(egui::Popup::is_any_open(&drv.ctx), "the picker");
        esc_stays(&mut drv, &mut w, &asked, "the picker");
        assert!(!egui::Popup::is_any_open(&drv.ctx), "the picker closed");
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_browsing(&mut drv, &mut w);
        assert_eq!(
            browsing(&w),
            (dir.clone(), Some("1.png".to_string()), false)
        );
    }

    /// M40-esc in the media window with an edit: Esc asks the close prompt, Cancel stays with the
    /// edit, Discard goes on to the folder.
    #[test]
    fn esc_on_an_edited_video_asks_its_close_prompt_first() {
        let Some((tmp, dir)) = clips() else {
            return;
        };
        let cache = tmp.path().join("cache");
        let (maker, asked) = folder_maker(&cache);
        let fresh = Fresh::with(Sink::Null, own_volume(), None);
        let walk = Walk::local_media(cache.clone(), Hooks::default()).with_folder(Some(maker));
        let (mut w, _settles) = media_walking(&format!("{dir}/a.mkv"), walk, &fresh, &cache);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 30, |w| w.ready());
        for key in [Key::I, Key::ArrowRight, Key::O, Key::Delete] {
            drv.key(&mut w, key, Modifiers::NONE);
        }
        assert_eq!(w.current.hold(), crate::views::Hold::Unsaved, "an edit");
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_labelled(&mut drv, &mut w, "Discard");
        drv.click_text(&mut w, "Cancel");
        drv.until(&mut w, 30, |w| w.after.is_none());
        drv.idle(&mut w, 2);
        assert!(
            w.browser.is_none() && folders(&asked).is_empty(),
            "Cancel stays"
        );
        assert_eq!(
            w.current.hold(),
            crate::views::Hold::Unsaved,
            "its edits kept"
        );
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_labelled(&mut drv, &mut w, "Discard");
        drv.click_text(&mut w, "Discard");
        until_browsing(&mut drv, &mut w);
        assert_eq!(
            browsing(&w),
            (dir.clone(), Some("a.mkv".to_string()), false)
        );
        assert!(!drv.window_closed);
    }

    /// A file whose close answers "not yet" without asking anything, then closes by itself a
    /// few passes later — as the media window keeping its newest edits first does (07 §3,
    /// `MediaWindow::go`).
    struct NotYet {
        countdown: Option<u8>,
        kept: bool,
    }

    impl super::super::super::Window for NotYet {
        fn ui(&mut self, ui: &mut egui::Ui) {
            match self.countdown {
                Some(0) => {
                    self.countdown = None;
                    super::super::super::request_close(ui.ctx());
                }
                Some(n) => self.countdown = Some(n - 1),
                None => {}
            }
            ui.ctx().request_repaint();
        }

        fn ready(&self) -> bool {
            true
        }

        fn close_requested(&mut self) -> bool {
            match self.countdown {
                None if !self.kept => {
                    self.kept = true;
                    self.countdown = Some(3);
                    false
                }
                _ => true,
            }
        }
    }

    /// M40-esc: a close the file answers "not yet" without asking goes on to the folder once the
    /// file closes by itself; the Esc never closes the window.
    #[test]
    fn esc_on_a_file_that_closes_later_opens_the_folder_then() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let (maker, asked) = folder_maker(&cache);
        let walk = Walk::local(cache.clone(), Hooks::default()).with_folder(Some(maker));
        let file = NotYet {
            countdown: None,
            kept: false,
        };
        let settle = Box::new(|_| Some(Outcome::default()));
        let abs = format!("{dir}/2.png");
        let (mut w, _settles) = Walking::new(Box::new(file), abs, walk, settle);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.idle(&mut w, 1);
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        let began = std::time::Instant::now();
        let went_on = |w: &Walking| w.browser.is_some() && w.ready();
        while !drv.window_closed && !went_on(&w) {
            assert!(began.elapsed() < crate::gui::testkit::HANG, "never went on");
            drv.idle(&mut w, 1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!drv.window_closed, "Esc closed the window");
        assert_eq!(
            browsing(&w),
            (dir.clone(), Some("2.png".to_string()), false)
        );
        assert_eq!(folders(&asked), [(dir, true)]);
    }

    /// M40-esc: a browser maker that fails says why in place of the file — the window stays —
    /// and Esc tries again.
    #[test]
    fn a_folder_that_cannot_open_is_said_in_place_and_esc_tries_again() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let tries = Arc::new(AtomicUsize::new(0));
        let (counted, browser_cache) = (tries.clone(), cache.clone());
        let maker: Folder = Arc::new(move |folder: &str, _| match counted.fetch_add(1, SeqCst) {
            0 => anyhow::bail!("the host refused"),
            _ => Ok(start_on(folder, &browser_cache)),
        });
        let walk = Walk::local(cache.clone(), Hooks::default()).with_folder(Some(maker));
        let (mut w, _settles, mut drv) = walking(&dir, "2.png", walk, &cache);
        drv.until(&mut w, 20, |w| w.ready());
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_said(&mut drv, &mut w, "the host refused");
        assert!(w.browser.is_none() && w.leaving.is_none(), "said in place");
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_browsing(&mut drv, &mut w);
        assert_eq!(
            browsing(&w),
            (dir.clone(), Some("2.png".to_string()), false)
        );
        assert_eq!(tries.load(SeqCst), 2);
    }

    /// M40-esc while a step still reads the next image: Esc opens the folder with the bar on the
    /// image the step went to, and what the read brings later is dropped.
    #[test]
    fn esc_while_a_step_reads_opens_the_folder_at_the_stepped_to_image() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let (maker, asked) = folder_maker(&cache);
        let (go, gate) = mpsc::channel::<()>();
        let gate = Arc::new(Mutex::new(gate));
        let mut walk = Walk::local(cache.clone(), Hooks::default()).with_folder(Some(maker));
        let (reads, read_cache) = (gate.clone(), cache.clone());
        walk.open = Arc::new(move |abs| {
            let _ = reads.lock().unwrap().recv();
            read_local(abs, &read_cache)
        });
        let (mut w, _settles, mut drv) = walking(&dir, "1.png", walk, &cache);
        drv.until(&mut w, 20, |w| w.ready());
        drv.key(&mut w, Key::ArrowRight, Modifiers::NONE);
        let opening = format!("opening {dir}/2.png…");
        until_said(&mut drv, &mut w, &opening);
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_browsing(&mut drv, &mut w);
        assert_eq!(
            browsing(&w),
            (dir.clone(), Some("2.png".to_string()), false)
        );
        assert_eq!(folders(&asked), [(dir.clone(), true)]);
        go.send(()).unwrap();
        drv.idle(&mut w, 3);
        assert!(
            w.browsing().is_some_and(|(_, _, viewer)| !viewer),
            "the read dropped"
        );
    }

    /// M40-esc: F1's Esc line in the image window of its own says its last Esc — the file
    /// browser on its folder; hosted, it stays as it was.
    #[test]
    fn the_image_help_says_the_last_esc_opens_the_folder() {
        let esc = |one: bool| {
            (super::super::key_lines(one).into_iter())
                .find(|(k, _)| k == "Esc")
                .map(|(_, w)| w)
                .unwrap_or_default()
        };
        let folder = "else the file browser on its folder, the bar on this image";
        assert!(esc(true).ends_with(folder), "{}", esc(true));
        assert_eq!(esc(false), "Leave full screen; else clear the rectangle");
    }

    /// M40-esc: Esc on a remote image read whole (over this machine's `sftp-server`, as `sopen
    /// host:img` opens it) hands its window to the browser as the image's preview — once the
    /// browser shows it, not one byte of the file is fetched again, on the window's stream or the
    /// browser's connections, and no session of the walk's is left open.
    #[test]
    fn esc_on_a_remote_image_read_whole_previews_it_with_no_new_fetch() {
        if SftpRemote::local_server().is_none() {
            assert!(
                std::env::var_os("SOPEN_REQUIRE_SFTP_SERVER").is_none(),
                "SOPEN_REQUIRE_SFTP_SERVER is set but there is no sftp-server"
            );
            return;
        }
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let meter = crate::gui::testkit::Meter::new(u64::MAX, u64::MAX);
        let dial = meter.connect(|| {
            let server = SftpRemote::local_server().expect("sftp-server");
            Ok(Box::new(server) as Box<dyn RemoteFs + Send>)
        });
        // The browser's connections are the host's, metered apart: a preview it prepared afresh
        // would read the file through them.
        let browsed = crate::gui::testkit::Meter::new(u64::MAX, u64::MAX);
        let browser_dial = browsed.connect(|| {
            let server = SftpRemote::local_server().expect("sftp-server");
            Ok(Box::new(server) as Box<dyn RemoteFs + Send>)
        });
        let browser_cache = cache.clone();
        let maker: Folder = Arc::new(move |folder: &str, _| {
            let mut start = start_on(folder, &browser_cache);
            start.fs = browser_dial()?;
            start.connect = browser_dial.clone();
            start.label = Some("box".to_string());
            Ok(start)
        });
        let abs = format!("{dir}/2.png");
        let opened = super::super::super::streamed::standalone(
            dial().unwrap(),
            "box",
            &abs,
            Kind::Image,
            0,
            dial.clone(),
        );
        let Ok(super::super::super::streamed::Standalone::Image {
            origin,
            source,
            switch,
        }) = opened
        else {
            panic!("a remote image's stream");
        };
        let hooks = Hooks::default();
        let window = Streaming::new(
            Input::Stream(source),
            origin,
            &cache,
            &hooks,
            Vec::new(),
            1 << 30,
        );
        let window = window.unwrap().switching(Some(switch));
        let walk = Walk::remote(dial, "box".to_string(), cache.clone(), hooks.clone());
        let walk = walk.with_folder(Some(maker));
        let OwnHost {
            window, settles, ..
        } = own_host(window, &hooks, Some(walk));
        let Own::Walking(mut w) = window else {
            panic!("a walk given: the window walks its folder");
        };
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        until_shown(&mut drv, &mut w, "the image", |drv| {
            drv.text_starting_with("24×24").is_some()
        });
        drv.until(&mut *w, 20, |w| w.ready());
        let read = meter.reads_of(&abs).len();
        assert!(read > 0, "the window read the file");
        drv.key(&mut *w, Key::Escape, Modifiers::NONE);
        drv.until(&mut *w, 30, |w| {
            w.browser.as_ref().is_some_and(|b| b.preview_shown()) && w.ready()
        });
        for _ in 0..30 {
            drv.idle(&mut *w, 1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            browsing(&w),
            (dir.clone(), Some("2.png".to_string()), false)
        );
        assert_eq!(meter.reads_of(&abs).len(), read, "the file fetched again");
        assert!(browsed.reads_of(&abs).is_empty(), "prepared again");
        nothing_through(&browsed);
        // Read whole, the image holds no session: none of the walk's is left open.
        assert_eq!(meter.live.load(SeqCst), 0, "a session nothing uses");
        // Enter: the preview is the viewer, nothing read for it; an edit asks the viewer's close
        // prompt; Discard back to the list; the window closes and every write is settled.
        drv.key(&mut *w, Key::Enter, Modifiers::NONE);
        drv.until(&mut *w, 30, |w| {
            w.browsing().is_some_and(|(_, _, v)| v) && w.ready()
        });
        let picture = *drv.pictures().first().expect("the picture");
        let (a, b) = (picture.left_top() + Vec2::splat(2.0), picture.center());
        drv.drag(&mut *w, PointerButton::Primary, a, b);
        drv.key(&mut *w, Key::C, Modifiers::NONE);
        drv.until(&mut *w, 20, |w| w.ready());
        assert_eq!(meter.reads_of(&abs).len(), read, "read for the viewer");
        assert!(browsed.reads_of(&abs).is_empty(), "opened again");
        drv.key(&mut *w, Key::Escape, Modifiers::NONE);
        until_labelled(&mut drv, &mut w, "Discard");
        drv.click_text(&mut *w, "Discard");
        drv.until(&mut *w, 30, |w| w.browsing().is_some_and(|(_, _, v)| !v));
        drv.key(&mut *w, Key::W, crate::gui::testkit::command(false));
        until_closed(&mut drv, &mut w);
        drop(w);
        let _ = settle_all(&settles, true);
        assert_eq!(
            image::open(&abs).unwrap().width(),
            24,
            "Discard: the file as it was"
        );
    }

    /// M40-esc, `SOPEN_KEYS='Esc,Down'` (the image window of its own plays them): its Esc opens
    /// the folder, and the keys it had left go with it — the browser plays none (the bar stays on
    /// the image) and settles, its preview the image.
    #[test]
    fn a_played_esc_leaves_no_key_to_the_browser() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let (maker, _asked) = folder_maker(&cache);
        let walk = Walk::local(cache.clone(), Hooks::default()).with_folder(Some(maker));
        let abs = format!("{dir}/2.png");
        let Ready::Decoded(parts) = read_local(&abs, &cache) else {
            panic!("2.png decodes");
        };
        let (file, doc) = *parts;
        let mut image =
            ImageWindow::new(file, doc, Selection::default(), DEFAULT_BLOCK, Vec::new());
        let keys = crate::gui::browser::parse_keys("Esc,Down").unwrap();
        image.script = keys.into();
        let settle = Box::new(|_| Some(Outcome::default()));
        let (mut w, _settles) = Walking::new(Box::new(image), abs, walk, settle);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 30, |w| {
            w.browser.as_ref().is_some_and(|b| b.preview_shown()) && w.ready()
        });
        drv.idle(&mut w, 10);
        assert_eq!(browsing(&w), (dir, Some("2.png".to_string()), false));
    }

    /// [`remote_image`]'s window: the walk, its settles, the driver, the window's meter, the
    /// browser's (its preview prepared afresh would read through it) and the file's path.
    struct RemoteImage {
        w: Box<Walking>,
        settles: Settles,
        drv: Driver,
        meter: Arc<crate::gui::testkit::Meter>,
        browsed: Arc<crate::gui::testkit::Meter>,
        abs: String,
    }

    /// The remote image `2.png` of [`folder`] in a window of its own as `sopen host:img` opens it
    /// (over this machine's `sftp-server`), read whole. `None` without an `sftp-server`.
    fn remote_image(tmp: &tempfile::TempDir, dir: &str) -> Option<RemoteImage> {
        if SftpRemote::local_server().is_none() {
            assert!(
                std::env::var_os("SOPEN_REQUIRE_SFTP_SERVER").is_none(),
                "SOPEN_REQUIRE_SFTP_SERVER is set but there is no sftp-server"
            );
            return None;
        }
        let cache = tmp.path().join("cache");
        let server = || {
            let server = SftpRemote::local_server().expect("sftp-server");
            Ok(Box::new(server) as Box<dyn RemoteFs + Send>)
        };
        let meter = crate::gui::testkit::Meter::new(u64::MAX, u64::MAX);
        let dial = meter.connect(server);
        let browsed = crate::gui::testkit::Meter::new(u64::MAX, u64::MAX);
        let (browser_dial, browser_cache) = (browsed.connect(server), cache.clone());
        let maker: Folder = Arc::new(move |folder: &str, _| {
            let mut start = start_on(folder, &browser_cache);
            start.fs = browser_dial()?;
            start.connect = browser_dial.clone();
            start.label = Some("box".to_string());
            Ok(start)
        });
        let abs = format!("{dir}/2.png");
        let opened = super::super::super::streamed::standalone(
            dial().unwrap(),
            "box",
            &abs,
            Kind::Image,
            0,
            dial.clone(),
        );
        let Ok(super::super::super::streamed::Standalone::Image {
            origin,
            source,
            switch,
        }) = opened
        else {
            panic!("a remote image's stream");
        };
        let hooks = Hooks::default();
        let input = Input::Stream(source);
        let window = Streaming::new(input, origin, &cache, &hooks, Vec::new(), 1 << 30);
        let window = window.unwrap().switching(Some(switch));
        let walk = Walk::remote(dial, "box".to_string(), cache, hooks.clone());
        let walk = walk.with_folder(Some(maker));
        let OwnHost {
            window, settles, ..
        } = own_host(window, &hooks, Some(walk));
        let Own::Walking(mut w) = window else {
            panic!("a walk given: the window walks its folder");
        };
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        until_shown(&mut drv, &mut w, "the image", |drv| {
            drv.text_starting_with("24×24").is_some()
        });
        drv.until(&mut *w, 20, |w| w.ready());
        until_laid_out(&mut drv, &mut w);
        Some(RemoteImage {
            w,
            settles,
            drv,
            meter,
            browsed,
            abs,
        })
    }

    /// A rectangle twice as tall as it is wide over the picture on screen, cropped to: an edit
    /// that changes the picture's shape.
    fn crop_a_tall_strip(drv: &mut Driver, w: &mut Walking) {
        let picture = *drv.pictures().first().expect("the picture");
        let a = picture.left_top() + Vec2::splat(2.0);
        let b = egui::pos2(picture.center().x, picture.bottom() - 2.0);
        drv.drag(w, PointerButton::Primary, a, b);
        drv.key(w, Key::C, Modifiers::NONE);
        drv.until(w, 20, |w| w.ready());
    }

    /// The width over the height of the one picture the last pass drew.
    fn shape_on_screen(drv: &Driver) -> f32 {
        let pictures = drv.pictures();
        assert_eq!(pictures.len(), 1, "one picture: {pictures:?}");
        pictures[0].width() / pictures[0].height()
    }

    /// Nothing crossed the browser's connections: no stream read, no whole read, no kind sniff.
    fn nothing_through(browsed: &crate::gui::testkit::Meter) {
        assert_eq!(browsed.totals(), (0, 0, 0, 0), "read through the browser");
        assert_eq!(browsed.heads.load(SeqCst), 0, "sniffed through the browser");
    }

    /// The preview handed over by a close prompt is a window as good as before: Enter makes it
    /// the viewer, an edit there is kept in a journal (07 §3), and closing the window asks its
    /// prompt first — Discard lets it close.
    fn edit_in_the_viewer(drv: &mut Driver, w: &mut Walking, cache: &Path, abs: &str) {
        drv.key(w, Key::Enter, Modifiers::NONE);
        drv.until(w, 30, |w| {
            w.browsing().is_some_and(|(_, _, v)| v) && w.ready()
        });
        let picture = *drv.pictures().first().expect("the picture");
        let (a, b) = (picture.left_top() + Vec2::splat(1.0), picture.center());
        drv.drag(w, PointerButton::Primary, a, b);
        drv.key(w, Key::P, Modifiers::NONE);
        drv.until(w, 20, |w| w.ready());
        drv.key(w, Key::W, crate::gui::testkit::command(false));
        until_labelled(drv, w, "Discard");
        let journals = || super::super::edit_tests::journal_dirs_of(cache, "box", Path::new(abs));
        let began = std::time::Instant::now();
        while journals().is_empty() {
            assert!(
                began.elapsed() < crate::gui::testkit::HANG,
                "the viewer's edit was never kept"
            );
            drv.idle(w, 1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        drv.click_text(w, "Discard");
        until_closed(drv, w);
    }

    /// Passes until the browser is the window, its preview on screen, and a few more.
    fn until_previewed(drv: &mut Driver, w: &mut Walking) {
        drv.until(w, 60, |w| {
            w.browser.as_ref().is_some_and(|b| b.preview_shown()) && w.ready()
        });
        for _ in 0..30 {
            drv.idle(w, 1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// M40-esc, Esc's close prompt answered Discard on a remote image read whole: the window is
    /// the browser's preview of its file as read — the edit dropped, the picture the file's shape
    /// again — and nothing of the file is read again, by the window or the browser.
    #[test]
    fn discard_at_escs_prompt_previews_the_file_as_read() {
        let (tmp, dir) = folder();
        let Some(RemoteImage {
            mut w,
            settles,
            mut drv,
            meter,
            browsed,
            abs,
        }) = remote_image(&tmp, &dir)
        else {
            return;
        };
        let read = meter.reads_of(&abs).len();
        crop_a_tall_strip(&mut drv, &mut w);
        drv.key(&mut *w, Key::Escape, Modifiers::NONE);
        until_labelled(&mut drv, &mut w, "Discard");
        drv.click_text(&mut *w, "Discard");
        until_previewed(&mut drv, &mut w);
        assert_eq!(
            browsing(&w),
            (dir.clone(), Some("2.png".to_string()), false)
        );
        assert!(browsed.reads_of(&abs).is_empty(), "prepared again");
        assert_eq!(meter.reads_of(&abs).len(), read, "read again");
        nothing_through(&browsed);
        let shape = shape_on_screen(&drv);
        assert!((shape - 1.0).abs() < 0.05, "not the file's square: {shape}");
        edit_in_the_viewer(&mut drv, &mut w, &tmp.path().join("cache"), &abs);
        drop(w);
        let _ = settle_all(&settles, true);
        assert_eq!(
            image::open(&abs).unwrap().width(),
            24,
            "Discard: the file as it was"
        );
    }

    /// F-discard-journal, through the browser Esc makes of the window: an edit answered Discard
    /// while its generation is held on the journal's disk. The preview is up meanwhile; once the
    /// write is let go it settles, with no journal left on disk — and Enter and an edit there are
    /// kept, that edit alone.
    #[test]
    fn a_discard_during_a_write_leaves_nothing_and_the_next_edit_is_kept() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let (maker, _asked) = folder_maker(&cache);
        let walk = Walk::local(cache.clone(), Hooks::default()).with_folder(Some(maker));
        let abs = format!("{dir}/2.png");
        let Ready::Decoded(parts) = read_local(&abs, &cache) else {
            panic!("2.png decodes");
        };
        let (file, doc) = *parts;
        let mut image =
            ImageWindow::new(file, doc, Selection::default(), DEFAULT_BLOCK, Vec::new());
        let gates = Arc::new(super::super::save_tests::GatedDisk::default());
        gates.write_held.store(true, SeqCst);
        let host = {
            let file = image.file.lock().unwrap();
            image.keeper = super::super::file::Keeper::at(gates.clone(), &file);
            file.origin.host().to_string()
        };
        let journals = || super::super::edit_tests::journal_dirs_of(&cache, &host, Path::new(&abs));
        let settle = Box::new(|_| Some(Outcome::default()));
        let (mut w, _settles) = Walking::new(Box::new(image), abs.clone(), walk, settle);
        let mut drv = Driver::new(900.0, 600.0);
        drv.as_shell();
        drv.until(&mut w, 20, |w| w.ready());
        until_laid_out(&mut drv, &mut w);
        let picture = *drv.pictures().first().expect("the picture");
        let (a, b) = (picture.left_top() + Vec2::splat(2.0), picture.center());
        drv.drag(&mut w, PointerButton::Primary, a, b);
        drv.key(&mut w, Key::C, Modifiers::NONE);
        drv.until(&mut w, 20, |_| gates.write_reached.load(SeqCst));
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_labelled(&mut drv, &mut w, "Discard");
        drv.click_text(&mut w, "Discard");
        let previewed = |w: &Walking| w.browser.as_ref().is_some_and(|b| b.preview_shown());
        drv.until(&mut w, 30, previewed);
        assert!(!w.ready(), "the write is still held");
        assert_eq!(journals().len(), 1, "on disk until it is in");
        gates.write_held.store(false, SeqCst);
        drv.until(&mut w, 30, |w| previewed(w) && w.ready());
        assert!(journals().is_empty(), "{:?}", journals());
        drv.key(&mut w, Key::Enter, Modifiers::NONE);
        drv.until(&mut w, 30, |w| {
            w.browsing().is_some_and(|(_, _, v)| v) && w.ready()
        });
        let picture = *drv.pictures().first().expect("the picture");
        let (a, b) = (picture.left_top() + Vec2::splat(1.0), picture.center());
        drv.drag(&mut w, PointerButton::Primary, a, b);
        drv.key(&mut w, Key::P, Modifiers::NONE);
        drv.until(&mut w, 20, |w| w.ready());
        let kept = journals();
        assert_eq!(kept.len(), 1, "{kept:?}");
        let current = super::super::edit_tests::current(&kept[0]);
        assert_eq!(super::super::edit_tests::words(&current), ["pixelize"]);
    }

    /// M40-esc, Esc's close prompt answered Save on a remote image read whole: once the Save has
    /// landed the window is the browser's preview of the file it saved, and nothing of the file is
    /// read again for it.
    #[test]
    fn save_at_escs_prompt_previews_the_saved_file() {
        let (tmp, dir) = folder();
        let Some(RemoteImage {
            mut w,
            settles,
            mut drv,
            meter,
            browsed,
            abs,
        }) = remote_image(&tmp, &dir)
        else {
            return;
        };
        let read = meter.reads_of(&abs).len();
        crop_a_tall_strip(&mut drv, &mut w);
        drv.key(&mut *w, Key::Escape, Modifiers::NONE);
        until_labelled(&mut drv, &mut w, "Discard");
        drv.click_text_on_top(&mut *w, "Save");
        until_previewed(&mut drv, &mut w);
        assert_eq!(
            browsing(&w),
            (dir.clone(), Some("2.png".to_string()), false)
        );
        assert!(browsed.reads_of(&abs).is_empty(), "prepared again");
        assert_eq!(meter.reads_of(&abs).len(), read, "read again");
        let saved = image::open(&abs).unwrap();
        assert!(saved.width() < saved.height(), "saved cropped");
        let shape = shape_on_screen(&drv);
        let file = saved.width() as f32 / saved.height() as f32;
        assert!(
            (shape - file).abs() < 0.05,
            "not the saved file's: {shape} vs {file}"
        );
        nothing_through(&browsed);
        edit_in_the_viewer(&mut drv, &mut w, &tmp.path().join("cache"), &abs);
        drop(w);
        let _ = settle_all(&settles, true);
    }

    /// M40-esc: Esc on an edited image while the first `→`'s listing is still on its way: once
    /// the listing comes, the step does not take the place of the folder Esc asked for — Discard
    /// opens the folder, not the next image.
    #[test]
    fn a_late_listing_leaves_the_folder_esc_asked_for() {
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let (maker, asked) = folder_maker(&cache);
        let (go, gate) = mpsc::channel::<()>();
        let gate = Arc::new(Mutex::new(gate));
        let mut walk = Walk::local(cache.clone(), Hooks::default()).with_folder(Some(maker));
        walk.list = Arc::new(move |dir| {
            let _ = gate.lock().unwrap().recv();
            LocalFs::new().list_entries(dir)
        });
        let (mut w, _settles, mut drv) = walking(&dir, "1.png", walk, &cache);
        drv.until(&mut w, 20, |w| w.ready());
        until_laid_out(&mut drv, &mut w);
        let picture = *drv.pictures().first().expect("the picture");
        let (a, b) = (picture.left_top() + Vec2::splat(3.0), picture.center());
        drv.drag(&mut w, PointerButton::Primary, a, b);
        drv.key(&mut w, Key::C, Modifiers::NONE);
        drv.until(&mut w, 20, |w| w.ready());
        drv.key(&mut w, Key::ArrowRight, Modifiers::NONE);
        assert!(matches!(w.pending, Some(Pending::Listing(..))), "listing");
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        until_labelled(&mut drv, &mut w, "Discard");
        go.send(()).unwrap();
        drv.until(&mut w, 20, |w| w.pending.is_none());
        drv.idle(&mut w, 2);
        until_labelled(&mut drv, &mut w, "Discard");
        drv.click_text(&mut w, "Discard");
        let began = std::time::Instant::now();
        let stepped = |w: &Walking| w.ready() && name(w) != "1.png";
        while w.browser.is_none() && !stepped(&w) {
            assert!(began.elapsed() < crate::gui::testkit::HANG, "nothing came");
            drv.idle(&mut w, 1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(name(&w), "1.png", "stepped instead of the folder");
        until_browsing(&mut drv, &mut w);
        assert_eq!(
            browsing(&w),
            (dir.clone(), Some("1.png".to_string()), false)
        );
        assert_eq!(folders(&asked), [(dir, true)]);
    }

    /// M40-esc: Esc on an image whose folder cannot be listed by then — the bar it asked for
    /// belonged to that folder. Up to the parent (Backspace), which holds a file of the same
    /// name: the bar is on the folder it came from, not on that file, and nothing says the file
    /// "is no longer in" the parent.
    #[test]
    fn a_folder_that_cannot_be_listed_takes_its_bar_with_it() {
        use std::os::unix::fs::PermissionsExt as _;
        let (tmp, dir) = folder();
        let cache = tmp.path().join("cache");
        let (maker, _asked) = folder_maker(&cache);
        let walk = Walk::local(cache.clone(), Hooks::default()).with_folder(Some(maker));
        let (mut w, _settles, mut drv) = walking(&dir, "2.png", walk, &cache);
        drv.until(&mut w, 20, |w| w.ready());
        let parent = crate::remote::split_parent(&dir).0.to_string();
        std::fs::copy(format!("{dir}/2.png"), format!("{parent}/2.png")).unwrap();
        let shut = |mode| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode));
        shut(0o000).unwrap();
        drv.key(&mut w, Key::Escape, Modifiers::NONE);
        drv.until(&mut w, 30, |w| w.browser.is_some() && w.ready());
        drv.key(&mut w, Key::Backspace, Modifiers::NONE);
        drv.until(&mut w, 30, |w| {
            w.browsing().is_some_and(|(at, _, _)| at == parent) && w.ready()
        });
        drv.idle(&mut w, 2);
        let (_, bar, _) = browsing(&w);
        let gone = says(&drv, "is no longer in");
        shut(0o755).unwrap();
        assert_eq!(
            bar.as_deref(),
            Some("pics"),
            "the bar went to the parent's file"
        );
        assert!(!gone, "said of a folder the file was never in");
    }
}
