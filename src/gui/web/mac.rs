//! macOS's engine (09 §2.2, WV-A): a WKWebView over the window, a subview of winit's NSView
//! that follows the page's rect, hidden while egui paints above it ([`super::after_pass`]).
//! Everything here runs on the main thread, where AppKit and WebKit live: the engine is made
//! there ([`engine`] says why not elsewhere) and every [`View`] call comes there.
//!
//! - **A view** ([`Page`]): its own `WKWebsiteDataStore.nonPersistentDataStore` — nothing kept,
//!   no cookie, cache or storage shared with another view (09 §2.5; separate `WKProcessPool`s have
//!   had no effect since macOS 12, R12, so none is made); no script message handler, no UI
//!   delegate, not inspectable, no link preview, no file URL; a context menu without WebKit's
//!   download and new-window items ([`strip_menu`]); scripts as each navigation's preferences
//!   say — never on in a file view, whatever the caller asks (§3.3, R1).
//! - **A file view** registers `sopen-page` for itself (§3.1) and is served through the scheme
//!   [`Table`] in push mode: WebKit's start and stop go to the table; what the page server sends
//!   comes back on the main queue (the wake), and only there is a task called — the head, the
//!   pieces, the end — in the table's order and never after its stop: a stopped id is gone from
//!   the table (the tombstone), and a stop may come before the head, mid-body or after the last
//!   byte (X-W1: macOS throws on any call after a stop). The task is retained from its start to
//!   its end or stop, never longer. Should WebKit throw anyway, the exception is caught, the task
//!   let go and its request stopped: never the process's end.
//! - **Its content rule list** (§3.3): everything blocked but `sopen-page:`, `data:` and `blob:`,
//!   compiled once per process into a new folder of its own in the temp folder — mode 0700, a
//!   name never taken before ([`make_rules_dir`]) — removed at exit; one left by a sopen that
//!   was killed is swept at the next start ([`sweep`]). Nothing loads in a file view
//!   before the list is on its controller (a load waits), and a list that does not compile fails
//!   the view: nothing is ever loaded uncontained.
//! - **A page from a session** (`Opened::Held`, 16 §6.1): an address view with a rule list of its
//!   own — everything blocked but the tunnel's origin (and its `ws:`), `data:` and `blob:`
//!   ([`held_rules`]), compiled into the same folder under an identifier of the origin's — and
//!   held to that origin as a file view is to its scheme: its main frame, its subframes (a
//!   subframe out goes by the list, counted), a click out refused and said. Nothing loads before
//!   its list is on its controller, and a list that does not compile fails the view. Its close
//!   ends WebKit's processes with it ([`end_processes`]): the tunnel's port is let go only once
//!   they are gone ([`held_gone`]).
//! - **Navigation** (§3.4, §7): a file view's main frame stays in its scheme; a link out — or any
//!   other navigation out — is cancelled and said ([`Event::Refused`]); subframes go by the rules.
//!   An address window's main frame stays in its origin. A response the engine cannot show is
//!   cancelled, never downloaded.
//! - **Keys** (§2.4): a local key monitor, on while a view is in a window, hands the keys that are
//!   always sopen's ([`super::route`]) back to winit's view; Esc only takes the keyboard back,
//!   and its repeats and release in its window are swallowed with it. A preview's view never keeps the keyboard,
//!   and its shield — a transparent view of sopen's own over the page — takes every click and
//!   scroll and does nothing with them.
//! - **Receipts**: `takeSnapshot`, drawn into pixels at the window's scale, bounded before the
//!   bitmap is made ([`bitmap_size`]).

#[cfg(test)]
mod tests;

use super::{
    held_list, route, Engine, Event, Events, Keyboard, Opened, Opening, Parent, Placement, Route,
    View, SEALED_ID, SEALED_RULES,
};
use crate::scheme::{Call, Host, Mode, RequestId, Table};
use block2::RcBlock;
use eframe::egui;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyObject, MessageReceiver, ProtocolObject, Sel};
use objc2::{
    available, define_class, msg_send, sel, AllocAnyThread, DefinedClass, MainThreadMarker,
    MainThreadOnly, Message,
};
use objc2_app_kit::{
    NSBitmapImageRep, NSDeviceRGBColorSpace, NSEvent, NSEventMask, NSEventModifierFlags,
    NSEventType, NSGraphicsContext, NSImage, NSMenu, NSResponder, NSView, NSWindow,
};
use objc2_foundation::{
    NSBundle, NSData, NSDate, NSDefaultRunLoopMode, NSDictionary, NSError, NSHTTPURLResponse,
    NSLocalizedDescriptionKey, NSMutableDictionary, NSObject, NSObjectProtocol, NSPoint, NSRect,
    NSRunLoop, NSSize, NSString, NSURLErrorDomain, NSURLRequest, NSURL,
};
use objc2_web_kit::{
    WKContentRuleList, WKContentRuleListStore, WKNavigation, WKNavigationAction,
    WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationResponse,
    WKNavigationResponsePolicy, WKNavigationType, WKURLSchemeHandler, WKURLSchemeTask,
    WKUserContentController, WKWebView, WKWebViewConfiguration, WKWebpagePreferences,
    WKWebsiteDataStore,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The content rule list of every file view (§3.3), the same JSON as WebKitGTK's: every URL
/// blocked, then the page's own scheme and the in-process `data:` and `blob:` let through.
const RULES: &str = r#"[
{"trigger":{"url-filter":".*"},"action":{"type":"block"}},
{"trigger":{"url-filter":"^sopen-page:"},"action":{"type":"ignore-previous-rules"}},
{"trigger":{"url-filter":"^data:"},"action":{"type":"ignore-previous-rules"}},
{"trigger":{"url-filter":"^blob:"},"action":{"type":"ignore-previous-rules"}}
]"#;

/// The rule list's name in its store.
const RULES_ID: &str = "sopen-file-view";

/// The temp folder of a process's rule list is this, its pid and a random suffix
/// ([`make_rules_dir`]).
const RULES_PREFIX: &str = "sopen-web-rules-";

/// The channel a file view's scripts would not have contained (§3.3, R1): macOS has no setting
/// that turns WebRTC off, so F2 is off in file views here.
const SCRIPTS_UNCONTAINED: &str = "WebRTC";

type Task = ProtocolObject<dyn WKURLSchemeTask>;

extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
}

/// The process's engine, made on the main thread; why not, elsewhere.
pub(super) fn engine() -> Result<Rc<dyn Engine>, String> {
    let mtm = MainThreadMarker::new().ok_or("WebKit runs on the main thread only")?;
    Ok(Rc::new(WebKit::start(mtm)))
}

