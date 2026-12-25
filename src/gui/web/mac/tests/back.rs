//! 19 §3 on WKWebView: the page view as the browser shows it, its files over sessions the test
//! loses ([`Meter`]), the host's link in a world of the test's ([`Script`]). What the engine does
//! with a reload over its own scheme is measured here: the scroll place, a form's words.

use super::*;
use crate::gui::testkit::Meter;
use crate::gui::web::page::{embed, Served};
use crate::gui::Embedded;
use crate::remote::link::tests::{run, Host as At, Script};
use crate::remote::link::{Link, Worker};
use crate::remote::LocalFs;
use crate::stream::page::Root;

const PICTURES: usize = 10;

struct Net {
    rig: Rig,
    ctx: egui::Context,
    dir: tempfile::TempDir,
    meter: Arc<Meter>,
    script: Script,
    link: Link,
    worker: Worker<Script>,
    page: Option<Embedded>,
    /// What the last pass drew, without its blanks.
    drawn: String,
}

impl Net {
    fn new(mtm: MainThreadMarker) -> Net {
        let dir = tempfile::tempdir().unwrap();
        let imgs: String = (0..PICTURES)
            .map(|n| format!("<img src={n}.png>"))
            .collect();
        let page = format!(
            "<!doctype html><title>page</title><style>body{{margin:0}}div{{height:3000px}}</style>\
             <input id=form><div></div>{imgs}<a id=next href=next.html>next</a>"
        );
        std::fs::write(dir.path().join("index.html"), page).unwrap();
        std::fs::write(dir.path().join("next.html"), "<title>next</title>").unwrap();
        for n in 0..PICTURES {
            let picture = image::RgbImage::from_pixel(4, 4, image::Rgb([n as u8, 0, 0]));
            picture.save(dir.path().join(format!("{n}.png"))).unwrap();
        }
        let rig = Rig::new(mtm);
        let ctx = egui::Context::default();
        set_parent(&ctx, rig.parent());
        let script = Script::new();
        let (link, worker) = Link::stepped(script.clone());
        Net {
            rig,
            ctx,
            dir,
            meter: Meter::new(u64::MAX, u64::MAX),
            script,
            link,
            worker,
            page: None,
            drawn: String::new(),
        }
    }

    /// The page opened, as Enter opens it.
    fn open(&mut self) {
        let connect = (self.meter).connect(|| Ok(Box::new(LocalFs::new()) as _));
        let root = Root {
            root: self
                .dir
                .path()
                .canonicalize()
                .unwrap()
                .display()
                .to_string(),
            path: "index.html".into(),
        };
        let conn = connect().unwrap();
        self.page = Some(embed(Served::remote(conn, root, "box", connect, None)));
        self.pass();
    }

    /// One pass of the window: the link's word, the page's frame, the shell's step.
    fn pass(&mut self) {
        self.pass_with(egui::RawInput::default());
    }

    /// Cmd+R.
    fn reload(&mut self) {
        let modifiers = egui::Modifiers::COMMAND;
        let key = egui::Event::Key {
            key: egui::Key::R,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        self.pass_with(egui::RawInput {
            events: vec![egui::Event::ModifiersChanged(modifiers), key],
            ..Default::default()
        });
        let none = egui::Event::ModifiersChanged(egui::Modifiers::NONE);
        self.pass_with(egui::RawInput {
            events: vec![none],
            ..Default::default()
        });
    }

    fn pass_with(&mut self, raw: egui::RawInput) {
        let raw = egui::RawInput {
            screen_rect: Some(self.rig.full()),
            ..raw
        };
        let window = &mut self.page.as_mut().unwrap().window;
        window.follow(&self.link.watch());
        let mut out = self.ctx.run_ui(raw, |ui| {
            window.ui(ui);
            after_pass(ui.ctx());
        });
        out.textures_delta.clear();
        let text = |s: &egui::epaint::ClippedShape| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().replace(' ', "")),
            _ => None,
        };
        self.drawn = out.shapes.iter().filter_map(text).collect();
    }

    fn until(&mut self, what: &str, done: impl Fn(&mut Net) -> bool) {
        let end = Instant::now() + Duration::from_secs_f64(PATIENCE);
        while !done(self) {
            let late = Instant::now() >= end;
            assert!(!late, "{what}: {} {:?}", self.state(), self.drawn);
            spin(0.02, || false);
            self.pass();
        }
    }

    /// Loaded, to the last picture that will come.
    fn loaded(&mut self) {
        self.until("loaded", |n| n.page.as_ref().unwrap().window.ready());
    }

    fn down(&mut self) {
        self.meter.lose();
        self.script.cut();
        self.script.told().master = None;
        self.worker.turn();
        assert!(self.link.watch().away());
        (0..5).for_each(|_| self.pass());
    }

    fn up(&mut self) {
        self.meter.connects.store(0, Ordering::SeqCst);
        self.script.told().host = At::Answers;
        run(&self.script, &mut self.worker, 60);
    }

    fn connects(&self) -> usize {
        self.meter.connects.load(Ordering::SeqCst)
    }

    /// `script`'s value in the page, as text.
    fn js(&self, script: &str) -> String {
        let said = Rc::new(RefCell::new(None));
        let into = said.clone();
        let done = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
            // SAFETY: WebKit hands a value or an error, each valid for the call.
            let text = unsafe { value.as_ref() }
                .and_then(|v| v.downcast_ref::<NSString>().map(|s| s.to_string()));
            let error = unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string());
            *into.borrow_mut() = Some(text.or(error).unwrap_or_default());
        });
        let script = NSString::from_str(&format!("String({script})"));
        let view = self.rig.web_views().pop().expect("a WKWebView");
        // SAFETY: a script for the test's own page; the block runs on the main thread.
        unsafe { view.evaluateJavaScript_completionHandler(&script, Some(&done)) };
        wait("the page's word", PATIENCE, || said.borrow().is_some());
        let said = said.borrow_mut().take();
        said.unwrap()
    }

    /// The page scrolled to `y`, and at rest there: WebKit notes a place a moment after the scroll
    /// (measured: a reload within it starts at the top), and says so to nobody.
    fn scroll(&self, y: u32) {
        self.js(&format!("scrollTo(0,{y})"));
        spin(1.0, || false);
    }

    fn state(&self) -> String {
        self.js("[document.title,scrollY,document.getElementById('form')?.value,window.mark,[...document.images].filter(i=>i.naturalWidth).length]")
    }
}

