//! The platform between the passes, as far as an input method goes (12 E10, E20): winit 0.30.13's
//! macOS view turning the input method's calls for each key into `Ime` events, and egui-winit 0.37
//! acting on each pass's `PlatformOutput::ime` ([`Mac`]) — so a window's tests type Hangul the way
//! the platform sends it, and see each pass's output reach the input method.

use super::{Driver, Window};
use eframe::egui::output::IMEOutput;
use eframe::egui::{Event, ImeEvent, Key, Modifiers};

fn preedit(text: &str) -> Event {
    let n = text.chars().count();
    Event::Ime(ImeEvent::Preedit {
        text: text.into(),
        active_range_chars: (n > 0).then_some(n..n),
    })
}

fn commit(text: &str) -> Event {
    Event::Ime(ImeEvent::Commit(text.into()))
}

/// What the input method does with a key in `interpretKeyEvents` (winit's `view.rs:460-475`):
/// marks text, inserts it, or hands the key back (`doCommandBySelector:`).
#[derive(Debug, Clone, Copy)]
pub enum Call {
    Mark(&'static str),
    Insert(&'static str),
    Command,
}

pub use Call::{Command as Back, Insert, Mark};

/// A key, the text it types without the input method, and the input method's calls for it.
pub type Stroke = (Key, &'static str, &'static [Call]);

/// `한글 ` on the 2-set (두벌식) Korean input source: G K S R M F, then Space. Each finished
/// syllable is inserted as the next key starts another, which is marked; Space inserts the
/// last one and then itself. (The calls are what a composing input method makes; Apple's own
/// order of them is not read here.)
pub const HANGUL: [Stroke; 7] = [
    (Key::G, "g", &[Mark("ㅎ")]),
    (Key::K, "k", &[Mark("하")]),
    (Key::S, "s", &[Mark("한")]),
    (Key::R, "r", &[Insert("한"), Mark("ㄱ")]),
    (Key::M, "m", &[Mark("그")]),
    (Key::F, "f", &[Mark("글")]),
    (Key::Space, " ", &[Insert("글"), Insert(" ")]),
];

/// winit 0.30.13's macOS view's input method state (`view.rs:47-62`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    #[default]
    Disabled,
    Ground,
    Preedit,
    Committed,
}

/// The platform between the passes, as far as the input method goes: egui-winit 0.37's
/// `handle_platform_output` on each pass's `ime` (`src/lib.rs:1258-1283`) and winit 0.30.13's
/// macOS view (`src/platform_impl/macos/view.rs`) making the next pass's events of each key.
/// `heeds`: off, the input method stays allowed whatever the passes say — the events winit sends
/// while nothing interrupts it.
pub struct Mac {
    heeds: bool,
    /// egui-winit's `allow_ime`, and the view's `ime_allowed` with it.
    allowed: bool,
    /// The view's `marked_text`.
    pub marked: String,
    state: State,
    /// What egui-winit queued for the next pass.
    pub queued: Vec<Event>,
}

impl Mac {
    pub fn new(heeds: bool) -> Mac {
        Mac {
            heeds,
            allowed: !heeds,
            marked: String::new(),
            state: State::Disabled,
            queued: Vec::new(),
        }
    }

    /// After a pass (`lib.rs:1258-1283`): the input method allowed while `ime` is set; an
    /// interruption, asked for by a pass that did not toggle it, is off and on again.
    pub fn after(&mut self, ime: Option<&IMEOutput>) {
        if !self.heeds {
            return;
        }
        let allow = ime.is_some();
        let toggling = self.allowed != allow;
        if toggling {
            self.set_allowed(allow);
        }
        if ime.is_some_and(|i| !toggling && i.should_interrupt_composition) {
            self.set_allowed(false);
            self.set_allowed(true);
        }
    }

    /// `set_ime_allowed` (`view.rs:880-896`): off forgets the marked text. (The `Ime::Disabled`
    /// it queues egui-winit drops, `lib.rs:786`.)
    fn set_allowed(&mut self, on: bool) {
        if self.allowed == on {
            return;
        }
        self.allowed = on;
        if !on {
            self.marked.clear();
            self.state = State::Disabled;
        }
    }