/// What a request of a file view's table sends a task, once made (tests: the glue's record).
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Glue {
    /// The rule list went on the view's controller.
    Ruled,
    /// WebKit started a task.
    Start(RequestId),
    /// WebKit stopped a task.
    Stop(RequestId),
    /// A call made on a task: `head`, `data`, `done`, `fail`.
    Call(RequestId, &'static str),
    /// A held view was sealed (its session ended).
    Sealed,
}

/// Where a rule list stands: compiled once per process — the file views' on the first engine, a
/// held view's on its first view (one not in [`RULE_LISTS`] is not started).
enum Rules {
    /// Compiling: the views waiting for it.
    Compiling(Vec<Weak<Inner>>),
    Ready(Retained<WKContentRuleList>),
    Failed(String),
}

thread_local! {
    /// Each rule list by its identifier ([`RULES_ID`], [`held_rules`]'s).
    static RULE_LISTS: RefCell<HashMap<String, Rules>> = RefCell::new(HashMap::new());
    /// The rule-list store in this process's folder, once made (or why not).
    static STORE: RefCell<Option<Result<Retained<WKContentRuleListStore>, String>>> =
        const { RefCell::new(None) };
    /// Every view not closed, by its key (the wake carries the key, never a pointer).
    static PAGES: RefCell<HashMap<u64, Weak<Inner>>> = RefCell::new(HashMap::new());
    static NEXT_KEY: Cell<u64> = const { Cell::new(0) };
    /// What held views' closes ended, until it is seen gone.
    static ENDING: RefCell<Option<Ending>> = const { RefCell::new(None) };
    /// The local key monitor, while on.
    static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    /// The Esc that took the keyboard back is down, in this window (its number): its repeats and
    /// release there are its own; another window's keys are never taken for them.
    static ESC_HELD: Cell<Option<isize>> = const { Cell::new(None) };
}

/// The key a view's navigation delegate is kept under, on the view itself.
static DELEGATE_KEY: u8 = 0;

/// The rule list's folder, once made: removed at exit.
static RULES_DIR: OnceLock<PathBuf> = OnceLock::new();

/// WKWebView: the engine of every view of the process.
pub(super) struct WebKit {
    mtm: MainThreadMarker,
    version: String,
}

impl WebKit {
    /// The engine: a folder left by a killed sopen swept, the rule list compiling.
    pub(super) fn start(mtm: MainThreadMarker) -> Self {
        sweep(&std::env::temp_dir());
        compile(mtm);
        WebKit {
            mtm,
            version: webkit_version(),
        }
    }

    /// A new view (see [`Engine::open`]).
    pub(super) fn open_page(&self, opening: Opening) -> Result<Page, String> {
        self.open_view(opening, true)
    }

    /// A file view without its rule list: the tests' control only.
    #[cfg(test)]
    pub(super) fn open_unruled(&self, opening: Opening) -> Result<Page, String> {
        self.open_view(opening, false)
    }

    fn open_view(&self, mut opening: Opening, ruled: bool) -> Result<Page, String> {
        let mtm = self.mtm;
        if matches!(opening.content, Opened::Page { .. }) && opening.scripts {
            // File views' scripts are not contained here (§3.3, R1): off, whatever is asked.
            crate::debug!("page view: a file view's scripts stay off ({SCRIPTS_UNCONTAINED})");
            opening.scripts = false;
        }
        let rules_id = match &opening.content {
            Opened::Page { .. } if ruled => Some(RULES_ID.to_string()),
            Opened::Held { origin: address } => {
                let (id, json) = held_rules(address)
                    .ok_or_else(|| format!("not a tunnel's origin: {address}"))?;
                compile_list(mtm, &id, &json);
                Some(id)
            }
            _ => None,
        };
        let rules = match &rules_id {
            Some(id) => RULE_LISTS.with(|r| match r.borrow().get(id) {
                Some(Rules::Failed(why)) => {
                    Err(format!("the content rule list did not compile: {why}"))
                }
                Some(Rules::Ready(list)) => Ok(Some(list.clone())),
                _ => Ok(None),
            })?,
            None => None,
        };
        let key = NEXT_KEY.with(|n| {
            n.set(n.get() + 1);
            n.get()
        });
        let needs_rules = rules_id.is_some();
        // A held view only on a store without server preconnect, never the plain store
        // ([`held_store`]).
        let held = match &opening.content {
            Opened::Held { .. } if !feature_switch() => return Err(NO_FEATURE_SWITCH.to_string()),
            Opened::Held { .. } => {
                let store = held_store(mtm).ok_or_else(|| NO_PRECONNECT_SWITCH.to_string())?;
                // The list a session's end puts on the view: the view loads nothing before it
                // is ready (below), and one that does not compile refuses the view.
                compile_list(mtm, SEALED_ID, SEALED_RULES);
                let failed = RULE_LISTS.with(|r| match r.borrow().get(SEALED_ID) {
                    Some(Rules::Failed(why)) => Some(why.clone()),
                    _ => None,
                });
                if let Some(why) = failed {
                    return Err(format!("the content rule list did not compile: {why}"));
                }
                Some((store, held_preferences(mtm)?))
            }
            _ => None,
        };
        let is_held = held.is_some();
        let inner = autoreleasepool(|_| Inner::new(mtm, key, opening, needs_rules, held));
        if is_held {
            let ready = RULE_LISTS.with(|r| match r.borrow_mut().get_mut(SEALED_ID) {
                Some(Rules::Ready(list)) => Some(list.clone()),
                Some(Rules::Compiling(waiting)) => {
                    waiting.push(Rc::downgrade(&inner));
                    None
                }
                _ => None,
            });
            if let Some(list) = ready {
                inner.seal_list_ready(&list);
            }
        }
        if let Some(list) = rules {
            inner.rules_ready(&list);
        } else if let Some(id) = rules_id {
            RULE_LISTS.with(|r| {
                if let Some(Rules::Compiling(waiting)) = r.borrow_mut().get_mut(&id) {
                    waiting.push(Rc::downgrade(&inner));
                }
            });
        }
        PAGES.with(|p| p.borrow_mut().insert(key, Rc::downgrade(&inner)));
        Ok(Page(inner))
    }
}

impl Engine for WebKit {
    fn placement(&self) -> Placement {
        Placement::Native
    }

    fn version(&self) -> String {
        self.version.clone()
    }

    fn uncontained(&self, scripts: bool) -> Option<String> {
        scripts.then(|| SCRIPTS_UNCONTAINED.to_string())
    }

    /// Held by its rule list, its scope, a store without server preconnect and WebTransport
    /// and WebRTC off (measured: `m40_url_a_held_page_reaches_nothing_but_its_origin`) — where
    /// this WebKit has those switches.
    fn held(&self) -> Option<String> {
        if !preconnect_switch() {
            return Some(NO_PRECONNECT_SWITCH.to_string());
        }
        (!feature_switch()).then(|| NO_FEATURE_SWITCH.to_string())
    }

    fn open(&self, opening: Opening) -> Result<Box<dyn View>, String> {
        self.open_page(opening)
            .map(|page| Box::new(page) as Box<dyn View>)
    }

    fn monitor(&self, on: bool) {
        monitor(on);
    }
}

/// WebKit.framework's bundle version (`CFBundleVersion`, e.g. `21624.5.1.11.3`).
fn webkit_version() -> String {
    let bundle = NSBundle::bundleWithIdentifier(&NSString::from_str("com.apple.WebKit"));
    bundle
        .and_then(|b| b.objectForInfoDictionaryKey(&NSString::from_str("CFBundleVersion")))
        .and_then(|v| v.downcast::<NSString>().ok())
        .map_or_else(|| "unknown".to_string(), |v| v.to_string())
}

/// A new rule-list folder of this process in `temp`: `sopen-web-rules-<pid>-<64 random bits>`.
fn make_rules_dir(temp: &Path) -> std::io::Result<PathBuf> {
    let name = format!(
        "{RULES_PREFIX}{}-{}",
        std::process::id(),
        crate::remote::random_hex()
    );
    let dir = temp.join(name);
    make_dir_at(&dir)?;
    Ok(dir)
}

/// A new folder at `path`, mode 0700, this user's — never one that was there already, nor a
/// link: `mkdir` fails on anything at the name, and what it made is checked without following
/// links.
fn make_dir_at(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(path)?;
    if !own_folder(path) {
        return Err(std::io::Error::other(format!(
            "{} is not a folder of this user's",
            path.display()
        )));
    }
    Ok(())
}

/// Whether `path` itself (a link not followed) is a folder owned by this user.
fn own_folder(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(path).is_ok_and(|meta| {
        // SAFETY: reads this process's uid.
        meta.file_type().is_dir() && meta.uid() == unsafe { libc::getuid() }
    })
}

/// The rule-list folders in `temp` of processes that are gone are removed: only a real folder
/// of this user's (a link is never followed nor removed) named for a pid that no process has; a
/// live one's — another user's process counts as live — stays.
fn sweep(temp: &Path) {
    let Ok(entries) = std::fs::read_dir(temp) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|n| n.strip_prefix(RULES_PREFIX))
            .and_then(|rest| rest.split('-').next())
            .and_then(|p| p.parse::<i32>().ok())
        else {
            continue;
        };
        let path = entry.path();
        if pid > 0 && !alive(pid) && own_folder(&path) {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// Whether process `pid` exists (another user's counts).
fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 checks the process without sending anything.
    let found = unsafe { libc::kill(pid, 0) } == 0;
    found || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

extern "C" fn remove_rules_dir() {
    if let Some(dir) = RULES_DIR.get() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The file views' rule list compiles into this process's folder, once; the views waiting get
/// it when it is ready, on the main thread.
fn compile(mtm: MainThreadMarker) {
    compile_list(mtm, RULES_ID, RULES);
}

/// The rule-list store in this process's own folder, made once; why not, at every ask.
fn store(mtm: MainThreadMarker) -> Result<Retained<WKContentRuleListStore>, String> {
    STORE.with(|store| {
        store
            .borrow_mut()
            .get_or_insert_with(|| {
                let dir = make_rules_dir(&std::env::temp_dir())
                    .map_err(|e| format!("the rule-list folder: {e}"))?;
                if RULES_DIR.set(dir.clone()).is_ok() {
                    // SAFETY: a plain function, run once at exit.
                    unsafe { libc::atexit(remove_rules_dir) };
                }
                let url = NSURL::fileURLWithPath_isDirectory(
                    &NSString::from_str(&dir.to_string_lossy()),
                    true,
                );
                // SAFETY: the URL names a folder of sopen's own.
                unsafe { WKContentRuleListStore::storeWithURL(Some(&url), mtm) }
                    .ok_or_else(|| "no rule-list store".to_string())
            })
            .clone()
    })
}

/// The rule list `json` compiles under `id` into the store, once per process; the views waiting
/// get it when it is ready, on the main thread.
fn compile_list(mtm: MainThreadMarker, id: &str, json: &str) {
    let started = RULE_LISTS.with(|r| {
        let mut r = r.borrow_mut();
        if r.contains_key(id) {
            return false;
        }
        r.insert(id.to_string(), Rules::Compiling(vec![]));
        true
    });
    if !started {
        return;
    }
    let store = match store(mtm) {
        Ok(store) => store,
        Err(why) => {
            finish_compile(id, Err(why));
            return;
        }
    };
    let named = id.to_string();
    let done = RcBlock::new(move |list: *mut WKContentRuleList, error: *mut NSError| {
        // SAFETY: WebKit hands a list or an error, each valid for the call.
        let list = unsafe { Retained::retain(list) };
        let outcome = list.ok_or_else(|| {
            // SAFETY: as above.
            unsafe { error.as_ref() }.map_or_else(
                || "unknown error".to_string(),
                |e| e.localizedDescription().to_string(),
            )
        });
        finish_compile(&named, outcome);
    });
    // SAFETY: the identifier, the JSON and the block are valid; the block runs on the main thread.
    unsafe {
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(&NSString::from_str(id)),
            Some(&NSString::from_str(json)),
            Some(&done),
        );
    }
}

fn finish_compile(id: &str, outcome: Result<Retained<WKContentRuleList>, String>) {
    let waiting = RULE_LISTS.with(|r| {
        let next = match &outcome {
            Ok(list) => Rules::Ready(list.clone()),
            Err(why) => Rules::Failed(why.clone()),
        };
        match r.borrow_mut().insert(id.to_string(), next) {
            Some(Rules::Compiling(waiting)) => waiting,
            _ => vec![],
        }
    });
    for inner in waiting.iter().filter_map(Weak::upgrade) {
        match &outcome {
            Ok(list) if id == SEALED_ID => inner.seal_list_ready(list),
            Ok(list) => inner.rules_ready(list),
            Err(why) => inner.rules_failed(why),
        }
    }
}

/// The WebKit features a page from a session runs without (16 §7): WebTransport — measured: a
/// held view's page, Worker or subframe opened a TCP connection and sent QUIC datagrams to
/// another port of this machine past its rule list — and WebRTC (`PeerConnectionEnabled`), whose
/// channels no rule list sees either. Keys of `+[WKPreferences _features]`; one this WebKit does
/// not list is a feature it does not have.
const HELD_OFF: [&str; 2] = ["WebTransportEnabled", "PeerConnectionEnabled"];

/// Why a WebKit without [`feature_switch`] shows no page from a session (fails closed).
const NO_FEATURE_SWITCH: &str =
    "this WebKit has no switch for WebTransport and WebRTC, which reach outside a page from a \
     sopen ssh session";

/// Whether this WebKit turns features off per view: `+[WKPreferences _features]`,
/// `-[WKPreferences _setEnabled:forFeature:]` and `-[WKPreferences _isEnabledForFeature:]`
/// answer (private; read defensively).
fn feature_switch() -> bool {
    use objc2::runtime::AnyClass;
    let Some(class) = AnyClass::get(c"WKPreferences") else {
        return false;
    };
    // SAFETY: NSObject's `respondsToSelector:` and `instancesRespondToSelector:`, of a class.
    unsafe {
        let listed: bool = msg_send![class, respondsToSelector: sel!(_features)];
        let set: bool = msg_send![class, instancesRespondToSelector: sel!(_setEnabled:forFeature:)];
        let read: bool = msg_send![class, instancesRespondToSelector: sel!(_isEnabledForFeature:)];
        listed && set && read
    }
}

/// A held view's preferences: a new `WKPreferences` with [`HELD_OFF`] turned off and read back
/// off — else why not (a listed feature still on refuses the view; one this WebKit does not list
/// is one it does not have). Only called where [`feature_switch`] said yes.
fn held_preferences(mtm: MainThreadMarker) -> Result<Retained<AnyObject>, String> {
    use objc2::runtime::AnyClass;
    let _ = mtm;
    let class = AnyClass::get(c"WKPreferences").ok_or(NO_FEATURE_SWITCH)?;
    let mut off = Vec::new();
    // SAFETY: the selectors answer ([`feature_switch`]); `_features` gives an array of
    // `_WKFeature`, each answering `key` with a string; the preferences are new, on the main
    // thread.
    let prefs = unsafe {
        let prefs: Option<Retained<AnyObject>> = msg_send![class, new];
        let prefs = prefs.ok_or(NO_FEATURE_SWITCH)?;
        let features: Option<Retained<AnyObject>> = msg_send![class, _features];
        let features = features.ok_or(NO_FEATURE_SWITCH)?;
        let count: usize = msg_send![&*features, count];
        for i in 0..count {
            let feature: Option<Retained<AnyObject>> = msg_send![&*features, objectAtIndex: i];
            let Some(feature) = feature else { continue };
            let key: Option<Retained<NSString>> = msg_send![&*feature, key];
            let Some(key) = key.map(|k| k.to_string()) else {
                continue;
            };
            if !HELD_OFF.contains(&key.as_str()) {
                continue;
            }
            let () = msg_send![&*prefs, _setEnabled: false, forFeature: &*feature];
            let still: bool = msg_send![&*prefs, _isEnabledForFeature: &*feature];
            if still {
                return Err(format!(
                    "this WebKit's {key} stays on, which reaches outside a page from a sopen ssh \
                     session"
                ));
            }
            off.push(key);
        }
        prefs
    };
    crate::debug!("page view: a held view without {}", off.join(", "));
    Ok(prefs)
}

/// Why a WebKit without [`preconnect_switch`] shows no page from a session (16 §7, fails closed).
const NO_PRECONNECT_SWITCH: &str =
    "this WebKit has no switch for its server preconnect, which reaches outside a page from a \
     sopen ssh session";

/// Whether this WebKit has the private switch [`held_store`] turns off: its class and the three
/// selectors answer.
fn preconnect_switch() -> bool {
    use objc2::runtime::AnyClass;
    use objc2::ClassType;
    let Some(class) = AnyClass::get(c"_WKWebsiteDataStoreConfiguration") else {
        return false;
    };
    // SAFETY: `instancesRespondToSelector:` is NSObject's, asked of two classes.
    unsafe {
        let answers =
            |class: &AnyClass, sel| -> bool { msg_send![class, instancesRespondToSelector: sel] };
        answers(class, sel!(initNonPersistentConfiguration))
            && answers(class, sel!(setAllowsServerPreconnect:))
            && answers(WKWebsiteDataStore::class(), sel!(_initWithConfiguration:))
    }
}

/// A held view's data store: non-persistent, as every view's, and without WebKit's server
/// preconnect — measured: with it, a script's click on a link out of the origin, refused by the
/// navigation policy, made a bare TCP connection to the link's host and port first; without it,
/// none. WebKit's own private configuration (`_WKWebsiteDataStoreConfiguration`,
/// `allowsServerPreconnect`); `None` where this WebKit does not answer those selectors or makes
/// no store — then no page from a session is shown ([`NO_PRECONNECT_SWITCH`]), never on the
/// plain store.
fn held_store(mtm: MainThreadMarker) -> Option<Retained<WKWebsiteDataStore>> {
    use objc2::rc::Allocated;
    use objc2::runtime::{AnyClass, AnyObject};
    if !preconnect_switch() {
        crate::debug!("page view: {NO_PRECONNECT_SWITCH}");
        return None;
    }
    let class = AnyClass::get(c"_WKWebsiteDataStoreConfiguration")?;
    // SAFETY: the selectors answer ([`preconnect_switch`]); the configuration's init and the
    // store's init take and give objects of the types declared here.
    unsafe {
        let config: Allocated<AnyObject> = msg_send![class, alloc];
        let config: Option<Retained<AnyObject>> = msg_send![config, initNonPersistentConfiguration];
        let config = config?;
        let () = msg_send![&*config, setAllowsServerPreconnect: false];
        let store = WKWebsiteDataStore::alloc(mtm);
        msg_send![store, _initWithConfiguration: &*config]
    }
}

/// A held view's rule list for the tunnel's `origin` (`http://127.0.0.1:<port>`, or `https`),
/// and its identifier ([`held_list`], the list both engines use); `None` for any other origin.
pub(super) fn held_rules(address: &str) -> Option<(String, String)> {
    let own = origin(address)?;
    held_list(&own.scheme, &own.host, own.port)
}

/// What a view keeps to: its scheme host (a file view), its origin (an address window), or the
/// tunnel's origin in every frame (a page from a session).
enum Scope {
    Page(Host),
    Address(Option<Origin>),
    Held(Option<Origin>),
}

/// `scheme://host:port`, lower-cased, the port explicit.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Origin {
    scheme: String,
    host: String,
    port: Option<u16>,
}

/// `url`'s origin; `None` for one without an authority.
fn origin(url: &str) -> Option<Origin> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (host, port) = match hostport.strip_prefix('[') {
        Some(v6) => {
            let (host, after) = v6.split_once(']')?;
            (format!("[{host}]"), after.strip_prefix(':'))
        }
        None => match hostport.rsplit_once(':') {
            Some((host, port)) => (host.to_string(), Some(port)),
            None => (hostport.to_string(), None),
        },
    };
    let port = match port.filter(|p| !p.is_empty()) {
        Some(p) => Some(p.parse().ok()?),
        None => match scheme.as_str() {
            "http" => Some(80),
            "https" => Some(443),
            _ => None,
        },
    };
    Some(Origin {
        scheme,
        host: host.to_ascii_lowercase(),
        port,
    })
}