/// The page's title, its scroll place, its form's words, the test's mark (gone with a load) and
/// how many of its pictures came.
fn state(title: &str, y: u32, form: &str, mark: &str, pictures: usize) -> String {
    format!("{title},{y},{form},{mark},{pictures}")
}

pub(super) fn back(mtm: MainThreadMarker) {
    let mut n = Net::new(mtm);
    let index = n.dir.path().join("index.html").metadata().unwrap().len();
    let picture = n.dir.path().join("0.png").metadata().unwrap().len();
    // Lost with some of its pictures on their way.
    n.meter.lose_at(index + 3 * picture);
    n.open();
    n.loaded();
    n.scroll(1500);
    n.js("window.mark='seen'");
    let drawn = n.state();
    let pictures: usize = drawn.rsplit(',').next().unwrap().parse().unwrap();
    println!("cut off: {drawn}");
    assert!(pictures < PICTURES, "{drawn}");
    assert_eq!(drawn, state("page", 1500, "", "seen", pictures));
    n.down();
    assert_eq!(n.state(), drawn, "the page drawn stays");
    n.up();
    // (WebKit scrolls back once the load is whole.)
    let whole = state("page", 1500, "", "", PICTURES);
    n.until("loaded again, all of it, at its place", |n| {
        n.state() == whole
    });
    assert_eq!(n.connects(), 1);

    // All of it answered, scrolled on, a form half filled in: the same page after the next loss.
    n.scroll(700);
    n.js("(window.mark='mine',document.getElementById('form').value='half')");
    let mine = state("page", 700, "half", "mine", PICTURES);
    assert_eq!(n.state(), mine);
    n.down();
    n.up();
    // A load would take the mark at once.
    for _ in 0..20 {
        n.pass();
        spin(0.02, || false);
    }
    assert_eq!((n.state(), n.connects()), (mine, 0), "not loaded again");
    // What it asks next is there: the link clicked.
    n.js("document.getElementById('next').click()");
    n.until("the next page", |n| n.js("document.title") == "next");
    assert_eq!(n.connects(), 1);

    // The first load of all cut off.
    n.meter.lose_at(0);
    n.open();
    n.loaded();
    assert_eq!(n.js("document.title"), "");
    n.down();
    n.up();
    n.until("the page", |n| n.js("document.title") == "page");
    assert_eq!(n.connects(), 1);

    // Another page by then: it is what is there now.
    n.loaded();
    n.meter.lose();
    n.js("(document.images[0].src='0.png?again',1)");
    n.until("missed", |n| n.js("document.images[0].naturalWidth") == "0");
    std::fs::write(n.dir.path().join("index.html"), "<title>new</title>short").unwrap();
    n.down();
    n.up();
    n.until("the new page", |n| n.js("document.title") == "new");

    // None by then: the row says so.
    n.loaded();
    std::fs::remove_file(n.dir.path().join("index.html")).unwrap();
    n.reload();
    n.until("said", |n| n.drawn.contains("thefileisnotthere"));
    n.page = None;
}