    /// `keyDown:` (`view.rs:442-498`) of `key` with `mods`: the input method's `calls` while it
    /// is allowed; the key itself, with the text it types (`latin`), unless the input method took
    /// it (egui-winit's key then its text, `lib.rs:1155-1183`).
    pub fn down(&mut self, key: Key, mods: Modifiers, latin: &str, calls: &[Call]) {
        let old = self.state;
        let mut back = false;
        if self.allowed {
            for call in calls {
                match *call {
                    Mark(text) => self.mark(text),
                    Insert(text) => self.insert(text),
                    Back => back |= self.command(),
                }
            }
            if self.state == State::Committed {
                self.marked.clear();
            }
        }
        let had_ime_input = match self.state {
            State::Committed => {
                self.state = State::Ground;
                true
            }
            State::Preedit => true,
            now => now != old,
        };
        if !had_ime_input || back {
            self.queued.push(Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers: mods,
            });
            if !latin.is_empty() && !mods.command && !mods.ctrl {
                self.queued.push(Event::Text(latin.into()));
            }
        }
    }

    /// `keyUp:` (`view.rs:501-518`): a release only out of a composition.
    pub fn up(&mut self, key: Key, mods: Modifiers) {
        if matches!(self.state, State::Ground | State::Disabled) {
            self.queued.push(Event::Key {
                key,
                physical_key: Some(key),
                pressed: false,
                repeat: false,
                modifiers: mods,
            });
        }
    }

    /// `setMarkedText:` (`view.rs:270-335`).
    fn mark(&mut self, text: &str) {
        self.marked = text.to_string();
        self.state = match text.is_empty() {
            true => State::Ground,
            false => State::Preedit,
        };
        self.queued.push(preedit(text));
    }

    /// `insertText:` (`view.rs:393-416`): a commit only while there is marked text.
    pub fn insert(&mut self, text: &str) {
        let control = text.chars().next().is_some_and(char::is_control);
        if !self.marked.is_empty() && self.state != State::Disabled && !control {
            self.queued.push(preedit(""));
            self.queued.push(commit(text));
            self.state = State::Committed;
        }
    }

    /// `doCommandBySelector:` (`view.rs:421-437`): whether the key goes on to the window.
    fn command(&mut self) -> bool {
        if self.state == State::Committed {
            return false;
        }
        if !self.marked.is_empty() && self.state == State::Preedit {
            self.state = State::Ground;
        }
        true
    }
}

/// A pass as the test saw it: its events and what it put out for the input method.
pub struct Seen {
    pub events: Vec<Event>,
    pub ime: Option<IMEOutput>,
}

impl std::fmt::Debug for Seen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ime = self
            .ime
            .map(|i| (i.cursor_rect.min, i.should_interrupt_composition));
        write!(f, "{:?} → ime {ime:?}", self.events)
    }
}

impl Mac {
    /// One pass of `win` with what the platform queued, then the platform hears its output.
    pub fn pass<W: Window>(&mut self, drv: &mut Driver, win: &mut W, seen: &mut Vec<Seen>) {
        let events = std::mem::take(&mut self.queued);
        drv.frame(win, events.clone(), Modifiers::NONE);
        let ime = drv.ime;
        self.after(ime.as_ref());
        seen.push(Seen { events, ime });
    }

    /// Each stroke pressed, released and an idle pass after it.
    pub fn type_in<W: Window>(
        &mut self,
        drv: &mut Driver,
        win: &mut W,
        strokes: &[Stroke],
        seen: &mut Vec<Seen>,
    ) {
        for &(key, latin, calls) in strokes {
            self.down(key, Modifiers::NONE, latin, calls);
            self.pass(drv, win, seen);
            self.up(key, Modifiers::NONE);
            self.pass(drv, win, seen);
            self.pass(drv, win, seen);
        }
    }
}

/// The passes, one a line.
pub fn listed(seen: &[Seen]) -> String {
    (seen.iter().enumerate())
        .map(|(n, s)| format!("{n:2}: {s:?}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The passes that interrupted the composition.
pub fn interrupting(seen: &[Seen]) -> Vec<usize> {
    (seen.iter().enumerate())
        .filter(|(_, s)| s.ime.is_some_and(|i| i.should_interrupt_composition))
        .map(|(n, _)| n)
        .collect()
}