impl Scope {
    /// Whether a navigation of the main frame (`main`) or a subframe to `url` stays.
    fn keeps(&self, url: &str, main: bool) -> bool {
        match self {
            Scope::Page(host) => host.path_of(url).is_some() || (!main && in_process(url)),
            Scope::Address(own) => !main || (own.is_some() && origin(url) == *own),
            Scope::Held(own) => {
                (own.is_some() && origin(url) == *own) || (!main && in_process(url))
            }
        }
    }

    /// The document on screen: a file view's path under its root, an address as it is.
    fn document(&self, url: &str) -> String {
        match self {
            Scope::Page(host) => host
                .path_of(url)
                .map_or_else(|| url.to_string(), |p| decoded(p.trim_start_matches('/'))),
            Scope::Address(_) | Scope::Held(_) => url.to_string(),
        }
    }
}

/// `data:`, `blob:` and `about:` — what a subframe of a file view (or of a page from a session)
/// may show besides the scheme (its origin).
fn in_process(url: &str) -> bool {
    let scheme = url.split_once(':').map_or("", |(s, _)| s);
    ["data", "blob", "about"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s))
}

/// `path` percent-decoded (bytes that are not UTF-8 shown as U+FFFD).
fn decoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        match (
            bytes[i],
            bytes.get(i + 1).copied().and_then(hex),
            bytes.get(i + 2).copied().and_then(hex),
        ) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One view's state, on the main thread. Its WebKit objects go at [`Inner::close`].
pub(super) struct Inner {
    key: u64,
    scope: Scope,
    events: Events,
    mtm: MainThreadMarker,
    web: RefCell<Option<Retained<WKWebView>>>,
    /// The view's content controller, with its rule list: released at the close.
    controller: RefCell<Option<Retained<WKUserContentController>>>,
    nav: RefCell<Option<Retained<Navigation>>>,
    /// A file view's scheme handler: released at the close.
    handler: RefCell<Option<Retained<Scheme>>>,
    parent: RefCell<Option<Retained<NSView>>>,
    shield: RefCell<Option<Retained<Shield>>>,
    scripts: Cell<bool>,
    preview: Cell<bool>,
    hidden: Cell<bool>,
    shown: Cell<bool>,
    /// The window's scale as last placed.
    scale: Cell<f64>,
    /// A file view's requests (gone once closed) and the tasks WebKit gave for them.
    table: RefCell<Option<Table>>,
    tasks: RefCell<HashMap<RequestId, Retained<Task>>>,
    /// A file view, or a page from a session, loads nothing until its rule list is on its
    /// controller.
    needs_rules: bool,
    ruled: Cell<bool>,
    /// The load waiting for the rule list.
    pending: RefCell<Option<String>>,
    blocked: Cell<u32>,
    closed: Cell<bool>,
    /// A held view whose session ended: it loads nothing more ([`Inner::seal`]).
    sealed: Cell<bool>,
    /// A held view: it loads nothing before its seal's list is ready ([`SEALED_RULES`]).
    needs_seal_list: bool,
    /// That list, once compiled: on the controller at the seal.
    seal_list: RefCell<Option<Retained<WKContentRuleList>>>,
    #[cfg(test)]
    log: RefCell<Vec<Glue>>,
}

/// A wake of view `key`'s table: a drain on the main queue, from any thread.
fn wake(key: u64) {
    extern "C" fn drain(context: *mut c_void) {
        let key = context as u64;
        let inner = PAGES.with(|p| p.borrow().get(&key).and_then(Weak::upgrade));
        if let Some(inner) = inner {
            inner.drain();
        }
    }
    // SAFETY: the main queue lives for the process; the context is the key, not a pointer.
    unsafe {
        dispatch_async_f(
            std::ptr::addr_of!(_dispatch_main_q),
            key as *mut c_void,
            drain,
        );
    }
}

