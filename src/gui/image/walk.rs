//! ← / → in the image window of its own (`.prd/08-viewer.md` §4a): the folder's previous / next
//! image in this window, in the order the file list shows the folder (its sort, `panel::sort`),
//! around the ends. The folder is listed once, at the first step — on this machine, or over a
//! connection of the file's own host, as the browser lists it — and kept. Each image opens as it
//! would on its own: an earlier session's journal looked for, its unsaved edits asking its close
//! prompt before the step goes on (Cancel stays), full screen and contain / fill kept, the window
//! titled after it. One that does not decode says so in place ([`Broken`]) and the arrows go on.
//! The listing and the next image's read (and decode, or its stream's open) run on a worker, as
//! the browser's opening does: the window draws on meanwhile — `opening <name>…` on black.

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
    /// Why it cannot be shown: said in place.
    Broken(String, String),
}

/// A folder's entries, listed.
type Lister = Arc<dyn Fn(&str) -> Result<Vec<Entry>> + Send + Sync>;
/// The image at an absolute path, made ready on a worker.
type Opener = Arc<dyn Fn(&str) -> Ready + Send + Sync>;

/// How a window of its own reaches its folder: its entries, and another image of it.
pub struct Walk {
    list: Lister,
    open: Opener,
    cache_root: PathBuf,
    hooks: Hooks,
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
        }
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
        }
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

/// The window of what a worker made ready, made on the frame, as [`open`] makes it.
fn made(ready: Ready, cache_root: &Path, hooks: &Hooks) -> Opened {
    let broken = |title: String, why: String| Opened {
        window: Box::new(Broken::new(title.clone(), why)),
        title,
        settle: Box::new(|_| Some(Outcome::default())),
    };
    match ready {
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
    /// The image a step goes to once the close prompt of the one on screen is answered.
    after: Option<String>,
    settles: Settles,
    /// The window's title, to follow the image at the next pass.
    title_due: Option<String>,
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

    /// The listing is here: the image `delta` places on — once the one on screen has left (its
    /// close prompt answered first).
    fn go(&mut self, ctx: &egui::Context, delta: i8) {
        let (dir, name) = crate::remote::split_parent(&self.abs);
        let entries = self.listed.as_deref().unwrap_or_default();
        let Some(at) = panel::image_step(entries, name, isize::from(delta)) else {
            let line = Status::info(super::super::browser::NO_OTHER_IMAGE);
            return self.current.tell(line);
        };
        let abs = crate::remote::join(dir, &entries[at].name);
        if self.current.close_requested() {
            self.open(ctx, abs);
        } else {
            self.after = Some(abs);
        }
    }

    /// The image on screen has left: `abs` is read on a worker, its place held by black with
    /// what it waits for, the view kept ([`Waiting`]).
    fn open(&mut self, ctx: &egui::Context, abs: String) {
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
                } = made(ready, &self.walk.cache_root, &self.walk.hooks);
                window.keep(self.current.kept());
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
    /// window stays; else the image is asked as ever.
    fn close_requested(&mut self) -> bool {
        let agreed = self.current.close_requested();
        match (agreed, self.after.take()) {
            (true, Some(abs)) => {
                // The shell's pass: the worker wakes the window when the image is read.
                let ctx = self.ctx.clone().unwrap_or_default();
                self.open(&ctx, abs);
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
        let first = made(read_local(&abs, cache), cache, &Hooks::default());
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
                fill: true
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
}
