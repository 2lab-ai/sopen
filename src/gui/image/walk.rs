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

/// How a window of its own reaches its folder: its entries, and another image of it — or
/// another video or sound, each window given `media` (17 §5).
pub struct Walk {
    list: Lister,
    open: Opener,
    cache_root: PathBuf,
    hooks: Hooks,
    media: Option<crate::gui::media::Fresh>,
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
        Walk {
            list: Arc::new(move |dir| lists()?.list_entries(dir)),
            open: Arc::new(move |abs| {
                let read = crate::gui::media::read_remote(&dial, &label, abs);
                media_ready(&format!("{label}:{abs}"), read)
            }),
            cache_root,
            hooks,
            media: Some(fresh),
        }
    }

    /// A media walk whose windows are given `fresh` (the window it starts from was given it).
    pub fn with_media(mut self, fresh: crate::gui::media::Fresh) -> Walk {
        if self.media.is_some() {
            self.media = Some(fresh);
        }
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
        let lists = dial.clone();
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
    /// The image a step goes to once the close prompt of the one on screen is answered — and
    /// whether it was dropped on the window (the walk goes on in its folder on this machine).
    after: Option<(String, bool)>,
    settles: Settles,
    /// The window's title, to follow the image at the next pass.
    title_due: Option<String>,
    /// What the file on screen is called, when a step or a drop opened it (none: the file the
    /// window opened on): a media walk's video or sound of it that cannot be shown after all is
    /// said in place (08 §4a), where the first file's failure ends the window as before.
    stepped: Option<String>,
    /// The window's context, as its last pass had it: what a worker wakes.
    ctx: Option<egui::Context>,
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
            settles: settles.clone(),
            title_due: None,
            stepped: None,
            ctx: None,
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
            self.after = Some((abs, dropped));
        }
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
            self.walk = Walk::local_media(cache, hooks).with_media(fresh);
            self.listed = None;
        }
        let mut waiting = Waiting::new(abs.clone());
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
                    self.go(ctx, delta);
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
            None => {}
        }
    }
}

/// A file dropped on a media window of its own that is not a video or a sound (17 §5).
pub const NOT_MEDIA: &str = "not a video or sound: open it from the browser";

/// Black where the next image will be, while a worker reads it: `opening <path>…`, the view kept
/// (`F` and Esc are full screen's), not ready.
struct Waiting {
    abs: String,
    kept: crate::gui::Kept,
}

impl Waiting {
    fn new(abs: String) -> Self {
        Self {
            abs,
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
        let status = Status::info(format!("opening {}…", self.abs));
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
        self.poll(&ctx);
        // A step waiting on the close prompt: Cancel lets it go; its Save is waited for.
        let asking = self.current.view_state() == crate::view_keys::State::Question;
        if self.after.is_some() && !asking && self.current.hold() != crate::views::Hold::Saving {
            self.after = None;
        }
        if let Some(title) = self.title_due.take() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(crate::origin::title(&title)));
        }
        self.dropped(&ctx);
        self.current.ui(ui);
        if let Some(delta) = self.current.take_step() {
            self.step(&ctx, delta);
        }
    }

    fn ready(&self) -> bool {
        self.pending.is_none() && self.current.ready()
    }

    fn keys(&self) -> &'static [super::super::chrome::FKey] {
        self.current.keys()
    }

    /// The image's prompt answered (Save landed, Discard): a step waiting on it goes on, and the
    /// window stays; else the image is asked as ever. A file a step or a drop opened that asked
    /// to close because it cannot be shown after all (a video none of whose frames decode) stays,
    /// its reason said in place ([`Broken`]), `<` / `>` still stepping (08 §4a).
    fn close_requested(&mut self) -> bool {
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
        match (agreed, self.after.take()) {
            (true, Some((abs, dropped))) => {
                // The shell's pass: the worker wakes the window when the image is read.
                let ctx = self.ctx.clone().unwrap_or_default();
                self.open(&ctx, abs, dropped);
                false
            }
            (agreed, _) => agreed,
        }
    }

    fn view_state(&mut self) -> crate::view_keys::State {
        self.current.view_state()
    }

    fn full_screen(&self) -> bool {
        self.current.full_screen()
    }

    fn key_lines(&self) -> Vec<(String, String)> {
        self.current.key_lines()
    }

    fn tell(&mut self, line: Status) {
        self.current.tell(line);
    }

    fn hold(&mut self) -> crate::views::Hold {
        self.current.hold()
    }

    fn discard(&mut self) {
        self.current.discard();
    }

    fn failure(&self) -> Option<String> {
        self.current.failure()
    }

    fn saves_landed(&self) -> u64 {
        self.current.saves_landed()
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
    /// most the hang's ceiling; a caller that waits for something on screen asserts the window
    /// is still there after it ([`until_said`], [`until_labelled`]). A prompt is painted invisibly in the first pass it is drawn in
    /// (egui sizes a new area first), and a line comes a pass after what asks for it: never a
    /// fixed count of passes after a key or a drop.
    fn until_shown(drv: &mut Driver, w: &mut Walking, what: &str, shown: impl Fn(&Driver) -> bool) {
        let began = std::time::Instant::now();
        while !shown(drv) && !drv.window_closed {
            assert!(
                began.elapsed() < crate::gui::testkit::HANG,
                "{what} never on screen"
            );
            drv.idle(w, 1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// [`until_shown`] for the control labelled `label` (a prompt's button).
    fn until_labelled(drv: &mut Driver, w: &mut Walking, label: &str) {
        until_shown(drv, w, label, |drv| drv.find_text(label).is_some());
        assert!(!drv.window_closed, "{label}: the window closed instead");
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
}