impl Inner {
    fn new(
        mtm: MainThreadMarker,
        key: u64,
        opening: Opening,
        needs_rules: bool,
        held: Option<(Retained<WKWebsiteDataStore>, Retained<AnyObject>)>,
    ) -> Rc<Inner> {
        let (scope, table) = match opening.content {
            Opened::Page { host, server } => {
                let table = Table::new(host.clone(), server, Mode::Push, move || wake(key));
                (Scope::Page(host), Some(table))
            }
            Opened::Address { origin: address } => (Scope::Address(origin(&address)), None),
            Opened::Held { origin: address } => (Scope::Held(origin(&address)), None),
        };
        // SAFETY (this function's WebKit calls): main-thread objects made and configured on it.
        let controller = unsafe { WKUserContentController::new(mtm) };
        Rc::new_cyclic(|me: &Weak<Inner>| {
            let config = unsafe { WKWebViewConfiguration::new(mtm) };
            let handler = table.as_ref().map(|_| {
                let handler = Scheme::alloc(mtm).set_ivars(me.clone());
                let handler: Retained<Scheme> = unsafe { msg_send![super(handler), init] };
                handler
            });
            unsafe {
                match &held {
                    Some((store, prefs)) => {
                        config.setWebsiteDataStore(store);
                        let () = msg_send![&*config, setPreferences: &**prefs];
                    }
                    None => {
                        config.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm))
                    }
                }
                config.setUserContentController(&controller);
                config
                    .defaultWebpagePreferences()
                    .setAllowsContentJavaScript(opening.scripts);
                if let Some(handler) = &handler {
                    config.setURLSchemeHandler_forURLScheme(
                        Some(ProtocolObject::from_ref(&**handler)),
                        &NSString::from_str(crate::scheme::SCHEME),
                    );
                }
            }
            let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
            let web: Retained<PageView> = unsafe {
                msg_send![PageView::alloc(mtm), initWithFrame: frame, configuration: &*config]
            };
            let web = Retained::into_super(web);
            let nav = Navigation::alloc(mtm).set_ivars(me.clone());
            let nav: Retained<Navigation> = unsafe { msg_send![super(nav), init] };
            unsafe { web.setNavigationDelegate(Some(ProtocolObject::from_ref(&*nav))) };
            // WebKit holds its delegate weakly: the view keeps it for as long as it lives, so no
            // moment of the view's life — its close included — is without its policy.
            // SAFETY: both objects are alive; the key is this static's address.
            unsafe {
                objc2::ffi::objc_setAssociatedObject(
                    Retained::as_ptr(&web).cast_mut().cast(),
                    std::ptr::addr_of!(DELEGATE_KEY).cast(),
                    Retained::as_ptr(&nav).cast_mut().cast(),
                    objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
                );
            }
            if available!(macos = 13.3) {
                unsafe { web.setInspectable(false) };
            }
            // A link preview (force click) would load the link in a WebKit view of its own,
            // outside this one's configuration and policy (§3.4).
            unsafe { web.setAllowsLinkPreview(false) };
            web.setHidden(true);
            let inner = Inner {
                key,
                scope,
                events: opening.events,
                mtm,
                web: RefCell::new(Some(web)),
                controller: RefCell::new(Some(controller.clone())),
                nav: RefCell::new(Some(nav)),
                handler: RefCell::new(handler),
                parent: RefCell::default(),
                shield: RefCell::default(),
                scripts: Cell::new(opening.scripts),
                preview: Cell::new(false),
                hidden: Cell::new(true),
                shown: Cell::new(true),
                scale: Cell::new(1.0),
                table: RefCell::new(table),
                tasks: RefCell::default(),
                needs_rules,
                ruled: Cell::new(false),
                pending: RefCell::default(),
                blocked: Cell::new(0),
                closed: Cell::new(false),
                sealed: Cell::new(false),
                needs_seal_list: held.is_some(),
                seal_list: RefCell::default(),
                #[cfg(test)]
                log: RefCell::default(),
            };
            if opening.preview {
                inner.set_preview(true);
            }
            inner
        })
    }

    #[cfg(test)]
    fn note(&self, glue: Glue) {
        self.log.borrow_mut().push(glue);
    }

    fn web(&self) -> Option<Retained<WKWebView>> {
        self.web.borrow().clone()
    }

    fn parent(&self) -> Option<Retained<NSView>> {
        self.parent.borrow().clone()
    }

    fn shield(&self) -> Option<Retained<Shield>> {
        self.shield.borrow().clone()
    }

    fn rules_ready(&self, list: &WKContentRuleList) {
        if self.closed.get() || self.ruled.get() {
            return;
        }
        let Some(controller) = self.controller.borrow().clone() else {
            return;
        };
        // SAFETY: the view's own controller, on the main thread.
        unsafe { controller.addContentRuleList(list) };
        self.ruled.set(true);
        #[cfg(test)]
        self.note(Glue::Ruled);
        self.load_pending();
    }

    /// The seal's list is ready (a held view): kept for the seal — put on the controller now if
    /// the view is sealed already — and the waiting load goes if the view's own list is on.
    fn seal_list_ready(&self, list: &WKContentRuleList) {
        if self.closed.get() {
            return;
        }
        *self.seal_list.borrow_mut() = Some(list.retain());
        if self.sealed.get() {
            if let Some(controller) = self.controller.borrow().clone() {
                // SAFETY: the view's own controller, on the main thread.
                unsafe { controller.addContentRuleList(list) };
            }
            return;
        }
        self.load_pending();
    }

    /// Whether a load may go: a file view's or a held view's own list on the controller, and a
    /// held view's seal list ready.
    fn ready_to_load(&self) -> bool {
        !self.needs_rules
            || (self.ruled.get() && (!self.needs_seal_list || self.seal_list.borrow().is_some()))
    }

    /// The load that waited, once [`Inner::ready_to_load`].
    fn load_pending(&self) {
        if !self.ready_to_load() || self.sealed.get() {
            return;
        }
        let pending = self.pending.borrow_mut().take();
        if let Some(url) = pending {
            self.load_now(&url);
        }
    }

    fn rules_failed(&self, why: &str) {
        self.pending.borrow_mut().take();
        let line = format!("the content rule list did not compile: {why}");
        self.events.send(Event::Failed(line));
    }

    /// A load asked of the view: refused outside its scope before WebKit sees it — WebKit
    /// connects to a loaded address's host before the navigation policy is asked (measured: a
    /// bare TCP connect for a load the policy cancelled).
    /// The session's end (a held view): nothing loads from now on — every navigation refused by
    /// the policy, every request by a block-everything list on the controller, what is loading
    /// stopped, a load or reload asked of the view refused — and the page stays on screen as it
    /// was.
    fn seal(&self) {
        if self.closed.get() || self.sealed.replace(true) {
            return;
        }
        self.pending.borrow_mut().take();
        if let Some(web) = self.web() {
            // SAFETY: the view's own load, on the main thread.
            unsafe { web.stopLoading() };
        }
        // Ready: no load went before it was ([`Inner::ready_to_load`]); one still compiling goes
        // on when it is ([`Inner::seal_list_ready`]).
        let list = self.seal_list.borrow().clone();
        if let (Some(list), Some(controller)) = (list, self.controller.borrow().clone()) {
            // SAFETY: the view's own controller, on the main thread.
            unsafe { controller.addContentRuleList(&list) };
        }
        #[cfg(test)]
        self.note(Glue::Sealed);
    }

    fn load(&self, url: &str) {
        if self.sealed.get() {
            self.events.send(Event::Refused {
                target: url.to_string(),
                clicked: false,
            });
            return;
        }
        if !self.scope.keeps(url, true) {
            self.events.send(Event::Refused {
                target: url.to_string(),
                clicked: false,
            });
            return;
        }
        if !self.ready_to_load() {
            *self.pending.borrow_mut() = Some(url.to_string());
        } else {
            self.load_now(url);
        }
    }

    fn load_now(&self, url: &str) {
        let Some(web) = self.web() else {
            return;
        };
        match NSURL::URLWithString(&NSString::from_str(url)) {
            // SAFETY: a request for a URL; loading never calls back synchronously into a borrow.
            Some(address) => autoreleasepool(|_| unsafe {
                web.loadRequest(&NSURLRequest::requestWithURL(&address));
            }),
            None => self
                .events
                .send(Event::Failed(format!("not an address: {url}"))),
        }
    }

    /// Whether the first responder of the view's window is the page (or inside it).
    fn has_keyboard(&self) -> bool {
        let Some(web) = self.web() else {
            return false;
        };
        web.window()
            .is_some_and(|window| responder_in(&window, &web))
    }

    /// winit's view becomes first responder again, if the page had the keyboard.
    fn take_keyboard(&self) {
        let (Some(web), Some(parent)) = (self.web(), self.parent()) else {
            return;
        };
        if let Some(window) = web.window() {
            if responder_in(&window, &web) {
                window.makeFirstResponder(Some(&parent));
            }
        }
    }

    /// Hidden or shown as the frame and the host say.
    fn apply_hidden(&self) {
        let hidden = self.hidden.get() || !self.shown.get();
        if let Some(web) = self.web() {
            web.setHidden(hidden);
        }
        if let Some(shield) = self.shield() {
            shield.setHidden(hidden);
        }
    }

    fn set_preview(&self, on: bool) {
        self.preview.set(on);
        let mtm = self.mtm;
        if on {
            self.take_keyboard();
            if self.shield.borrow().is_some() {
                return;
            }
            let frame = self.web().map_or(NSRect::ZERO, |w| w.frame());
            let shield: Retained<Shield> =
                unsafe { msg_send![Shield::alloc(mtm), initWithFrame: frame] };
            shield.setHidden(self.hidden.get() || !self.shown.get());
            if let Some(parent) = self.parent() {
                parent.addSubview(&shield);
            }
            *self.shield.borrow_mut() = Some(shield);
        } else if let Some(shield) = self.shield.borrow_mut().take() {
            shield.removeFromSuperview();
        }
    }

    /// The calls the server's messages make, in order, on the main thread: through the table's
    /// order and tombstone, no borrow held while WebKit runs (a call can stop or start a task).
    fn drain(&self) {
        loop {
            let next = match self.table.borrow_mut().as_mut() {
                Some(table) => table.next_call(),
                None => return,
            };
            let Some((id, call)) = next else {
                return;
            };
            let task = self.tasks.borrow().get(&id).cloned();
            let Some(task) = task else {
                continue;
            };
            let ended = matches!(call, Call::Done | Call::Fail(_));
            #[cfg(test)]
            self.note(Glue::Call(
                id,
                match &call {
                    Call::Head(_) => "head",
                    Call::Data(_) => "data",
                    Call::Done => "done",
                    Call::Fail(_) => "fail",
                    Call::Readable => "readable",
                },
            ));
            if self.call_task(id, &task, call) && ended {
                self.tasks.borrow_mut().remove(&id);
            }
        }
    }

    /// One call on task `id`; whether it went through. Should WebKit throw — it does on a call
    /// after a stop, which the table never makes — the exception is caught here, never left to
    /// end the process: the task is let go and its request stopped.
    fn call_task(&self, id: RequestId, task: &Task, call: Call) -> bool {
        // The closure only calls the task: an exception unwinds no Rust state to repair.
        let made = autoreleasepool(|_| {
            objc2::exception::catch(std::panic::AssertUnwindSafe(|| make(task, call)))
        });
        let Err(exception) = made else {
            return true;
        };
        let what = exception.map_or_else(|| "an exception".to_string(), |e| format!("{e:?}"));
        crate::debug!("page view: WebKit threw on request {}: {what}", id.get());
        self.tasks.borrow_mut().remove(&id);
        if let Some(table) = self.table.borrow_mut().as_mut() {
            table.stop(id);
        }
        false
    }

    /// WebKit starts a task.
    fn start(&self, task: &Task) {
        if self.closed.get() {
            return;
        }
        // SAFETY: the task's request, valid while WebKit holds the task.
        let request = unsafe { task.request() };
        let url = request
            .URL()
            .and_then(|u| u.absoluteString())
            .map(|u| u.to_string())
            .unwrap_or_default();
        let range = request
            .valueForHTTPHeaderField(&NSString::from_str("Range"))
            .map(|r| r.to_string());
        let id = match self.table.borrow_mut().as_mut() {
            Some(table) => table.start(&url, range),
            None => return,
        };
        // No drain can come before this: the answers arrive on a later turn of the main queue.
        self.tasks.borrow_mut().insert(id, task.retain());
        #[cfg(test)]
        self.note(Glue::Start(id));
    }

    /// WebKit stops a task: nothing more is called on it.
    fn stop(&self, task: &Task) {
        let id = self
            .tasks
            .borrow()
            .iter()
            .find(|(_, t)| std::ptr::eq(Retained::as_ptr(t), task))
            .map(|(id, _)| *id);
        let Some(id) = id else {
            return;
        };
        #[cfg(test)]
        self.note(Glue::Stop(id));
        self.tasks.borrow_mut().remove(&id);
        if let Some(table) = self.table.borrow_mut().as_mut() {
            table.stop(id);
        }
    }

    /// Gone: its requests stopped, out of its window, every WebKit object of it let go — the cells
    /// emptied first, then WebKit told (which may call back here). Containment is never lifted
    /// before the view is freed: its rule list stays on its controller and its delegate on the
    /// view (refusing every navigation from now on), whoever still holds the view.
    fn close(&self) {
        // A held view is sealed before it goes: its web process, its workers and its service
        // worker may outlive the view a little, and the tunnel's port is free soon after the
        // window's close (measured: a closed page reached a rebound port 45 times in 2.6 s).
        // Then WebKit's processes are ended too, below: a busy one reads the seal too late.
        let held = matches!(self.scope, Scope::Held(_));
        if held {
            self.seal();
        }
        if self.closed.replace(true) {
            return;
        }
        PAGES.with(|p| p.borrow_mut().remove(&self.key));
        let table = self.table.borrow_mut().take();
        let tasks = std::mem::take(&mut *self.tasks.borrow_mut());
        let web = self.web.borrow_mut().take();
        let nav = self.nav.borrow_mut().take();
        let shield = self.shield.borrow_mut().take();
        let parent = self.parent.borrow_mut().take();
        let controller = self.controller.borrow_mut().take();
        let handler = self.handler.borrow_mut().take();
        self.pending.borrow_mut().take();
        // The server is told every request stopped; the tasks are let go without a call.
        drop(table);
        autoreleasepool(|_| {
            if let Some(web) = &web {
                let window = web.window();
                if let (Some(window), Some(parent)) = (&window, &parent) {
                    if responder_in(window, web) {
                        window.makeFirstResponder(Some(parent));
                    }
                }
                // SAFETY: the view's own load, on the main thread.
                unsafe { web.stopLoading() };
                web.removeFromSuperview();
                if held {
                    end_processes(web, window);
                }
            }
            if let Some(shield) = &shield {
                shield.removeFromSuperview();
            }
            drop(tasks);
            drop(web);
            drop(nav);
            drop(shield);
            drop(controller);
            drop(handler);
        });
    }
}

/// WebKit's helper processes of this app as WebKit counts them now, each alive: the web processes
/// (a worker's of its own too), the network process and the GPU process — private, read
/// defensively: `None` where this WebKit has no such list. One it lacks may be there still:
/// [`own_processes`] is asked beside it.
fn listed() -> Option<Vec<i32>> {
    use objc2::runtime::AnyClass;
    use objc2_foundation::NSArray;
    #[cfg(test)]
    match LIST.with(Cell::get) {
        List::WebKits => {}
        List::None => return None,
        List::Empty => return Some(vec![]),
    }
    let pool = AnyClass::get(c"WKProcessPool")?;
    // SAFETY: class methods asked of a class that answers them, on the main thread: two arrays of
    // `_WKProcessInfo` and one such object or nil.
    unsafe {
        let answers = |sel| -> bool { msg_send![pool, respondsToSelector: sel] };
        if !answers(sel!(_webContentProcessInfo))
            || !answers(sel!(_networkingProcessInfo))
            || !answers(sel!(_gpuProcessInfo))
        {
            return None;
        }
        let web: Option<Retained<NSArray<AnyObject>>> = msg_send![pool, _webContentProcessInfo];
        let network: Option<Retained<NSArray<AnyObject>>> = msg_send![pool, _networkingProcessInfo];
        let gpu: Option<Retained<AnyObject>> = msg_send![pool, _gpuProcessInfo];
        let of = |list: Retained<NSArray<AnyObject>>| list.iter().collect::<Vec<_>>();
        (web.into_iter().flat_map(of))
            .chain(network.into_iter().flat_map(of))
            .chain(gpu)
            .map(|info| Some(pid(&info, sel!(pid))).filter(|pid| *pid > 0))
            .collect()
    }
}

/// What [`listed`] gives in a test: WebKit's own list, none, or an empty one.
#[cfg(test)]
#[derive(Clone, Copy)]
enum List {
    WebKits,
    None,
    Empty,
}

#[cfg(test)]
thread_local! {
    static LIST: Cell<List> = const { Cell::new(List::WebKits) };
}

/// A process's identifier (a `pid_t`) as `of` says it by its private `id`; 0 where there is none,
/// or `of` does not answer.
fn pid(of: &AnyObject, id: Sel) -> i32 {
    // SAFETY: a getter of an `int` without arguments, asked on the main thread of an object that
    // answers it.
    unsafe {
        let answers: bool = msg_send![of, respondsToSelector: id];
        if answers {
            of.send_message(id, ())
        } else {
            0
        }
    }
}

/// The web process `web` runs in, and the one a navigation is moving it to.
fn web_processes(web: &WKWebView) -> Vec<i32> {
    [
        sel!(_webProcessIdentifier),
        sel!(_provisionalWebProcessIdentifier),
    ]
    .map(|id| pid(web, id))
    .into_iter()
    .filter(|pid| *pid > 0)
    .collect()
}

/// The network process `web`'s store uses, every view's; 0 where there is none or it is not said.
fn network_process(web: &WKWebView) -> i32 {
    // SAFETY: the view's configuration and its store, on the main thread.
    let store = unsafe { web.configuration().websiteDataStore() };
    pid(&store, sel!(_networkProcessIdentifier))
}

/// `web`'s own word, beside [`listed`]'s: its web processes, the network and GPU processes;
/// whether those are all — its pool counts no other web process, and the network process has a
/// pid.
fn own_processes(web: &WKWebView) -> (Vec<i32>, bool) {
    let mut pids = web_processes(web);
    // SAFETY: the view's configuration and its pool, on the main thread; the count (an
    // `NSUInteger`) asked only of a pool that answers it.
    let counted = unsafe {
        let pool: Option<Retained<AnyObject>> = msg_send![&*web.configuration(), processPool];
        pool.is_some_and(|pool| {
            let answers: bool = msg_send![&*pool, respondsToSelector: sel!(_webProcessCount)];
            answers && {
                let count: usize = msg_send![&*pool, _webProcessCount];
                count <= pids.len()
            }
        })
    };
    let network = network_process(web);
    pids.extend([network, pid(web, sel!(_gpuProcessIdentifier))]);
    (pids, counted && network > 0)
}

/// The name of the executable process `pid` runs; `None` where it has gone.
fn executable(pid: i32) -> Option<String> {
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: a buffer of the size given.
    let n = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    let path = std::str::from_utf8(path.get(..usize::try_from(n).ok()?)?).ok()?;
    let name = Path::new(path).file_name()?;
    Some(name.to_string_lossy().into_owned())
}

/// Whether `name` is the executable of a helper process of WebKit's that may have something of a
/// page's: its network process, its GPU process or a web process — of which there are variants
/// (`com.apple.WebKit.WebContent.CaptivePortal`, Lockdown Mode's).
fn is_helper(name: &str) -> bool {
    match name.strip_prefix("com.apple.WebKit.") {
        Some("Networking" | "GPU" | "WebContent") => true,
        Some(variant) => variant.starts_with("WebContent."),
        None => false,
    }
}

/// Whether the number `pid` is no helper process of WebKit's: that one has gone, and it is
/// another's since.
fn is_anothers(pid: i32) -> bool {
    executable(pid).is_some_and(|name| !is_helper(&name))
}

/// What a held view's close ended ([`end_processes`]), until it is seen gone ([`held_gone`]).
#[derive(Default)]
struct Ending {
    /// The processes, each sent its SIGKILL once: its number may be another's later.
    pids: Vec<i32>,
    /// The network process, where another view uses it: not ended, and while it is there the page
    /// is not gone.
    shared: Option<i32>,
    /// There may be others that could not be told: the whole wait is given them, and no more.
    unknown: bool,
    /// The view's window, ordered out before a wait.
    window: Option<Retained<NSWindow>>,
}

impl Ending {
    /// Ends each of `pids` not ended yet — read of WebKit in this same turn of the main loop, and
    /// each a helper process of WebKit's by its executable's name: a number that is another's is
    /// passed over.
    fn end(&mut self, pids: Vec<i32>) {
        for pid in pids {
            if pid <= 0 || self.pids.contains(&pid) {
                continue;
            }
            match executable(pid) {
                Some(name) if !is_helper(&name) => continue,
                // SAFETY: a signal to a helper process WebKit runs for this one.
                Some(_) => _ = unsafe { libc::kill(pid, libc::SIGKILL) },
                // Gone, or not told: looked at again until it is ([`Ending::is_there`]).
                None => {}
            }
            self.pids.push(pid);
        }
    }

    /// Whether a process known to have had something of the page's is there still.
    fn is_there(&self) -> bool {
        (self.pids.iter().chain(&self.shared)).any(|pid| alive(*pid) && !is_anothers(*pid))
    }
}

/// Whether no view is open in this process: WebKit's helper processes are then nobody's but the
/// views' closed before.
fn no_view_open() -> bool {
    PAGES.with(|p| p.borrow().is_empty())
}

/// A held view's close (16 §6.1), its view sealed and out of `window`: WebKit's processes that
/// may have something of the page's still are ended. The seal is a message to them; a busy one —
/// measured: stopped at the close, continued once the port was another program's — first carries
/// out what was on its way, and the page's requests reached that program. Killed at once, by the
/// pids WebKit gives now (measured: gone within 2–7 ms, a stopped one too): its own calls
/// (`_terminateNetworkProcess`, `_terminateAllWebContentProcesses`) left a stopped process there,
/// 20 s on, its pid no longer said. All of them: with the web processes alone ended WebKit starts
/// one again for the page's workers, with the network process alone ended the requests of a page
/// held up still get out; with both, neither (measured).
///
/// The view's own word and WebKit's list are both asked, and what either names is ended: a list
/// that lacks one is no proof that it is not there. With a list they count as all of them but one
/// WebKit is starting still, which neither names: it has nothing of the page's yet (measured: in 60
/// closes, some within 150 ms of the first load or just after a crash, nothing reached the port).
///
/// Nothing of another view's is ended: the network process is every view's, so with one open here
/// — no run of sopen's that shows a page from a session has one — only the page's own web process
/// goes, and the page is not gone while the network process is there.
fn end_processes(web: &WKWebView, window: Option<Retained<NSWindow>>) {
    let mut ending = ENDING.with(RefCell::take).unwrap_or_default();
    if no_view_open() {
        let (own, all) = own_processes(web);
        let list = listed();
        ending.unknown |= !all && list.is_none();
        ending.end(own);
        ending.end(list.unwrap_or_default());
    } else {
        ending.shared = Some(network_process(web)).filter(|pid| *pid > 0);
        ending.unknown = true;
        ending.end(web_processes(web));
    }
    crate::debug!(
        "page view: a held view closed: WebKit's processes ended: {:?}{}",
        ending.pids,
        if ending.unknown {
            ", maybe not all"
        } else {
            ""
        }
    );
    ending.window = window;
    ENDING.with(|e| *e.borrow_mut() = Some(ending));
}

/// [`super::held_gone`]: whether WebKit's processes that held views' closes ended are gone, and
/// none started since, waited for up to `wait` — the whole of it where not all could be told, and
/// then those that are known decide.
pub(super) fn held_gone(wait: Duration, turn: bool) -> bool {
    let Some(mut ending) = ENDING.with(RefCell::take) else {
        return true;
    };
    let start = Instant::now();
    loop {
        if no_view_open() {
            // One started since the close.
            ending.end(listed().unwrap_or_default());
        }
        let waited = start.elapsed() >= wait;
        if !ending.is_there() && (waited || !ending.unknown) {
            crate::debug!(
                "page view: WebKit's processes are gone, waited for {:?}",
                start.elapsed()
            );
            return true;
        }
        if waited {
            ENDING.with(|e| *e.borrow_mut() = Some(ending));
            return false;
        }
        if turn {
            if let Some(window) = ending.window.take() {
                window.orderOut(None);
            }
            // SAFETY: a turn of the main run loop, on the main thread.
            autoreleasepool(|_| unsafe {
                let soon = NSDate::dateWithTimeIntervalSinceNow(0.001);
                NSRunLoop::currentRunLoop().runMode_beforeDate(NSDefaultRunLoopMode, &soon);
            });
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// One call on a task.
fn make(task: &Task, call: Call) {
    // SAFETY (each call): on the main thread, on a task WebKit has not stopped — the table
    // returns calls only for live requests, and a stop removes the request before returning.
    match call {
        Call::Head(head) => {
            let url = unsafe { task.request() }.URL();
            let fields: Retained<NSMutableDictionary<NSString, NSString>> =
                NSMutableDictionary::new();
            for (name, value) in head.headers() {
                fields.insert(&*NSString::from_str(name), &*NSString::from_str(&value));
            }
            let response = url.and_then(|url| {
                NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
                    NSHTTPURLResponse::alloc(),
                    &url,
                    head.code() as isize,
                    Some(&NSString::from_str("HTTP/1.1")),
                    Some(&fields),
                )
            });
            match response {
                Some(response) => unsafe { task.didReceiveResponse(&response) },
                None => unsafe { task.didFailWithError(&error("no response for the head")) },
            }
        }
        Call::Data(bytes) => unsafe { task.didReceiveData(&NSData::with_bytes(&bytes)) },
        Call::Done => unsafe { task.didFinish() },
        Call::Fail(why) => unsafe { task.didFailWithError(&error(&why)) },
        // Pull engines only (WebKitGTK).
        Call::Readable => {}
    }
}

/// A network error saying `why`.
fn error(why: &str) -> Retained<NSError> {
    let why = NSString::from_str(why);
    let info = NSDictionary::from_slices(
        // SAFETY: a constant of Foundation's.
        &[unsafe { NSLocalizedDescriptionKey }],
        &[&*why as &AnyObject],
    );
    // SAFETY: the domain is Foundation's constant; the dictionary holds a string.
    unsafe { NSError::errorWithDomain_code_userInfo(NSURLErrorDomain, -1, Some(&info)) }
}

/// Whether `window`'s first responder is `view` or inside it.
fn responder_in(window: &NSWindow, view: &NSView) -> bool {
    window
        .firstResponder()
        .and_then(|r| r.downcast::<NSView>().ok())
        .is_some_and(|r| r.isDescendantOf(view))
}

/// The view of the page: the [`View`] the component holds.
pub(super) struct Page(Rc<Inner>);

impl View for Page {
    fn attach(&mut self, parent: Parent) {
        let Parent::AppKit(view) = parent else {
            return;
        };
        // SAFETY: the window's NSView, alive while the window is (the shell's handle).
        let Some(view) = (unsafe { Retained::retain(view.as_ptr().cast::<NSView>()) }) else {
            return;
        };
        if let Some(web) = self.0.web() {
            view.addSubview(&web);
        }
        if let Some(shield) = self.0.shield() {
            view.addSubview(&shield);
        }
        *self.0.parent.borrow_mut() = Some(view);
    }

    fn place(&mut self, rect: egui::Rect, scale: f32) {
        // winit's view is flipped: the rect in points is the frame.
        let frame = NSRect::new(
            NSPoint::new(f64::from(rect.min.x), f64::from(rect.min.y)),
            NSSize::new(f64::from(rect.width()), f64::from(rect.height())),
        );
        self.0.scale.set(f64::from(scale));
        if let Some(web) = self.0.web() {
            web.setFrame(frame);
        }
        if let Some(shield) = self.0.shield() {
            shield.setFrame(frame);
        }
    }

    fn set_hidden(&mut self, hidden: bool) {
        self.0.hidden.set(hidden);
        self.0.apply_hidden();
    }

    fn page_has_keyboard(&self) -> bool {
        self.0.has_keyboard()
    }

    fn take_keyboard(&mut self) {
        self.0.take_keyboard();
    }

    fn load(&mut self, url: &str) {
        self.0.load(url);
    }

    fn reload(&mut self) {
        if self.0.pending.borrow().is_some() || self.0.sealed.get() {
            return;
        }
        if let Some(web) = self.0.web() {
            // SAFETY: on the main thread.
            autoreleasepool(|_| unsafe {
                web.reload();
            });
        }
    }

    fn seal(&mut self) {
        self.0.seal();
    }

    fn set_scripts(&mut self, on: bool) {
        if on && matches!(self.0.scope, Scope::Page(_)) {
            // As at the open: never on in a file view here.
            crate::debug!("page view: a file view's scripts stay off ({SCRIPTS_UNCONTAINED})");
            return;
        }
        self.0.scripts.set(on);
    }

    fn set_preview(&mut self, on: bool) {
        self.0.set_preview(on);
    }

    fn set_shown(&mut self, shown: bool) {
        if self.0.shown.replace(shown) == shown {
            return;
        }
        self.0.apply_hidden();
        if !shown {
            self.0.take_keyboard();
        }
        if let Some(web) = self.0.web() {
            if available!(macos = 12.0) {
                let done = RcBlock::new(|| {});
                // SAFETY: on the main thread; suspending and resuming come in pairs.
                unsafe { web.setAllMediaPlaybackSuspended_completionHandler(!shown, Some(&done)) };
            }
        }
    }

    fn snapshot(&mut self, done: Box<dyn FnOnce(Option<egui::ColorImage>)>) {
        let Some(web) = self.0.web() else {
            done(None);
            return;
        };
        let scale = web
            .window()
            .map_or(self.0.scale.get(), |w| w.backingScaleFactor());
        let done = RefCell::new(Some(done));
        let block = RcBlock::new(move |image: *mut NSImage, _error: *mut NSError| {
            // SAFETY: WebKit hands an image or nil, valid for the call.
            let picture = unsafe { image.as_ref() }.and_then(|image| pixels(image, scale));
            if let Some(done) = done.borrow_mut().take() {
                done(picture);
            }
        });
        // SAFETY: the default configuration (the view's bounds); the block runs on the main thread.
        unsafe { web.takeSnapshotWithConfiguration_completionHandler(None, &block) };
    }

    fn close(&mut self) {
        self.0.close();
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.0.close();
    }
}

#[cfg(test)]
impl Page {
    pub(super) fn inner(&self) -> &Inner {
        &self.0
    }
}

#[cfg(test)]
impl Inner {
    /// The task WebKit gave for `id`, while the glue holds it.
    pub(super) fn task(&self, id: RequestId) -> Option<Retained<Task>> {
        self.tasks.borrow().get(&id).cloned()
    }

    /// Weak handles on the view's content controller and scheme handler.
    pub(super) fn objects(
        &self,
    ) -> (
        objc2::rc::Weak<WKUserContentController>,
        Option<objc2::rc::Weak<NSObject>>,
    ) {
        let controller = self.controller.borrow().clone().expect("open");
        let handler = self.handler.borrow().clone();
        (
            objc2::rc::Weak::new(&controller),
            handler.map(|h| objc2::rc::Weak::new(objc2::ClassType::as_super(&*h))),
        )
    }

    pub(super) fn call(&self, id: RequestId, task: &Task, call: Call) -> bool {
        self.call_task(id, task, call)
    }
}

/// The most a snapshot's bitmap may take: 64 MiB of RGBA (4096 × 4096 pixels).
const MAX_BITMAP: usize = 64 << 20;

/// The pixel size of a `width` × `height`-point picture at `scale`, decided before anything is
/// allocated: `None` unless every input is finite and positive; a bitmap over [`MAX_BITMAP`] at
/// `scale` is drawn smaller, to fit it — the compose scales a picture to its frame, so a receipt
/// of a very large window keeps its page, only coarser (said under `SOPEN_LOG=debug`).
fn bitmap_size(width: f64, height: f64, scale: f64) -> Option<(usize, usize)> {
    let finite = [width, height, scale]
        .iter()
        .all(|v| v.is_finite() && *v > 0.0);
    let area = width * scale * height * scale;
    if !finite || !area.is_finite() {
        return None;
    }
    let most = (MAX_BITMAP / 4) as f64;
    let fit = if area > most {
        (most / area).sqrt()
    } else {
        1.0
    };
    if fit < 1.0 {
        crate::debug!(
            "page view: a {width}x{height}-point snapshot at {scale}x is over {} MiB: drawn at {:.3}x",
            MAX_BITMAP >> 20,
            scale * fit
        );
    }
    // Rounded down when made smaller, so the fit holds after rounding.
    let pixels = |points: f64| {
        let n = points * scale * fit;
        let n = if fit < 1.0 { n.floor() } else { n.round() };
        (n >= 1.0).then_some(n as usize)
    };
    let (w, h) = (pixels(width)?, pixels(height)?);
    let bytes = w.checked_mul(h)?.checked_mul(4)?;
    (bytes <= MAX_BITMAP).then_some((w, h))
}

/// `image` drawn into RGBA pixels at `scale` pixels a point.
fn pixels(image: &NSImage, scale: f64) -> Option<egui::ColorImage> {
    let size = image.size();
    let (w, h) = bitmap_size(size.width, size.height, scale)?;
    let (w, h) = (w as isize, h as isize);
    // SAFETY: a bitmap of sopen's own, 8-bit RGBA, drawn into on the main thread and read back
    // within its size.
    unsafe {
        let rep = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            w,
            h,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            w * 4,
            32,
        )?;
        let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&context));
        image.drawInRect(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(w as f64, h as f64),
        ));
        context.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();
        let data = rep.bitmapData();
        if data.is_null() {
            return None;
        }
        let (w, h) = (w as usize, h as usize);
        let rgba = std::slice::from_raw_parts(data, w * h * 4);
        Some(egui::ColorImage::from_rgba_premultiplied([w, h], rgba))
    }
}

/// The key monitor on (once) or off.
fn monitor(on: bool) {
    if !on {
        if let Some(monitor) = MONITOR.with(|m| m.borrow_mut().take()) {
            // SAFETY: the monitor this function installed.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
        ESC_HELD.with(|held| held.set(None));
        return;
    }
    if MONITOR.with(|m| m.borrow().is_some()) {
        return;
    }
    let handler = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit hands an event valid for the call.
        if on_key(unsafe { event.as_ref() }) {
            event.as_ptr()
        } else {
            std::ptr::null_mut()
        }
    });
    // SAFETY: a local monitor of key events, its block returning the event or nil.
    let installed = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(
            NSEventMask::KeyDown | NSEventMask::KeyUp,
            &handler,
        )
    };
    MONITOR.with(|m| *m.borrow_mut() = installed);
}

/// The key monitor's word on a key event: `true` passes it on, `false` consumes it (§2.4).
fn on_key(event: &NSEvent) -> bool {
    let down = event.r#type() == NSEventType::KeyDown;
    let code = event.keyCode();
    let window_number = event.windowNumber();
    if code == KEY_ESCAPE && ESC_HELD.with(Cell::get) == Some(window_number) {
        if !down || event.isARepeat() {
            ESC_HELD.with(|held| held.set(down.then_some(window_number)));
            return false;
        }
        // A new press: the release was missed.
        ESC_HELD.with(|held| held.set(None));
    }
    if !down {
        return true;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return true;
    };
    let Some(window) = event.window(mtm) else {
        return true;
    };
    let Some(page) = page_with_keyboard(&window) else {
        return true;
    };
    if page.preview.get() {
        // A preview's view never keeps the keyboard: the key is sopen's.
        page.take_keyboard();
        return true;
    }
    let chars = event
        .charactersIgnoringModifiers()
        .map(|c| c.to_string())
        .unwrap_or_default();
    let Some(key) = key_of(code, &chars) else {
        return true;
    };
    match route(Keyboard::Page, key, modifiers_of(event.modifierFlags())) {
        Route::Page | Route::Sopen => true,
        Route::TakeBack => {
            page.take_keyboard();
            ESC_HELD.with(|held| held.set(Some(window_number)));
            false
        }
        Route::TakeBackAndAct => {
            page.take_keyboard();
            true
        }
    }
}

/// The view whose page has `window`'s keyboard.
fn page_with_keyboard(window: &NSWindow) -> Option<Rc<Inner>> {
    let pages: Vec<Rc<Inner>> =
        PAGES.with(|p| p.borrow().values().filter_map(Weak::upgrade).collect());
    pages.into_iter().find(|page| {
        page.web().is_some_and(|web| {
            web.window().is_some_and(|w| std::ptr::eq(&*w, window)) && responder_in(window, &web)
        })
    })
}

/// `kVK_Escape`.
const KEY_ESCAPE: u16 = 53;

/// The keys [`route`] tells apart, from the key code (F-keys, Esc, the digit row) or the
/// characters (W and Q, wherever the layout puts them); any other key is the page's anyway.
fn key_of(code: u16, chars: &str) -> Option<egui::Key> {
    use egui::Key::*;
    let by_code = match code {
        KEY_ESCAPE => Some(Escape),
        122 => Some(F1),
        120 => Some(F2),
        99 => Some(F3),
        118 => Some(F4),
        96 => Some(F5),
        97 => Some(F6),
        98 => Some(F7),
        100 => Some(F8),
        101 => Some(F9),
        109 => Some(F10),
        103 => Some(F11),
        111 => Some(F12),
        18 => Some(Num1),
        19 => Some(Num2),
        20 => Some(Num3),
        21 => Some(Num4),
        23 => Some(Num5),
        22 => Some(Num6),
        26 => Some(Num7),
        28 => Some(Num8),
        25 => Some(Num9),
        29 => Some(Num0),
        _ => None,
    };
    // W and Q by the character on a Latin layout (AZERTY's Q is where QWERTY's A is), by the
    // key — kVK_ANSI_W, kVK_ANSI_Q — where it types no ASCII letter (Cyrillic, Greek, …).
    let by_char = if chars.is_ascii() && !chars.is_empty() {
        match chars.to_ascii_lowercase().as_str() {
            "w" => Some(W),
            "q" => Some(Q),
            _ => None,
        }
    } else {
        match code {
            13 => Some(W),
            12 => Some(Q),
            _ => None,
        }
    };
    by_code.or(by_char)
}

/// The modifiers as egui-winit reports them on a Mac: ⌘ is `mac_cmd` and `command`.
fn modifiers_of(flags: NSEventModifierFlags) -> egui::Modifiers {
    let cmd = flags.contains(NSEventModifierFlags::Command);
    egui::Modifiers {
        alt: flags.contains(NSEventModifierFlags::Option),
        ctrl: flags.contains(NSEventModifierFlags::Control),
        shift: flags.contains(NSEventModifierFlags::Shift),
        mac_cmd: cmd,
        command: cmd,
    }
}

define_class!(
    /// A file view's `sopen-page` handler: each task to the view's table.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SopenScheme"]
    #[ivars = Weak<Inner>]
    struct Scheme;

    unsafe impl NSObjectProtocol for Scheme {}

    unsafe impl WKURLSchemeHandler for Scheme {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start_task(&self, _web: &WKWebView, task: &Task) {
            if let Some(inner) = self.ivars().upgrade() {
                inner.start(task);
            }
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop_task(&self, _web: &WKWebView, task: &Task) {
            if let Some(inner) = self.ivars().upgrade() {
                inner.stop(task);
            }
        }
    }
);

define_class!(
    /// A view's navigation delegate: the policy of §3.4 and §7, and its events.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SopenNavigation"]
    #[ivars = Weak<Inner>]
    struct Navigation;

    unsafe impl NSObjectProtocol for Navigation {}

    unsafe impl WKNavigationDelegate for Navigation {
        #[unsafe(method(webView:decidePolicyForNavigationAction:preferences:decisionHandler:))]
        fn decide_action(
            &self,
            _web: &WKWebView,
            action: &WKNavigationAction,
            preferences: &WKWebpagePreferences,
            handler: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy, NonNull<WKWebpagePreferences>)>,
        ) {
            let preferences_ptr = NonNull::from(preferences);
            // A closed view loads nothing more, whoever still holds it.
            let Some(inner) = self.ivars().upgrade().filter(|i| !i.closed.get()) else {
                handler.call((WKNavigationActionPolicy::Cancel, preferences_ptr));
                return;
            };
            // SAFETY: the action's fields, on the main thread.
            let (url, frame, clicked) = unsafe {
                let url = action
                    .request()
                    .URL()
                    .and_then(|u| u.absoluteString())
                    .map(|u| u.to_string())
                    .unwrap_or_default();
                let clicked = action.navigationType() == WKNavigationType::LinkActivated;
                (url, action.targetFrame(), clicked)
            };
            // No target frame: a new window, which this view never opens.
            let main = frame.as_ref().is_none_or(|f| unsafe { f.isMainFrame() });
            // A sealed view (its session ended) keeps nothing: its main frame's navigations and
            // any click are refused here; a subframe's other navigation is left, as a file
            // view's, to the rule lists — the seal's blocks everything (measured: none reached).
            let kept = !inner.sealed.get() && inner.scope.keeps(&url, main);
            // A subframe of a file view goes by its rule list; only a click out is the row's.
            let refused = !kept && (main || clicked);
            if !refused && frame.is_some() {
                // SAFETY: the preferences WebKit gave, for this navigation.
                unsafe { preferences.setAllowsContentJavaScript(inner.scripts.get()) };
                handler.call((WKNavigationActionPolicy::Allow, preferences_ptr));
                return;
            }
            handler.call((WKNavigationActionPolicy::Cancel, preferences_ptr));
            if refused {
                inner.events.send(Event::Refused {
                    target: url,
                    clicked,
                });
            } else if kept {
                // A link to a new window inside the scope opens in the view itself.
                inner.load_now(&url);
            }
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(
            &self,
            _web: &WKWebView,
            response: &WKNavigationResponse,
            handler: &block2::DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            // SAFETY: the response's fields, on the main thread.
            let (shows, main, mime, status) = unsafe {
                let main = response.isForMainFrame();
                let shows = response.canShowMIMEType();
                let response = response.response();
                let mime = response.MIMEType().map(|m| m.to_string());
                let status = response
                    .downcast_ref::<NSHTTPURLResponse>()
                    .map(|r| r.statusCode());
                (shows, main, mime.filter(|m| !m.is_empty()), status)
            };
            let error = status.filter(|s| *s >= 400);
            if self.ivars().upgrade().is_none_or(|i| i.closed.get()) {
                handler.call((WKNavigationResponsePolicy::Cancel,));
                return;
            }
            // An error with nothing to show (a 403 or 404 head) is no download: shown empty.
            let allow = shows || error.is_some();
            handler.call((if allow {
                WKNavigationResponsePolicy::Allow
            } else {
                WKNavigationResponsePolicy::Cancel
            },));
            let page = |i: Rc<Inner>| matches!(i.scope, Scope::Page(_));
            let page = self.ivars().upgrade().is_some_and(page);
            let line = match (shows, error) {
                (true, _) => return,
                (false, Some(code)) => format!("the page answered {code}"),
                (false, None) => match mime {
                    Some(mime) => format!("cannot show {mime}"),
                    // WebKit keeps no status of a scheme of ours; a file has a type there.
                    None if page => "the file is not there".to_string(),
                    None => "cannot show a response without a type".to_string(),
                },
            };
            if let Some(inner) = self.ivars().upgrade().filter(|_| main) {
                inner.events.send(Event::Failed(line));
            }
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn started(&self, _web: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.say(Event::Loading);
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn committed(&self, web: &WKWebView, _navigation: Option<&WKNavigation>) {
            if let Some(inner) = self.ivars().upgrade() {
                // SAFETY: the view's URL, on the main thread.
                let url = unsafe { web.URL() }
                    .and_then(|u| u.absoluteString())
                    .map(|u| u.to_string())
                    .unwrap_or_default();
                inner.events.send(Event::Document(inner.scope.document(&url)));
            }
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, _web: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.say(Event::Finished);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed_early(&self, _web: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            self.failed(error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed_late(&self, _web: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            self.failed(error);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn process_ended(&self, _web: &WKWebView) {
            self.say(Event::ProcessEnded);
        }
    }

    impl Navigation {
        /// WebKit's word (its delegate's private method, called when it responds) that a
        /// content rule acted on `url`: a blocked load counts on the row (§3.3). Private, so
        /// read defensively: any argument may be nil, and an action that does not answer
        /// `blockedLoad` counts nothing. Should WebKit stop calling it, no `Blocked` event is
        /// ever said — the blocking itself is the rule list's and does not depend on it.
        #[unsafe(method(_webView:contentRuleListWithIdentifier:performedAction:forURL:))]
        fn rule_acted(
            &self,
            _web: Option<&WKWebView>,
            _list: Option<&NSString>,
            action: Option<&AnyObject>,
            _url: Option<&NSURL>,
        ) {
            // SAFETY: a selector asked of an object only when it answers to it.
            let blocked = action.is_some_and(|action| unsafe {
                let answers: bool = msg_send![action, respondsToSelector: sel!(blockedLoad)];
                answers && msg_send![action, blockedLoad]
            });
            if let Some(inner) = self.ivars().upgrade().filter(|_| blocked) {
                inner.blocked.set(inner.blocked.get() + 1);
                inner.events.send(Event::Blocked(inner.blocked.get()));
            }
        }
    }
);

impl Navigation {
    fn say(&self, event: Event) {
        if let Some(inner) = self.ivars().upgrade().filter(|i| !i.closed.get()) {
            inner.events.send(event);
        }
    }

    /// A load failed: said, unless it was cancelled — a new load, or the policy's own cancel.
    fn failed(&self, error: &NSError) {
        let (domain, code) = (error.domain().to_string(), error.code());
        let cancelled = (domain == "NSURLErrorDomain" && code == -999)
            || (domain == "WebKitErrorDomain" && code == 102);
        if !cancelled {
            let why = error.localizedDescription();
            self.say(Event::Failed(format!("{why} ({domain} {code})")));
        }
    }
}

/// WebKit's context-menu items that would download or open a window (§3.2), by their
/// identifiers (WebKit's `_WKMenuItemIdentifier…` constants; their strings are checked against
/// WebKit's own in the tests).
const DROPPED_MENU_ITEMS: [&str; 7] = [
    "WKMenuItemIdentifierDownloadLinkedFile",
    "WKMenuItemIdentifierDownloadImage",
    "WKMenuItemIdentifierDownloadMedia",
    "WKMenuItemIdentifierOpenLinkInNewWindow",
    "WKMenuItemIdentifierOpenImageInNewWindow",
    "WKMenuItemIdentifierOpenMediaInNewWindow",
    "WKMenuItemIdentifierOpenFrameInNewWindow",
];

/// What a page from a session's context menu loses besides [`DROPPED_MENU_ITEMS`] (16 §6.1:
/// nothing handed off sopen): Share (measured on links and images: it hands the link to another
/// app) and Search With (the system's search, a browser).
const DROPPED_HELD_ITEMS: [&str; 2] = [
    "WKMenuItemIdentifierShareMenu",
    "WKMenuItemIdentifierSearchWeb",
];

/// `menu` without [`DROPPED_MENU_ITEMS`] (measured: WebKit's Download Linked File fetches the
/// link through the network, past the view's rule list and navigation policy), and in a held
/// view (`held`) without [`DROPPED_HELD_ITEMS`] either.
fn strip_menu(menu: &NSMenu, held: bool) {
    use objc2_app_kit::NSUserInterfaceItemIdentification;
    for item in menu.itemArray().iter() {
        let dropped = item.identifier().is_some_and(|id| {
            let id = id.to_string();
            DROPPED_MENU_ITEMS.contains(&id.as_str())
                || (held && DROPPED_HELD_ITEMS.contains(&id.as_str()))
        });
        if dropped {
            menu.removeItem(&item);
        }
    }
}

/// Whether `web` is a held view's (a page from a session).
fn is_held(web: &WKWebView) -> bool {
    PAGES.with(|pages| {
        pages
            .borrow()
            .values()
            .filter_map(Weak::upgrade)
            .any(|inner| {
                matches!(inner.scope, Scope::Held(_))
                    && inner
                        .web()
                        .is_some_and(|w| std::ptr::eq(Retained::as_ptr(&w), web))
            })
    })
}

/// A look at a context menu as it opens (the tests').
#[cfg(test)]
pub(super) type MenuHook = Box<dyn Fn(&NSMenu)>;

#[cfg(test)]
thread_local! {
    /// The tests' look at every context menu, as it opens (after [`strip_menu`]).
    pub(super) static MENU_HOOK: RefCell<Option<MenuHook>> = const { RefCell::new(None) };
}

define_class!(
    /// Every view's WKWebView: WebKit's own, its context menu without the items that would
    /// download or open a window ([`strip_menu`]).
    #[unsafe(super(WKWebView, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SopenPageView"]
    struct PageView;

    impl PageView {
        #[unsafe(method(willOpenMenu:withEvent:))]
        fn will_open_menu(&self, menu: &NSMenu, event: &NSEvent) {
            // SAFETY: WebKit's own handling first, on the main thread.
            let () = unsafe { msg_send![super(self), willOpenMenu: menu, withEvent: event] };
            let web: &WKWebView = objc2::ClassType::as_super(self);
            strip_menu(menu, is_held(web));
            #[cfg(test)]
            MENU_HOOK.with(|hook| {
                if let Some(hook) = &*hook.borrow() {
                    hook(menu);
                }
            });
        }
    }
);

define_class!(
    /// A preview's shield (§2.2): a transparent view over the page that is hit instead of it
    /// and does nothing with a click or a scroll.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "SopenShield"]
    struct Shield;

    impl Shield {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            false
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            false
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {}

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {}

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, _event: &NSEvent) {}

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _event: &NSEvent) {}

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, _event: &NSEvent) {}

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, _event: &NSEvent) {}

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, _event: &NSEvent) {}

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, _event: &NSEvent) {}

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, _event: &NSEvent) {}

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, _event: &NSEvent) {}

        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, _event: &NSEvent) {}
    }
);
