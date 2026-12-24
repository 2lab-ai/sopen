//! 06 §7.2 W5b and §12's V12: large text by byte position. The file is the `Fake`'s, any size,
//! with its bytes written by a rule of the offset ([`Written`]) — a log of numbered lines, one
//! line with no end — so a 4 GiB file costs no memory and every row on screen can be checked
//! against the offset it was read from.

use super::*;
use crate::remote::{Completion, Ranged, Refused, RemoteFs, Reply, Stat, Ticket, Wake};
use crate::stream::Fetched;
use eframe::egui::{Event, Pos2};

/// What the bytes of a file are, by offset.
type Text = Arc<dyn Fn(u64, usize) -> Vec<u8> + Send + Sync>;

/// A `Fake` whose reads come back as `text` says: the transport is the Fake's own — its clock,
/// its link, its faults — and only the bytes of a reply are replaced.
struct Written {
    inner: Box<dyn Ranged>,
    text: Text,
}

impl Ranged for Written {
    fn path(&self) -> &str {
        self.inner.path()
    }
    fn opened(&self) -> Stat {
        self.inner.opened()
    }
    fn read(&mut self, off: u64, len: u32) -> Ticket {
        self.inner.read(off, len)
    }
    fn fstat(&mut self) -> Ticket {
        self.inner.fstat()
    }
    fn stat_path(&mut self) -> Ticket {
        self.inner.stat_path()
    }
    fn pending(&self) -> usize {
        self.inner.pending()
    }
    fn next(&mut self, timeout: Option<Duration>) -> Option<Completion> {
        let mut done = self.inner.next(timeout)?;
        if let (Asked::Read { off, .. }, Ok(Reply::Data(bytes))) = (done.asked, &done.reply) {
            done.reply = Ok(Reply::Data((self.text)(off, bytes.len()).into()));
        }
        Some(done)
    }
    fn waker(&self) -> Wake {
        self.inner.waker()
    }
    fn now(&self) -> Instant {
        self.inner.now()
    }
    fn reopen(self: Box<Self>, path: &str) -> std::result::Result<Box<dyn Ranged>, Refused> {
        let text = self.text;
        let inner = self.inner.reopen(path)?;
        Ok(Box::new(Written { inner, text }))
    }
    fn into_connection(self: Box<Self>) -> Box<dyn RemoteFs + Send> {
        self.inner.into_connection()
    }
    fn close(self: Box<Self>) {
        self.inner.close()
    }
}

/// A Source on a file of `size` bytes that reads as `text` says, on 06 §12's gate link.
fn written(size: u64, text: Text) -> Net {
    let (transport, control) = fake("/remote/file", FakeFile::pattern(size), gate());
    let base = transport.now() - control.elapsed();
    let transport: Box<dyn Ranged> = Box::new(Written {
        inner: transport,
        text: text.clone(),
    });
    let lines = Arc::new(Mutex::new(Vec::new()));
    let down = Arc::new(Mutex::new(None::<String>));
    let (sink, clock, again) = (lines.clone(), control.clone(), control.clone());
    let settings = Settings {
        poll_every: NEVER,
        stats: Some(Arc::new(move |line: &str| {
            sink.lock().unwrap().push(line.to_string())
        })),
        throttle: None,
        clock: Arc::new(move || base + clock.elapsed()),
    };
    let opening = Opening {
        label: "box:/remote/file".into(),
        began: Instant::now(),
        sniff: 0,
    };
    let reopens = Arc::new(AtomicUsize::new(0));
    let opens = reopens.clone();
    let (source, engine) = Source::build(
        transport,
        Box::new(move || {
            opens.fetch_add(1, Ordering::SeqCst);
            let inner = again.open()?;
            Ok(Box::new(Written {
                inner,
                text: text.clone(),
            }) as Box<dyn Ranged>)
        }),
        Arc::new(|| {}),
        opening,
        settings,
    );
    Net {
        source,
        engine,
        control,
        lines,
        down,
        reopens,
    }
}

/// Bytes `[off, off + len)` of a file made of `unit`-byte pieces, piece `i` being `piece(i)`.
fn pieces(off: u64, len: usize, unit: u64, piece: impl Fn(u64) -> Vec<u8>) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + unit as usize);
    let mut i = off / unit;
    let skip = (off % unit) as usize;
    while out.len() < len + skip {
        out.extend_from_slice(&piece(i));
        i += 1;
    }
    out.drain(..skip);
    out.truncate(len);
    out
}

/// Bytes in one line of [`log`].
const LINE: u64 = 64;

/// Line `i` (0-based) of the log, without its newline: 63 bytes.
fn log_line(i: u64) -> String {
    format!("line {i:012} {}", ".".repeat(45))
}

/// A log of numbered lines, each [`LINE`] bytes with its newline.
fn log() -> Text {
    Arc::new(|off, len| {
        pieces(off, len, LINE, |i| {
            let mut line = log_line(i).into_bytes();
            line.push(b'\n');
            line
        })
    })
}

/// The log, `size` bytes of it (a whole number of lines).
fn log_net(size: u64) -> Net {
    assert_eq!(size % LINE, 0);
    written(size, log())
}

/// Word `i` of [`endless`]: 16 bytes with its space.
fn word(i: u64) -> String {
    format!("w{i:014} ")
}

/// One line that never ends: numbered words, no newline anywhere.
fn endless() -> Text {
    Arc::new(|off, len| pieces(off, len, 16, |i| word(i).into_bytes()))
}

fn fetched(net: &Net) -> Fetched {
    net.source.stats().fetched
}

/// Nothing is on its way and nothing waits to be sent.
fn idle(net: &mut Net) -> bool {
    net.out() == 0 && !net.source.core().queued()
}

/// Passes and replies until the stream is idle — no request out, none queued — and the window
/// is ready, over several passes in a row (a worker may ask in between). Fails when that has
/// not come within `passes`.
fn quiesce(drv: &mut Driver, win: &mut TextWindow, net: &mut Net, passes: usize) {
    let mut calm = 0;
    for _ in 0..passes {
        drv.idle(win, 1);
        if net.reply() {
            calm = 0;
            continue;
        }
        if idle(net) && win.ready() {
            calm += 1;
            if calm >= 4 {
                return;
            }
        } else {
            calm = 0;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!(
        "not idle and ready within {passes} passes: {} out, queued {}, ready {}",
        net.out(),
        net.source.core().queued(),
        win.ready()
    );
}

/// The viewer on `net` with its first screen up and its 16 MiB pass done.
fn opened(net: &mut Net, name: &str) -> (TextWindow, Driver) {
    let mut win = net.window(name);
    let mut drv = Driver::new(800.0, 500.0);
    run(&mut drv, &mut win, net, "the first screen", |w, _| {
        has_rows(w)
    });
    let cap = HIGHLIGHT_MAX.min(net.source.size());
    run(&mut drv, &mut win, net, "the pass", |w, _| {
        w.doc.size() >= cap
    });
    net.settle();
    drv.idle(&mut win, 3);
    net.settle();
    drv.idle(&mut win, 2);
    (win, drv)
}

/// Cmd/Ctrl+G, `text`, Enter.
fn go_to(drv: &mut Driver, win: &mut TextWindow, text: &str) {
    drv.key(win, Key::G, command(false));
    drv.frame(win, vec![Event::Text(text.to_string())], Modifiers::NONE);
    drv.key(win, Key::Enter, Modifiers::NONE);
}

/// The gutter's texts of the last pass: what is painted left of the rows.
fn gutter(drv: &Driver, text_x: f32) -> Vec<String> {
    drv.texts()
        .into_iter()
        .filter(|(r, _, t)| r.right() < text_x && !t.is_empty())
        .map(|(_, _, t)| t)
        .collect()
}

/// **V12**, the open: a 4 GiB log shows its first screen from one block, and the background
/// pass then reads the first 16 MiB and no more.
#[test]
fn v12_a_4_gib_log_opens_from_one_block_and_its_pass_stops_at_16_mib() {
    bounded("v12 open", || {
        let size = 4u64 << 30;
        let mut net = log_net(size);
        let mut win = net.window("big.log");
        let mut drv = Driver::new(800.0, 500.0);
        run(&mut drv, &mut win, &mut net, "the first screen", |w, _| {
            has_rows(w)
        });
        assert_eq!(rows(&win)[0], log_line(0));
        net.out();
        assert_eq!(net.reads(), [(0, BLOCK as u32)], "one read before `first`");
        let first = net.line("first").expect("`first` is on the stats line");
        assert!(first.contains(" fetched=65536 "), "{first}");
        run(&mut drv, &mut win, &mut net, "the pass", |w, _| {
            w.doc.size() >= HIGHLIGHT_MAX
        });
        net.settle();
        drv.idle(&mut win, 3);
        net.settle();
        let got = fetched(&net);
        assert_eq!(got.bulk + got.demand, HIGHLIGHT_MAX, "{got:?}");
        assert!(got.bulk <= HIGHLIGHT_MAX);
        assert_eq!(got.total, HIGHLIGHT_MAX, "nothing past the first 16 MiB");
        assert!(
            says(&drv, "lines known to 16.8 MB of 4.3 GB"),
            "{:?}",
            painted(&drv)
        );
    });
}

/// **V12**, End and PgUp: End shows the file's last lines for at most two blocks of demand and
/// prefetch — asked at once, before any reply — with byte offsets in the gutter, the top bar
/// still saying how far the lines are known, and the text where it was. Each PgUp from there
/// costs at most one block of demand.
#[test]
fn v12_end_costs_two_blocks_and_shows_byte_offsets_and_pgup_one_block_a_page() {
    bounded("v12 end", || {
        let size = 4u64 << 30;
        let lines = size / LINE;
        let mut net = log_net(size);
        let (mut win, mut drv) = opened(&mut net, "big.log");
        // 26 rows of text, the page this test's blocks are counted for: 30 rows of cells less
        // the bar, the frame's two lines and the status row.
        drv.resize(800.0, 30.0 * 16.0);
        quiesce(&mut drv, &mut win, &mut net, 50);
        assert_eq!(win.visible, 26);
        let x = text_x(&drv, "line 000000000000");
        let before = fetched(&net);
        let sent = net.reads().len();
        drv.key(&mut win, Key::End, command(false));
        // The jump asks once: everything it needs is on its way before the first reply.
        net.out();
        let asked: Vec<(u64, u32)> = net.reads()[sent..].to_vec();
        assert_eq!(
            asked,
            [
                (size - 2 * BLOCK, BLOCK as u32),
                (size - BLOCK, BLOCK as u32)
            ],
            "the last two blocks, in one ask"
        );
        quiesce(&mut drv, &mut win, &mut net, 400);
        let visible = win.visible;
        let shown = rows(&win);
        let want: Vec<String> = (lines - visible..lines).map(log_line).collect();
        assert_eq!(shown, want, "the file's last lines");
        let after = fetched(&net);
        assert_eq!(after.bulk, before.bulk, "the pass read nothing more");
        assert_eq!(
            after.demand + after.prefetch - before.demand - before.prefetch,
            2 * BLOCK,
            "{after:?}"
        );
        // Byte offsets in the gutter, in the place the line numbers had; the text did not move.
        assert_eq!(text_x(&drv, &log_line(lines - 1)), x, "the gutter moved");
        let gutter = gutter(&drv, x);
        let first = format!("0x{:X}", (lines - visible) * LINE);
        let last = format!("0x{:X}", (lines - 1) * LINE);
        assert!(gutter.contains(&first), "{gutter:?}");
        assert!(gutter.contains(&last), "{gutter:?}");
        assert!(
            says(&drv, "lines known to 16.8 MB of 4.3 GB"),
            "{:?}",
            painted(&drv)
        );
        assert!(status(&drv).starts_with("bytes 0x"), "{}", status(&drv));
        assert!(!status(&drv).contains(" of "), "{}", status(&drv));
        // The events of the jump (06 §11).
        let input = net.line("input").expect("the jump is an `input`");
        assert!(input.contains(" place=0x"), "{input}");
        assert!(net.line("ready").is_some(), "its page is a `ready`");
        // PgUp, page after page: the lines before, a block of demand at most for each — on
        // past the two blocks End brought, so that pages do cost a block: the one before.
        let page = visible - 1;
        let mut top = lines - visible;
        let (mut paid, mut n) = (Vec::new(), 0u64);
        while paid.len() < 3 {
            n += 1;
            assert!(n < 400, "no page asked for a block before End's: {paid:?}");
            let (demand, sent) = (fetched(&net).demand, net.reads().len());
            drv.key(&mut win, Key::PageUp, Modifiers::NONE);
            quiesce(&mut drv, &mut win, &mut net, 400);
            top -= page;
            let want: Vec<String> = (top..top + visible).map(log_line).collect();
            assert_eq!(rows(&win), want, "PgUp {n}");
            let cost = fetched(&net).demand - demand;
            assert!(cost <= BLOCK, "PgUp {n} cost {cost} of demand");
            if cost > 0 {
                // The block before the page's first byte, and no other.
                let block = (top * LINE) / BLOCK * BLOCK;
                assert_eq!(net.reads()[sent..], [(block, BLOCK as u32)], "PgUp {n}");
                assert!(
                    block < size - 2 * BLOCK,
                    "a block End had brought was asked again"
                );
                paid.push(n);
            }
        }
        assert!(fetched(&net).bulk == before.bulk);
    });
}

/// **V12**, Go to a line past the lines known: the pass runs on from where it stopped, the
/// status row counts, and Esc stops it — nothing more is sent, and only what was on its way
/// arrives.
#[test]
fn v12_go_to_a_far_line_shows_progress_and_esc_stops_it() {
    bounded("v12 go to", || {
        let size = 4u64 << 30;
        let mut net = log_net(size);
        let (mut win, mut drv) = opened(&mut net, "big.log");
        let top = rows(&win);
        go_to(&mut drv, &mut win, "10000000");
        let mut said = false;
        for _ in 0..200 {
            drv.idle(&mut win, 1);
            said |= says(&drv, "indexing… ") && says(&drv, " of 4.3 GB");
            if said && win.doc.size() >= HIGHLIGHT_MAX + (8 << 20) {
                break;
            }
            net.reply();
        }
        assert!(said, "no progress on the status row: {:?}", painted(&drv));
        assert!(
            win.doc.size() > HIGHLIGHT_MAX,
            "the pass did not go on: {}",
            win.doc.size()
        );
        assert_eq!(rows(&win), top, "the page stays while the pass runs");
        drv.key(&mut win, Key::Escape, Modifiers::NONE);
        // What is on its way now is all that still arrives.
        let (sent, had) = (net.requests(), fetched(&net).total);
        net.settle();
        drv.idle(&mut win, 3);
        net.settle();
        drv.idle(&mut win, 3);
        assert_eq!(net.requests(), sent, "a request went out after Esc");
        let came = fetched(&net).total - had;
        assert!(came <= crate::stream::CAP_MAX, "{came} bytes after Esc");
        assert!(!says(&drv, "indexing… "), "{:?}", painted(&drv));
        assert_eq!(rows(&win), top, "the page stays");
        assert!(win.ready());
    });
}

/// Go to a line past the lines known, left to finish: the line is at the top with its number,
/// and the lines are known as far as it.
#[test]
fn go_to_a_line_past_the_prefix_indexes_as_far_as_it_and_shows_it() {
    bounded("go to line", || {
        let size = 64u64 << 20;
        let mut net = log_net(size);
        let (mut win, mut drv) = opened(&mut net, "big.log");
        // Line 300,001 (1-based) starts at 19.2 MB: past the 16 MiB the pass read.
        go_to(&mut drv, &mut win, "300001");
        quiesce(&mut drv, &mut win, &mut net, 4000);
        assert_eq!(rows(&win)[0], log_line(300_000));
        // One place asked for: one `input`, and the `ready` of its page after it (06 §11).
        let events: Vec<String> = net
            .lines
            .lock()
            .unwrap()
            .iter()
            .filter_map(|l| l.split(' ').nth(1).map(str::to_string))
            .filter(|e| e == "input" || e == "ready")
            .collect();
        assert_eq!(events, ["input", "ready"]);
        let x = text_x(&drv, &log_line(300_000));
        assert!(
            gutter(&drv, x).contains(&"300001".to_string()),
            "{:?}",
            gutter(&drv, x)
        );
        assert!(win.doc.size() >= 300_000 * LINE);
        // No further than the readahead of the pass that looked for it.
        assert!(
            fetched(&net).total <= 300_000 * LINE + crate::stream::CAP_MAX + 4 * BLOCK,
            "{:?}",
            fetched(&net)
        );
        // A line the index has goes there at once: nothing is asked for but its page.
        let had = fetched(&net).total;
        go_to(&mut drv, &mut win, "1001");
        quiesce(&mut drv, &mut win, &mut net, 400);
        assert_eq!(rows(&win)[0], log_line(1000));
        assert!(fetched(&net).total - had <= 3 * BLOCK);
    });
}

/// A jump asks once (06 §7.2): Go to a byte offset fetches the three blocks around it, all of
/// them on their way before the first reply, as demand, with no margin beside them — and the
/// line that holds the offset is at the top, by its byte offset.
#[test]
fn a_jump_asks_once_for_at_most_three_blocks() {
    bounded("a jump asks once", || {
        let size = 4u64 << 30;
        let mut net = log_net(size);
        let (mut win, mut drv) = opened(&mut net, "big.log");
        let x = text_x(&drv, "line 000000000000");
        let before = fetched(&net);
        let sent = net.reads().len();
        // 2 GiB, a grid point on and a little: 37 bytes into a line that starts on that grid
        // point. The 64 KiB before the grid point and the 64 KiB after it lie in three blocks.
        let block = 2u64 << 30;
        let grid = block + 16 * 1024;
        go_to(&mut drv, &mut win, &format!("0x{:X}", grid + 37));
        // What the pass of the key queued goes out: all of it, before any reply is taken.
        net.out();
        assert_eq!(
            net.reads()[sent..],
            [
                (block - BLOCK, BLOCK as u32),
                (block, BLOCK as u32),
                (block + BLOCK, BLOCK as u32)
            ],
            "three blocks, in one ask"
        );
        quiesce(&mut drv, &mut win, &mut net, 400);
        let line = grid / LINE;
        assert_eq!(rows(&win)[0], log_line(line));
        assert!(
            gutter(&drv, x).contains(&format!("0x{grid:X}")),
            "{:?}",
            gutter(&drv, x)
        );
        let after = fetched(&net);
        assert_eq!(after.demand - before.demand, 3 * BLOCK, "{after:?}");
        assert_eq!(after.prefetch, before.prefetch, "a margin was fetched");
        assert_eq!(after.bulk, before.bulk);
        assert_eq!(net.reads().len(), sent + 3);
    });
}

/// A line whose start is not within 64 KiB (06 §7.2): wrapped, its rows begin at the 16 KiB
/// grid point at or before the target and the status row says the start is not known;
/// unwrapped, the row is from the same grid point with `…` and its offset in the gutter, and
/// ↓ and ↑ step one grid point. Nothing of the line but those rows is read.
#[test]
fn a_jump_into_a_line_with_no_start_in_reach_begins_on_the_grid() {
    bounded("unknown line start", || {
        let size = 1u64 << 30;
        let mut net = written(size, endless());
        let mut win = net.window("one-line.txt");
        let mut drv = Driver::new(800.0, 500.0);
        run(&mut drv, &mut win, &mut net, "the first screen", |w, _| {
            has_rows(w)
        });
        assert!(rows(&win)[0].starts_with("w00000000000000 w00000000000001"));
        let before = fetched(&net);
        let grid = 512u64 << 20;
        go_to(&mut drv, &mut win, &format!("0x{:X}", grid + 5000));
        quiesce(&mut drv, &mut win, &mut net, 4000);
        // Wrapped: rows from the grid point, and the row the target is in at the top.
        let all = rows(&win).join(" ");
        let target = word((grid + 5000) / 16);
        assert!(
            rows(&win)[0].contains(target.trim_end()),
            "{:?}",
            rows(&win)[0]
        );
        assert!(!all.contains('\u{fffd}'), "a character was cut: {all}");
        assert!(
            says(&drv, "line start not known"),
            "{:?} {:?}",
            status(&drv),
            painted(&drv)
        );
        let after = fetched(&net);
        assert!(
            after.demand + after.prefetch - before.demand - before.prefetch <= 5 * BLOCK,
            "{after:?}"
        );
        // Unwrapped: one row, from the grid point.
        drv.key(&mut win, Key::W, Modifiers::NONE);
        quiesce(&mut drv, &mut win, &mut net, 4000);
        let row = rows(&win)[0].clone();
        assert!(row.starts_with(&word(grid / 16)), "{row}");
        let x = text_x(&drv, &row[..31]);
        let mark = |at: u64| format!("…0x{at:X}");
        assert!(
            gutter(&drv, x).contains(&mark(grid)),
            "{:?}",
            gutter(&drv, x)
        );
        // ↓: no line start within reach, so one grid point on; ↑ back, and one more back.
        let step = 16 * 1024;
        drv.key(&mut win, Key::ArrowDown, Modifiers::NONE);
        quiesce(&mut drv, &mut win, &mut net, 4000);
        assert!(rows(&win)[0].starts_with(&word((grid + step) / 16)));
        assert!(gutter(&drv, x).contains(&mark(grid + step)));
        for back in [grid, grid - step] {
            drv.key(&mut win, Key::ArrowUp, Modifiers::NONE);
            quiesce(&mut drv, &mut win, &mut net, 4000);
            assert!(
                rows(&win)[0].starts_with(&word(back / 16)),
                "{}",
                rows(&win)[0]
            );
            assert!(gutter(&drv, x).contains(&mark(back)));
        }
        // The line was never read whole: beside the pass's 16 MiB, only the pieces shown (a
        // page of them, one row each, is 16 KiB a row).
        let got = fetched(&net);
        assert!(got.bulk <= HIGHLIGHT_MAX, "{got:?}");
        assert!(got.demand + got.prefetch < 8 << 20, "{got:?}");
        assert!(win.doc.page_reads() < 16 << 20, "{}", win.doc.page_reads());
    });
}

/// Unwrapped, a long line can be scrolled through (06 §7.2): today it is cut at 4,096 bytes
/// and nothing past that can be reached. → moves by bytes of the line, End goes to the line's
/// end, Home back to its start — and the row shows the bytes there.
#[test]
fn an_unwrapped_long_line_scrolls_to_any_byte() {
    let tmp = tempfile::tempdir().unwrap();
    let words = 6_400u64;
    let mut body: Vec<u8> = (0..words).flat_map(|i| word(i).into_bytes()).collect();
    body.push(b'\n');
    body.extend_from_slice(b"the line after\n");
    let mut win = twin(tmp.path(), "long.txt", &body);
    let mut drv = Driver::new(800.0, 500.0);
    drv.until(&mut win, 60, |w| w.ready());
    drv.key(&mut win, Key::W, Modifiers::NONE);
    drv.until(&mut win, 60, |w| w.ready());
    assert!(rows(&win)[0].starts_with(&word(0)), "{:?}", rows(&win)[0]);
    assert_eq!(rows(&win)[1], "the line after");
    // → twice: 16 bytes on, one word.
    for _ in 0..2 {
        drv.key(&mut win, Key::ArrowRight, Modifiers::NONE);
    }
    drv.until(&mut win, 60, |w| w.ready());
    assert!(rows(&win)[0].starts_with(&word(1)), "{:?}", rows(&win)[0]);
    // End: the end of the line at the top, past the 4,096 bytes it used to be cut at.
    drv.key(&mut win, Key::End, Modifiers::NONE);
    drv.until(&mut win, 60, |w| w.ready());
    let row = rows(&win)[0].clone();
    assert!(
        row.trim_end().ends_with(word(words - 1).trim_end()),
        "{row}"
    );
    assert_eq!(rows(&win).len(), 2, "still the two lines: {:?}", rows(&win));
    assert!(
        !says(&drv, "bytes are cut"),
        "nothing is cut any more: {:?}",
        painted(&drv)
    );
    // ← comes back by as much; Home is the line's start again.
    drv.key(&mut win, Key::ArrowLeft, Modifiers::NONE);
    drv.until(&mut win, 60, |w| w.ready());
    assert_ne!(rows(&win)[0], row);
    drv.key(&mut win, Key::Home, Modifiers::NONE);
    drv.until(&mut win, 60, |w| w.ready());
    assert!(rows(&win)[0].starts_with(&word(0)));
}

/// The prefix grows from what the screen reads (06 §7.2): scrolling on past the 16 MiB the
/// pass read keeps line numbers in the gutter, because the screen's blocks are contiguous
/// with the lines known.
#[test]
fn the_lines_known_grow_with_the_screen_past_16_mib() {
    bounded("the prefix grows with the screen", || {
        let size = 64u64 << 20;
        let mut net = log_net(size);
        let (mut win, mut drv) = opened(&mut net, "big.log");
        assert_eq!(win.doc.size(), HIGHLIGHT_MAX);
        // The last lines known, then on from there.
        let last = HIGHLIGHT_MAX / LINE;
        go_to(&mut drv, &mut win, &last.to_string());
        quiesce(&mut drv, &mut win, &mut net, 400);
        assert_eq!(rows(&win)[0], log_line(last - 1));
        let x = text_x(&drv, &log_line(last - 1));
        for _ in 0..8 {
            drv.key(&mut win, Key::PageDown, Modifiers::NONE);
            quiesce(&mut drv, &mut win, &mut net, 400);
        }
        let page = win.visible - 1;
        let top = last - 1 + 8 * page;
        assert_eq!(rows(&win)[0], log_line(top));
        assert!(win.doc.size() > HIGHLIGHT_MAX, "{}", win.doc.size());
        assert!(
            gutter(&drv, x).contains(&(top + 1).to_string()),
            "{:?}",
            gutter(&drv, x)
        );
        // Not read through: only what the screen and its readahead brought in.
        assert!(
            fetched(&net).total <= HIGHLIGHT_MAX + (3 << 20),
            "{:?}",
            fetched(&net)
        );
        assert!(says(&drv, "lines known to "), "{:?}", painted(&drv));
    });
}

/// Bytes in a line of the first half of [`lopsided`], and of its second half.
const LONG: u64 = 4096;

/// Line `j` of the second half of [`lopsided`], without its newline.
fn short_line(j: u64) -> String {
    format!("B line {j:012} {}", ".".repeat(43))
}

/// A file whose bytes and lines are far apart: its first half is lines of [`LONG`] bytes, its
/// second half lines of [`LINE`] bytes. Half way through its bytes is 1.5 % of the way through
/// its lines, so a place found by lines is nowhere near the same place found by bytes.
fn lopsided(size: u64) -> Text {
    let half = size / 2;
    assert!(half.is_multiple_of(LONG) && half.is_multiple_of(LINE));
    Arc::new(move |off, len| {
        let end = off + len as u64;
        let mut out = Vec::with_capacity(len);
        if off < half {
            let n = (end.min(half) - off) as usize;
            out.extend(pieces(off, n, LONG, |i| {
                let mut line = format!("A line {i:012} ").into_bytes();
                line.resize(LONG as usize - 1, b'a');
                line.push(b'\n');
                line
            }));
        }
        if end > half {
            let from = off.max(half);
            out.extend(pieces(from - half, (end - from) as usize, LINE, |j| {
                let mut line = short_line(j).into_bytes();
                line.push(b'\n');
                line
            }));
        }
        out
    })
}

/// The scroll bar's column as the last pass painted it, and the share of the file (0 to 1) a
/// pointer at `y` on it stands for: the thumb's cell, centred on the pointer, along the track
/// between the two arrows.
fn bar_share(drv: &Driver, y: f32) -> (egui::Rect, f32) {
    // The column of cells from the bar's ↑ to its ↓.
    let p = crate::gui::chrome::PALETTE;
    let column = crate::gui::cells::layers(&drv.ctx)
        .iter()
        .find_map(|l| {
            let seen = l.seen();
            let a = l.buf.area;
            let bar =
                |s: &crate::gui::cells::Seen| (s.fg, s.bg) == (Some(p.track), Some(p.track_back));
            seen.iter().enumerate().find_map(|(dy, row)| {
                let dx = row.iter().position(|s| s.symbol == "↑" && bar(s))?;
                let down = (dy..seen.len()).find(|&k| seen[k][dx].symbol == "↓")?;
                let cells = crate::gui::cells::Cells::new(
                    a.x + dx as u16,
                    a.y + dy as u16,
                    1,
                    (down - dy + 1) as u16,
                );
                Some(l.rect(cells))
            })
        })
        .expect("the scroll bar");
    let cell = crate::gui::chrome::CELL.y;
    let cells = (column.height() / cell).round();
    let (top, room) = (column.top() + cell, cell * (cells - 2.0) - cell);
    (column, ((y - top - cell / 2.0) / room).clamp(0.0, 1.0))
}

/// The byte of a file of `size` bytes that share `at` of it is, as a jump takes it.
fn byte_at(size: u64, at: f32) -> u64 {
    ((size as f64 * f64::from(at)) as u64).min(size - 1)
}

/// The blocks a jump to byte `x` asks for: those the 64 KiB before the grid point at or
/// before `x` and the 64 KiB after it lie in.
fn jump_blocks(x: u64, size: u64) -> Vec<(u64, u32)> {
    let grid = x / GRID * GRID;
    let (first, last) = (
        grid.saturating_sub(SPAN) / BLOCK,
        ((grid + SPAN).min(size) - 1) / BLOCK,
    );
    (first..=last).map(|b| (b * BLOCK, BLOCK as u32)).collect()
}

/// The `input` lines on the stats line so far.
fn inputs(net: &Net) -> Vec<String> {
    let lines = net.lines.lock().unwrap();
    lines
        .iter()
        .filter(|l| l.starts_with("stream input "))
        .cloned()
        .collect()
}

/// The scroll bar is by bytes while the line count is not known (06 §7.2), and a click on it
/// is a jump: the page is the one at that share of the file's bytes — in a file where that is
/// nowhere near the same share of its lines — for one ask of the blocks around that byte.
#[test]
fn the_scroll_bar_jumps_by_bytes_while_the_line_count_is_unknown() {
    bounded("the scroll bar", || {
        let size = 4u64 << 30;
        let half = size / 2;
        let mut net = written(size, lopsided(size));
        let (mut win, mut drv) = opened(&mut net, "big.log");
        let (column, _) = bar_share(&drv, 0.0);
        // Six tenths of the way down the bar.
        let y = column.top() + column.height() * 0.6;
        let (_, share) = bar_share(&drv, y);
        assert!((0.55..0.65).contains(&share), "{share}");
        let byte = byte_at(size, share);
        let line = (byte - half) / LINE;
        // The same share of the file's lines is more than a tenth of the file away.
        let (long, short) = (half / LONG, half / LINE);
        let by_lines = ((long + short) as f64 * f64::from(share)) as u64;
        assert!(by_lines > long, "{by_lines}");
        let there = half + (by_lines - long) * LINE;
        assert!(there.abs_diff(byte) > size / 10, "{there:#x} and {byte:#x}");
        let before = fetched(&net);
        let sent = net.reads().len();
        drv.click(&mut win, Pos2::new(column.center().x, y));
        // All of the jump's blocks are on their way before the first reply.
        net.out();
        let asked = jump_blocks(byte, size);
        assert_eq!(net.reads()[sent..], asked, "the jump's one ask");
        quiesce(&mut drv, &mut win, &mut net, 400);
        assert_eq!(
            rows(&win)[0],
            short_line(line),
            "the line byte {byte:#x} is in"
        );
        assert_eq!(net.reads()[sent..], asked, "nothing more was asked for");
        let after = fetched(&net);
        assert_eq!(
            after.demand + after.prefetch - before.demand - before.prefetch,
            asked.len() as u64 * BLOCK,
            "{after:?}"
        );
        assert_eq!(after.bulk, before.bulk);
        let place = inputs(&net).pop().expect("the click is an `input`");
        assert!(place.ends_with(&format!(" place={byte:#x}")), "{place}");
        // The thumb is where the page is, by bytes: where the pointer was.
        let thumb = crate::gui::chrome::PALETTE.thumb;
        let at = drv
            .rects()
            .into_iter()
            .find(|(_, fill, _)| *fill == thumb)
            .map(|(r, _, _)| r.center().y)
            .expect("the thumb");
        assert!((at - y).abs() <= 12.0, "thumb at {at}, clicked at {y}");
    });
}

/// The `\r` of a line that ends far away is not looked for before its last row is on screen
/// (06 §7.2): through an index that names bytes not yet fetched, the first screen of a 300 KB
/// CRLF line fetches its first block and not its last — and the row that holds the line's end
/// drops the `\r`.
#[test]
fn the_cr_of_a_far_line_end_is_not_fetched_before_its_last_row() {
    bounded("the \\r probe", || {
        let mut body = "word ".repeat(60_000).into_bytes();
        body.extend_from_slice(b"the end\r\nand the next line\r\n");
        let mut net = net(&body, gate());
        let doc = indexed(&net, &body);
        let mut win = TextWindow::new(doc, "box:/remote/file".into(), "crlf.txt", Vec::new());
        win.first = true;
        let mut drv = Driver::new(800.0, 500.0);
        run(&mut drv, &mut win, &mut net, "the first screen", |w, _| {
            has_rows(w)
        });
        net.settle();
        drv.idle(&mut win, 2);
        net.settle();
        // Everything read for the first rows: the line's first block, and nothing of its end.
        assert_eq!(net.reads(), [(0, BLOCK as u32)], "the first screen's reads");
        assert_eq!(net.fetched(), BLOCK);
        // The line's last rows, then the next line: no `\r` is shown (it would be `♪`).
        drv.key(&mut win, Key::End, Modifiers::NONE);
        quiesce(&mut drv, &mut win, &mut net, 400);
        let shown = rows(&win);
        assert!(
            shown.iter().any(|r| r.trim_end().ends_with("the end")),
            "{shown:?}"
        );
        assert!(shown.iter().all(|r| !r.contains('♪')), "{shown:?}");
        drv.key(&mut win, Key::End, command(false));
        quiesce(&mut drv, &mut win, &mut net, 400);
        let shown = rows(&win);
        assert_eq!(shown.last().map(String::as_str), Some("and the next line"));
        assert!(shown.iter().all(|r| !r.contains('♪')), "{shown:?}");
    });
}

/// A diff of a little over 17 MiB in added lines of about a kilobyte, and each line's first
/// byte. (A diff: its grammar parses a megabyte in a fraction of a second, where Rust's takes
/// seven — and a page below 16 MiB is highlighted only once every line before it is parsed.)
fn big_diff() -> (String, Vec<u64>) {
    let filler = "x".repeat(1000);
    let (mut body, mut starts) = (String::new(), Vec::new());
    let mut i = 0;
    while (body.len() as u64) < HIGHLIGHT_MAX + (1 << 20) {
        starts.push(body.len() as u64);
        body.push_str(&format!("+k{i:06} {filler}\n"));
        i += 1;
    }
    starts.push(body.len() as u64);
    body.push_str(" the end\n");
    (body, starts)
}

/// Some line on the page has more than one colour.
fn coloured(win: &TextWindow) -> bool {
    colors(win).iter().any(|line| {
        let distinct: std::collections::HashSet<_> = line.iter().collect();
        distinct.len() >= 2
    })
}

/// The first line (0-based) of `starts` that begins at or after byte `at`.
fn line_from(starts: &[u64], at: u64) -> u64 {
    starts.partition_point(|s| *s < at) as u64
}

/// 06 Tensions, settled: a local file over 16 MiB keeps its whole-file pass — every byte is
/// indexed before its first screen, and every line has its number — and it is highlighted as
/// a stream is: over its first 16 MiB — a page past 4 MiB and one just below 16 MiB are
/// coloured — and plain from the first line past them.
#[test]
fn a_local_file_over_16_mib_is_indexed_whole_and_highlighted_over_its_first_16_mib() {
    let tmp = tempfile::tempdir().unwrap();
    let (body, starts) = big_diff();
    let total = body.len() as u64;
    let lines = body.lines().count() as u64;
    let mut win = twin(tmp.path(), "big.diff", body.as_bytes());
    // The pass read the whole file, once, before the window was made.
    let read: u64 = index_reads(&tmp.path().join("big.diff"))
        .iter()
        .map(|r| r.1)
        .sum();
    assert_eq!(read, total);
    assert_eq!(win.doc.line_count(), lines);
    assert!(win.doc.whole());
    let mut drv = Driver::new(800.0, 500.0);
    // (Ready means the page asked of the highlighter has come back; the colours are waited
    // for all the same, so that a slow machine fails on the assertion that names them.)
    drv.until(&mut win, 120, |w| w.ready() && coloured(w));
    assert!(coloured(&win), "the first page is plain");
    assert!(
        !says(&drv, "shown without highlighting"),
        "{:?}",
        painted(&drv)
    );
    assert!(says(
        &drv,
        &format!("{} lines", crate::gui::hex::grouped(lines))
    ));
    // Past 4 MiB, and the last lines below 16 MiB: coloured.
    for at in [5 << 20, HIGHLIGHT_MAX - 3 * SPAN] {
        let line = line_from(&starts, at);
        go_to(&mut drv, &mut win, &(line + 1).to_string());
        drv.until(&mut win, 300, |w| {
            w.ready() && w.line == Some(line) && coloured(w)
        });
        assert!(rows(&win)[0].starts_with(&format!("+k{line:06} ")));
        assert!(coloured(&win), "plain at byte {at}, below 16 MiB");
    }
    // From the first line past 16 MiB: plain, with its line number.
    let line = line_from(&starts, HIGHLIGHT_MAX);
    go_to(&mut drv, &mut win, &(line + 1).to_string());
    drv.until(&mut win, 60, |w| w.ready() && w.line == Some(line));
    drv.idle(&mut win, 3);
    assert!(rows(&win)[0].starts_with(&format!("+k{line:06} ")));
    assert!(!coloured(&win), "highlighted past 16 MiB");
    let x = text_x(&drv, &rows(&win)[0]);
    assert!(gutter(&drv, x).contains(&(line + 1).to_string()));
    // And the end.
    drv.key(&mut win, Key::End, command(false));
    drv.until(&mut win, 60, |w| w.ready());
    drv.idle(&mut win, 3);
    assert_eq!(rows(&win).last().map(String::as_str), Some(" the end"));
    assert!(!coloured(&win), "highlighted past 16 MiB");
}

/// A pass over nothing yet.
fn scan() -> Scan {
    Scan {
        marks: vec![Mark { line: 0, offset: 0 }],
        ..Scan::default()
    }
}

/// The most the index of `size` bytes of text may take (06 §7.2): 16 MiB, or — past the
/// 21 GiB where that is more — three marks to each 64 KiB.
fn index_bound(size: u64) -> usize {
    let marks = MARKS_MAX.max(3 * size.div_ceil(SPAN) as usize + 1);
    marks * std::mem::size_of::<Mark>()
}

/// The index of a file of `size` bytes whose lines are `shape`'s, over and over: runs of
/// `(count, width)` lines. Made as the pass makes it, a mark at a time, without the bytes.
fn index_of(size: u64, shape: &[(u64, u64)]) -> Scan {
    let mut scan = scan();
    'file: loop {
        for &(count, width) in shape {
            let left = (size - scan.at) / width;
            if left == 0 {
                break 'file;
            }
            scan.lines_of(count.min(left), width, size);
        }
    }
    scan
}

/// Every line start that is not a mark lies less than a span past the mark before it: what
/// finding a line through the index relies on (it reads at most a span).
fn assert_in_reach(marks: &[Mark], starts: &[u64]) {
    let mut k = 0;
    for (line, &start) in starts.iter().enumerate() {
        while k + 1 < marks.len() && marks[k + 1].line <= line as u64 {
            k += 1;
        }
        let mark = marks[k];
        assert!(mark.offset <= start, "line {line}");
        if mark.line == line as u64 {
            assert_eq!(mark.offset, start, "the mark of line {line}");
        } else {
            assert!(
                start - mark.offset < SPAN,
                "line {line} starts {} past its mark",
                start - mark.offset
            );
        }
    }
}

/// The marks the test's shortcut gives are the marks the pass gives the same bytes.
#[test]
fn the_index_without_its_bytes_is_the_index_of_the_bytes() {
    for limit in [0, 64, 500] {
        for shape in [
            vec![(1_000_000u64, 1u64)],
            vec![(30_000, 37)],
            vec![(300, 1), (1, 70_000), (255, 3), (2, 40_000)],
            vec![(257, 255), (1, 65_536)],
        ] {
            let size: u64 = 3 * shape.iter().map(|(n, w)| n * w).sum::<u64>() + 1;
            let mut fast = Scan { limit, ..scan() };
            let mut slow = Scan { limit, ..scan() };
            for _ in 0..3 {
                for &(count, width) in &shape {
                    fast.lines_of(count, width, size);
                    let mut line = vec![b'x'; width as usize];
                    line[width as usize - 1] = b'\n';
                    for _ in 0..count {
                        slow.feed(&line, size);
                    }
                }
            }
            assert_eq!((fast.at, fast.line), (slow.at, slow.line));
            assert_eq!(fast.marks, slow.marks, "limit {limit}, {shape:?}");
            assert_eq!(fast.held, slow.held);
            assert_eq!(fast.spacing(), slow.spacing());
        }
    }
}

/// **V12**, the index: 4 GiB of empty lines — a mark every 256 bytes as the index was,
/// 268 MB of them — stay within 16 MiB of index.
#[test]
fn v12_the_index_of_4_gib_of_empty_lines_stays_within_16_mib() {
    let size = 4u64 << 30;
    let scan = index_of(size, &[(size, 1)]);
    assert_eq!((scan.at, scan.line), (size, size));
    // The most room the index was ever allocated, across its thinnings: not its length.
    assert!(scan.thinned >= 4, "thinned {} times", scan.thinned);
    let bytes = scan.peak.max(scan.marks.capacity()) * std::mem::size_of::<Mark>();
    assert!(bytes <= 16 << 20, "{bytes} bytes allocated for the index");
    assert!(scan.marks.len() > MARKS_MAX / 4, "{}", scan.marks.len());
}

/// The index's memory is bounded (06 §7.2, §10), whatever the lines: for a 24 GB text file it
/// is at most 17.6 MB — 16 MiB, or three marks to each 64 KiB where that is more — and there
/// is one copy of it. Lines of nothing, a log's, the shapes that keep the most marks.
#[test]
fn the_index_of_a_24_gb_file_is_bounded_whatever_its_lines() {
    let shapes: [&[(u64, u64)]; 7] = [
        // Empty lines: the most lines a file can have.
        &[(u64::MAX, 1)],
        // A log.
        &[(u64::MAX, 64)],
        &[(u64::MAX, 200)],
        // 256 lines in a kilobyte, then a line that ends a span on: two marks to a span,
        // neither of which may go.
        &[(256, 1), (1, 65_536)],
        &[(255, 1), (1, 65_281)],
        &[(256, 4), (1, 64_512)],
        // Long lines only: a mark each.
        &[(u64::MAX, 70_000)],
    ];
    for size in [24_000_000_000u64, 24 << 30, 64 << 30] {
        for shape in shapes {
            let scan = index_of(size, shape);
            // What was allocated at its most, during the pass and after it.
            let bytes = scan.peak.max(scan.marks.capacity()) * std::mem::size_of::<Mark>();
            assert!(
                bytes <= index_bound(size),
                "{size} bytes of {shape:?}: {bytes} bytes allocated for the index, over {}",
                index_bound(size)
            );
        }
    }
    assert_eq!(index_bound(24_000_000_000), 17_578_144);
    assert_eq!(index_bound(4 << 30), 16 << 20);
    assert_eq!(std::mem::size_of::<Mark>(), 16);
}

/// A thinned index still finds every line (06 §7.2): no line start is a span or more past the
/// mark before it, the lines read through it are the file's, and the document holds the one
/// copy of the marks.
#[test]
fn a_thinned_index_still_finds_every_line() {
    let tmp = tempfile::tempdir().unwrap();
    let mut body = Vec::new();
    for i in 0..9_000u32 {
        match i % 700 {
            0 => body.extend_from_slice("long ".repeat(15_000).as_bytes()),
            1..=300 => {}
            _ => body.extend_from_slice(format!("line {i}").as_bytes()),
        }
        body.push(b'\n');
    }
    let path = tmp.path().join("mixed.txt");
    std::fs::write(&path, &body).unwrap();
    let mut doc = TextDoc::open(&path).unwrap();
    let whole = doc.marks.clone();
    let mut thin = Scan {
        limit: 24,
        ..scan()
    };
    for piece in body.chunks(10_007) {
        thin.feed(piece, body.len() as u64);
    }
    assert!(thin.spacing() > BLOCK_LINES, "the index was never thinned");
    assert!(
        thin.marks.len() < whole.len(),
        "{} of {}",
        thin.marks.len(),
        whole.len()
    );
    let starts: Vec<u64> = std::iter::once(0)
        .chain(
            body.iter()
                .enumerate()
                .filter(|(_, b)| **b == b'\n')
                .map(|(i, _)| i as u64 + 1),
        )
        .filter(|s| *s < body.len() as u64)
        .collect();
    assert_in_reach(&whole, &starts);
    assert_in_reach(&thin.marks, &starts);
    // Read through the thinned index: the same lines, at the same places.
    let want = doc.read_lines(0, 9_000).unwrap();
    // (Whether a line's last byte was looked at depends on where the marks are: not compared.)
    let place = |s: &Span| (s.line, s.start, s.len, s.next);
    let places = doc.spans(0, 9_000).unwrap();
    doc.install(&thin);
    assert_eq!(doc.line_count(), 9_000);
    assert_eq!(doc.read_lines(0, 9_000).unwrap(), want);
    let thinned = doc.spans(0, 9_000).unwrap();
    assert_eq!(
        thinned.iter().map(place).collect::<Vec<_>>(),
        places.iter().map(place).collect::<Vec<_>>()
    );
    for line in [0u64, 1, 299, 700, 701, 4_321, 8_999] {
        let alone = doc.read_lines(line, 1).unwrap();
        assert_eq!(alone[0], want[line as usize], "line {line}");
        let at = places[line as usize].start;
        assert_eq!(doc.span_at(at).unwrap().unwrap().line, Some(line));
    }
}

/// The index has one copy (06 §7.2): a stream's pass adds to the document's marks and keeps
/// none of its own, and the highlighter's copy is of the first 16 MiB only.
#[test]
fn the_index_is_held_once_and_the_highlighter_has_the_first_16_mib_of_it() {
    bounded("one copy of the index", || {
        let size = 24u64 << 20;
        let mut net = log_net(size);
        let (mut win, mut drv) = opened(&mut net, "big.log");
        // The pass's 16 MiB, then on to 22 MiB by Go to.
        go_to(&mut drv, &mut win, "350000");
        quiesce(&mut drv, &mut win, &mut net, 4000);
        assert_eq!(rows(&win)[0], log_line(349_999));
        let Backing::Stream(stream) = &win.doc.backing else {
            unreachable!("a streamed document");
        };
        assert_eq!(
            stream.scan.marks.capacity(),
            0,
            "the pass kept marks, or room for them, of its own"
        );
        // The document's allocation, the pass's included, is within the bound.
        let room = win.doc.marks.capacity() + stream.scan.marks.capacity();
        assert!(room * std::mem::size_of::<Mark>() <= index_bound(size));
        assert!(
            room <= 2 * win.doc.marks() + 64,
            "{room} for {}",
            win.doc.marks()
        );
        assert!(win.doc.marks() >= 350_000 / 256);
        let copy = win.doc.share_first(HIGHLIGHT_MAX).unwrap();
        assert!(copy.size() <= HIGHLIGHT_MAX, "{}", copy.size());
        assert!(copy.size() > HIGHLIGHT_MAX - 2 * SPAN, "{}", copy.size());
        assert_eq!(copy.line_count(), copy.size() / LINE);
        assert!(copy.marks() <= (HIGHLIGHT_MAX / LINE / BLOCK_LINES) as usize + 1);
        assert!(copy.marks() < win.doc.marks());
    });
}

/// Go to a line whose start is known reads nothing through (06 §7.2): line 1 of a file that
/// is one endless line is its first byte — the pass is not sent to look for the line's end.
/// And what is neither a line number nor an offset is said, and goes nowhere.
#[test]
fn go_to_reads_through_only_for_a_line_past_the_lines_known() {
    bounded("go to, lines known", || {
        let size = 1u64 << 30;
        let mut net = written(size, endless());
        let (mut win, mut drv) = opened(&mut net, "one-line.txt");
        go_to(&mut drv, &mut win, &format!("0x{:X}", 300u64 << 20));
        quiesce(&mut drv, &mut win, &mut net, 400);
        assert!(!rows(&win)[0].starts_with(&word(0)));
        let had = fetched(&net);
        go_to(&mut drv, &mut win, "1");
        quiesce(&mut drv, &mut win, &mut net, 400);
        assert!(rows(&win)[0].starts_with(&word(0)), "{:?}", rows(&win)[0]);
        assert!(!says(&drv, "indexing… "), "{:?}", painted(&drv));
        let got = fetched(&net);
        assert_eq!(got.bulk, had.bulk, "the pass read on");
        assert!(got.total - had.total <= 4 * BLOCK, "{got:?}");
        // Not a place: said, and the page stays.
        let before = rows(&win);
        go_to(&mut drv, &mut win, "half way");
        quiesce(&mut drv, &mut win, &mut net, 50);
        assert!(
            says(
                &drv,
                "Go to: 'half way' is not a line number or a 0x… offset"
            ),
            "{:?}",
            painted(&drv)
        );
        assert_eq!(rows(&win), before);
        // Esc leaves the field: nothing goes anywhere, and the keys are the window's again.
        drv.key(&mut win, Key::G, command(false));
        drv.frame(
            &mut win,
            vec![Event::Text("0x100000".into())],
            Modifiers::NONE,
        );
        assert!(says(&drv, "Go to"), "{:?}", painted(&drv));
        drv.key(&mut win, Key::Escape, Modifiers::NONE);
        quiesce(&mut drv, &mut win, &mut net, 50);
        assert_eq!(rows(&win), before);
        assert!(win.goto.is_none());
    });
}

/// While the Go to field has the typing, the window's keys are not its own: a `w` typed there
/// does not switch wrapping.
#[test]
fn typing_in_go_to_is_not_the_windows_keys() {
    bounded("go to, typing", || {
        let mut net = log_net(1 << 20);
        let (mut win, mut drv) = opened(&mut net, "small.log");
        assert!(win.wrap);
        drv.key(&mut win, Key::G, command(false));
        drv.frame(&mut win, vec![Event::Text("w".into())], Modifiers::NONE);
        drv.key(&mut win, Key::W, Modifiers::NONE);
        drv.key(&mut win, Key::End, Modifiers::NONE);
        assert!(win.wrap, "a key typed in the field switched wrapping");
        assert_eq!(
            rows(&win)[0],
            log_line(0),
            "End in the field moved the page"
        );
        drv.key(&mut win, Key::Escape, Modifiers::NONE);
        drv.key(&mut win, Key::W, Modifiers::NONE);
        assert!(!win.wrap, "the keys are the window's again");
    });
}

/// The thumb dragged along the scroll bar of a stream fetches only where it has rested 100 ms, or
/// is let go (06 §7.2, §11: a place it only passes is not an `input`) — the hex viewer's rule.
/// (Until M40-bars it fetched nothing before it was let go, and this test held it to that.)
/// Passing, with the transport pumped, nothing is asked for and the page stays; rested, it is one
/// jump, to the byte under the pointer, and the text is there with the button still down. A place
/// it leaves before its demand went out is never asked for. Let go, it is one jump at once; let go
/// where it had rested, none.
#[test]
fn a_dragged_thumb_jumps_only_where_it_rests_or_is_let_go() {
    bounded("the thumb, dragged", || {
        let size = 4u64 << 30;
        let half = size / 2;
        let mut net = written(size, lopsided(size));
        let (mut win, mut drv) = opened(&mut net, "big.log");
        let (column, _) = bar_share(&drv, 0.0);
        let x = column.center().x;
        let (from, to) = (column.top() + 40.0, column.top() + column.height() * 0.8);
        let there = |drv: &Driver, y: f32| byte_at(size, bar_share(drv, y).1);
        let page = rows(&win);
        let (sent, marked) = (net.requests(), inputs(&net).len());
        drv.move_to(&mut win, Pos2::new(x, from));
        drv.press(&mut win, egui::PointerButton::Primary);
        for step in 1..=8 {
            let y = from + (to - from) * step as f32 / 8.0;
            drv.move_to(&mut win, Pos2::new(x, y));
            net.settle();
        }
        // Held where it stopped, not yet for 100 ms of the window's clock.
        for _ in 0..4 {
            drv.idle(&mut win, 1);
            net.settle();
        }
        assert!(win.drag.is_some(), "the thumb is not being dragged");
        assert!(idle(&mut net));
        assert_eq!(
            net.requests(),
            sent,
            "a place the thumb passed was asked for"
        );
        assert_eq!(
            inputs(&net).len(),
            marked,
            "a place the thumb passed is an `input`"
        );
        assert_eq!(rows(&win), page, "the page moved under the drag");
        // The thumb itself is where the pointer is.
        let thumb = crate::gui::chrome::PALETTE.thumb;
        let thumb_at = |drv: &Driver| {
            let mut rects = drv.rects().into_iter();
            let (r, ..) = rects.find(|(_, fill, _)| *fill == thumb).expect("a thumb");
            r.center().y
        };
        let at = thumb_at(&drv);
        assert!((at - to).abs() <= 12.0, "thumb at {at}, pointer at {to}");
        // Rested: one jump, to the byte of that place, and its rows come with the button down.
        let byte = there(&drv, to);
        let reads = net.reads().len();
        drv.idle(&mut win, 4);
        net.out();
        let asked = jump_blocks(byte, size);
        assert_eq!(net.reads()[reads..], asked, "the jump's one ask");
        let now = inputs(&net);
        assert_eq!(now.len(), marked + 1, "one `input`");
        assert!(
            now[marked].ends_with(&format!(" place={byte:#x}")),
            "{now:?}"
        );
        quiesce(&mut drv, &mut win, &mut net, 400);
        assert_eq!(rows(&win)[0], short_line((byte - half) / LINE));
        assert_eq!(net.reads()[reads..], asked, "nothing more was asked for");
        assert!(win.drag.is_some(), "still held");
        // Rested elsewhere, and left before the demand went out: it never does.
        let left = column.top() + column.height() * 0.6;
        drv.move_to(&mut win, Pos2::new(x, left));
        drv.idle(&mut win, 7);
        assert_eq!(inputs(&net).len(), marked + 2, "it had rested");
        let on = column.top() + column.height() * 0.7;
        drv.move_to(&mut win, Pos2::new(x, on));
        net.settle();
        assert_eq!(net.reads()[reads..], asked, "left before it was sent");
        // Let go: one jump at once.
        let byte = there(&drv, on);
        let reads = net.reads().len();
        drv.release(&mut win, egui::PointerButton::Primary);
        net.out();
        let asked = jump_blocks(byte, size);
        assert_eq!(net.reads()[reads..], asked, "let go");
        quiesce(&mut drv, &mut win, &mut net, 400);
        assert_eq!(rows(&win)[0], short_line((byte - half) / LINE));
        assert_eq!(inputs(&net).len(), marked + 3);
        assert_eq!(net.reads()[reads..], asked, "nothing more was asked for");
        assert!(win.drag.is_none());
        // Rested, then let go there: asked for once.
        let on = Pos2::new(x, column.top() + column.height() * 0.9);
        drv.move_to(&mut win, on);
        drv.press(&mut win, egui::PointerButton::Primary);
        drv.idle(&mut win, 7);
        drv.release(&mut win, egui::PointerButton::Primary);
        quiesce(&mut drv, &mut win, &mut net, 400);
        assert_eq!(inputs(&net).len(), marked + 4);
    });
}

/// The same over a stream, the thumb held and the page asked for still on its way (10 §6): the
/// wheel turned, or Cmd/Ctrl+End pressed, and the pointer moved a point — before that page is here,
/// or once it is; wrapped and not. The drag goes on from where the wheel or the key takes the rows:
/// not from the page that was on screen, nor back to where the pointer had them.
#[test]
fn m40_bars_a_streams_thumb_goes_on_from_a_page_still_on_its_way() {
    // (Only grabbed, the thumb has asked for no page: the key has.)
    for (grabbed, end) in [(false, false), (false, true), (true, true)] {
        for (wrap, landed) in [(true, false), (true, true), (false, false), (false, true)] {
            let case = format!("grabbed {grabbed}, End {end}, wrap {wrap}, landed {landed}");
            bounded(&case.clone(), move || {
                held_over_a_pending_page((grabbed, end), (wrap, landed), &case);
            });
        }
    }
}

fn held_over_a_pending_page(
    (grabbed, end): (bool, bool),
    (wrap, landed): (bool, bool),
    case: &str,
) {
    // The middle is past the 16 MiB indexed. A point of the bar is some 1,600 lines.
    let size = 40u64 << 20;
    let mut net = log_net(size);
    let (mut win, mut drv) = opened(&mut net, "big.log");
    win.wrap = wrap;
    quiesce(&mut drv, &mut win, &mut net, 4000);
    let place = |win: &TextWindow| win.top + win.top_off;
    let (column, _) = bar_share(&drv, 0.0);
    let x = column.center().x;
    let mut y = column.top() + 24.0;
    drv.move_to(&mut win, Pos2::new(x, y));
    drv.press(&mut win, egui::PointerButton::Primary);
    if !grabbed {
        y = column.center().y;
        drv.move_to(&mut win, Pos2::new(x, y));
        drv.idle(&mut win, 7);
        assert!(win.pending, "{case}: the thumb's page");
    }
    let rest = byte_at(size, bar_share(&drv, y).1);
    if end {
        drv.key(&mut win, Key::End, command(false));
    } else {
        drv.wheel(&mut win, Pos2::new(x, y), -2_000.0);
    }
    assert!(win.pending && place(&win) == 0, "{case}: on its way");
    // Where the thumb was, and the wheel's 6,000 lines on; or the end's page.
    let mut there = match end {
        true => size - 64 * LINE,
        false => rest + 5_998 * LINE,
    };
    if landed {
        quiesce(&mut drv, &mut win, &mut net, 4000);
        assert!(place(&win) >= there, "{case}: {:#x}", place(&win));
        there = place(&win);
    }
    // A point up from the end; a point down from the wheel's place — or from the thumb's,
    // where the wheel's rows were never on screen.
    y += if end { -1.0 } else { 1.0 };
    drv.move_to(&mut win, Pos2::new(x, y));
    drv.idle(&mut win, 7);
    quiesce(&mut drv, &mut win, &mut net, 4000);
    let on = place(&win);
    let least = match (end, landed) {
        (true, _) => size - size / 20,
        (false, true) => there,
        (false, false) => rest,
    };
    assert!(on >= least, "{case}: {on:#x} of {size:#x}, not {least:#x}");
    assert!(on - least < size / 20, "{case}: {on:#x} from {least:#x}");
    drv.release(&mut win, egui::PointerButton::Primary);
    quiesce(&mut drv, &mut win, &mut net, 4000);
    assert_eq!(place(&win), on, "{case}: let go");
}

/// The thumb pulled past the track's end stays at the stream's end (10 §6), however the pointer moves
/// beyond it once the end's page is here, and let go there.
#[test]
fn m40_bars_a_streams_thumb_pulled_past_the_end_stays_there() {
    bounded("pulled past the end", || {
        let mut net = log_net(40 << 20);
        let (mut win, mut drv) = opened(&mut net, "big.log");
        quiesce(&mut drv, &mut win, &mut net, 4000);
        let (column, _) = bar_share(&drv, 0.0);
        let x = column.center().x;
        drv.move_to(&mut win, Pos2::new(x, column.top() + 24.0));
        drv.press(&mut win, egui::PointerButton::Primary);
        drv.move_to(&mut win, Pos2::new(x, column.bottom() + 40.0));
        drv.idle(&mut win, 7);
        quiesce(&mut drv, &mut win, &mut net, 4000);
        let end = win.top + win.top_off;
        assert!(end > (40 << 20) - 64 * LINE, "{end:#x}");
        for past in [39.0, 60.0, 5.0] {
            drv.move_to(&mut win, Pos2::new(x, column.bottom() + past));
            drv.idle(&mut win, 7);
            quiesce(&mut drv, &mut win, &mut net, 4000);
            assert_eq!(win.top + win.top_off, end, "{past} points past it");
        }
        drv.release(&mut win, egui::PointerButton::Primary);
        quiesce(&mut drv, &mut win, &mut net, 4000);
        assert_eq!(win.top + win.top_off, end, "let go");
    });
}

/// A stream over 16 MiB is highlighted over its first 16 MiB and plain past them (06 §7.2),
/// as a local file is: the highlighter's state runs from the top of the file. A page past
/// 4 MiB and one just below 16 MiB are coloured; the first lines past 16 MiB are plain.
#[test]
fn a_stream_over_16_mib_is_highlighted_over_its_first_16_mib() {
    bounded("highlighting, 16 MiB", || {
        let (body, starts) = big_diff();
        let mut net = net(body.as_bytes(), gate());
        let (mut win, mut drv) = opened(&mut net, "big.diff");
        run(&mut drv, &mut win, &mut net, "the first page", |w, _| {
            w.ready() && coloured(w)
        });
        for at in [5 << 20, HIGHLIGHT_MAX - 3 * SPAN] {
            let line = line_from(&starts, at);
            go_to(&mut drv, &mut win, &(line + 1).to_string());
            run(
                &mut drv,
                &mut win,
                &mut net,
                "a page below 16 MiB",
                |w, _| w.ready() && w.line == Some(line) && coloured(w),
            );
            assert!(rows(&win)[0].starts_with(&format!("+k{line:06} ")));
        }
        // The first line past 16 MiB, by its byte: plain.
        let line = line_from(&starts, HIGHLIGHT_MAX);
        go_to(
            &mut drv,
            &mut win,
            &format!("0x{:X}", starts[line as usize]),
        );
        quiesce(&mut drv, &mut win, &mut net, 4000);
        assert!(rows(&win)[0].starts_with(&format!("+k{line:06} ")));
        assert!(!coloured(&win), "highlighted past 16 MiB");
        // The end: by bytes, plain.
        drv.key(&mut win, Key::End, command(false));
        quiesce(&mut drv, &mut win, &mut net, 4000);
        assert_eq!(rows(&win).last().map(String::as_str), Some(" the end"));
        assert!(!coloured(&win), "highlighted past 16 MiB");
        assert!(win.ready());
        // Back at the top: its colours again.
        drv.key(&mut win, Key::Home, command(false));
        run(
            &mut drv,
            &mut win,
            &mut net,
            "the first page again",
            |w, _| w.ready() && coloured(w),
        );
        assert!(rows(&win)[0].starts_with("+k000000 "));
    });
}

/// Cmd/Ctrl+R at a place past the lines known comes back to it (06 §5): the file is opened
/// again, its first block read, and the same bytes are on screen — by a jump, not by the pass.
#[test]
fn a_reload_at_a_place_past_the_lines_known_comes_back_to_it() {
    bounded("reload, far", || {
        let size = 4u64 << 30;
        let mut net = log_net(size);
        let (mut win, mut drv) = opened(&mut net, "big.log");
        go_to(&mut drv, &mut win, &format!("0x{:X}", 3u64 << 30));
        quiesce(&mut drv, &mut win, &mut net, 4000);
        let before = rows(&win);
        assert_eq!(before[0], log_line((3u64 << 30) / LINE));
        drv.key(&mut win, Key::R, command(false));
        assert!(!win.ready(), "reloading");
        run(&mut drv, &mut win, &mut net, "the reload", |w, _| {
            w.ready() && w.doc.size() > 0
        });
        quiesce(&mut drv, &mut win, &mut net, 4000);
        assert_eq!(rows(&win), before);
        let got = fetched(&net);
        assert!(got.total <= 2 * HIGHLIGHT_MAX + (2 << 20), "{got:?}");
    });
}

/// A viewer opened at a place far into a large file (`SOPEN_STATE` `at=`, as [`embed_source`]
/// sets it): the first block, then the jump's three — the pass does not start before that
/// screen is up, nor does the place wait for it — with the jump's `input` and `ready` on the
/// stats line (06 §11).
#[test]
fn a_viewer_opened_at_a_far_place_fetches_four_blocks_before_its_first_screen() {
    bounded("opened at a far place", || {
        let size = 4u64 << 30;
        let at = (3u64 << 30) + 16 * 1024 + 5;
        let mut net = log_net(size);
        let mut win = net.window("big.log");
        win.jump_to(Jump::Byte(at));
        let mut drv = Driver::new(800.0, 500.0);
        run(&mut drv, &mut win, &mut net, "the first screen", |w, _| {
            has_rows(w)
        });
        assert_eq!(rows(&win)[0], log_line(at / LINE));
        net.out();
        let block = 3u64 << 30;
        // All that was sent by then: the pass has asked for nothing.
        assert_eq!(
            net.reads(),
            [
                (0, BLOCK as u32),
                (block - BLOCK, BLOCK as u32),
                (block, BLOCK as u32),
                (block + BLOCK, BLOCK as u32)
            ]
        );
        let first = net.line("first").expect("`first` is on the stats line");
        assert!(first.contains(" fetched=262144 "), "{first}");
        assert!(first.contains(" bulk=0 "), "{first}");
        let lines = net.lines.lock().unwrap().clone();
        let at_of = |event: &str| {
            lines
                .iter()
                .position(|l| l.starts_with(&format!("stream {event} ")))
        };
        let (input, ready) = (at_of("input"), at_of("ready"));
        assert!(input.is_some() && input < ready, "{lines:?}");
        assert!(lines[input.unwrap()].contains(&format!(" place={at:#x}")));
        // The pass then reads its 16 MiB, and the page stays where it is.
        let shown = rows(&win);
        run(&mut drv, &mut win, &mut net, "the pass", |w, _| {
            w.doc.size() >= HIGHLIGHT_MAX
        });
        quiesce(&mut drv, &mut win, &mut net, 400);
        assert_eq!(rows(&win), shown);
        assert!(fetched(&net).total <= HIGHLIGHT_MAX + 4 * BLOCK);
    });
}

/// Past the lines known, the rows are the same going down and going back up (06 §7.2), and
/// they are the file's bytes: short lines, lines of tens of kilobytes whose start is found by
/// looking back, a line too long for that (cut in pieces on the grid), CRLF ends, and
/// characters of several bytes across the grid points.
#[test]
fn rows_past_the_lines_known_are_the_same_down_and_up() {
    bounded("rows by bytes, down and up", || {
        let words = |n: usize, w: &str| vec![w; n].join(" ");
        let mut lines: Vec<String> = Vec::new();
        for i in 0..40 {
            lines.push(format!("short line {i}"));
        }
        lines.push(words(6_000, "thirty"));
        lines.push(String::new());
        lines.push(words(11_000, "seventy"));
        lines.push("between".into());
        lines.push(words(30_000, "한글 two"));
        for i in 0..300 {
            lines.push(format!("tail {i} {}", words(i % 40, "x")));
        }
        lines.push(words(9_000, "sixty5"));
        lines.push("the last line".into());
        // Every third line ends CRLF.
        let mut body = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            body.extend_from_slice(line.as_bytes());
            body.extend_from_slice(if i % 3 == 0 { b"\r\n" } else { b"\n" });
        }
        assert!(body.len() > 500_000);
        let mut net = net(&body, gate());
        let mut doc = TextDoc::streamed(net.source.clone());
        // The lines are known as far as the first block, and the pass goes no further.
        doc.set_cap(BLOCK);
        loop {
            match doc.grow(BLOCK, BLOCK) {
                Ok(Some(_)) if doc.size() >= BLOCK => break,
                Ok(_) => {}
                Err(e) if is_pending(&e) => net.settle(),
                Err(e) => panic!("{e:#}"),
            }
        }
        assert!(!doc.whole() && !doc.passing());
        // (A pass of any window first: the fonts are there from then on.)
        let tmp = tempfile::tempdir().unwrap();
        let mut any = twin(tmp.path(), "any.txt", b"any\n");
        let mut drv = Driver::new(800.0, 500.0);
        drv.idle(&mut any, 1);
        // 640 points of the grid: 80 cells.
        let room = 80;
        let mut memo = wrap::Memo::default();
        memo.reset(room);
        let mut w = wrap::Wrapper {
            doc: &mut doc,
            memo: &mut memo,
            width: room,
            read: wrap::read_cap(room),
        };
        // A read that is on its way is asked again once it has come.
        macro_rules! got {
            ($op:expr) => {
                loop {
                    match $op {
                        Ok(v) => break v,
                        Err(e) if is_pending(&e) => net.settle(),
                        Err(e) => panic!("{e:#}"),
                    }
                }
            };
        }
        let (mut down, mut p) = (Vec::new(), wrap::Pos::default());
        // Each row: its first byte in the file, the bytes it takes, its text.
        let mut shown: Vec<(u64, u64, String)> = Vec::new();
        let mut text = String::new();
        loop {
            let row = got!(w.page(p, 1)).0.remove(0);
            if row.start == 0 && !row.loose && !down.is_empty() {
                text.push('\n');
            }
            text.push_str(&row.cut.text());
            if row.cut.taken > row.cut.shown.len() {
                text.push(' ');
            }
            down.push(p);
            shown.push((p.at + p.off, row.cut.bytes as u64, row.cut.text()));
            match got!(w.next(p)) {
                Some(q) => p = q,
                None => break,
            }
        }
        assert_eq!(text, lines.join("\n"), "the rows are the file");
        assert!(down.iter().any(|p| p.loose), "no line was cut on the grid");
        let mut up = vec![p];
        while let Some(q) = got!(w.prev(p)) {
            up.push(q);
            p = q;
        }
        up.reverse();
        assert_eq!(up.len(), down.len());
        assert_eq!(up, down, "the same rows going back up");
        // Each row is the file's bytes from its first: what it takes, less the space it
        // broke at and the `\r` before a line's end.
        for (start, bytes, text) in &shown {
            let slice = &body[*start as usize..(*start + *bytes) as usize];
            let want = String::from_utf8_lossy(slice);
            assert_eq!(
                text.trim_end_matches(' '),
                want.trim_end_matches([' ', '\r']),
                "the row at byte {start}"
            );
        }
        // And from any byte, the row that holds it: the last row that starts at or before
        // the byte (a line's `\n`, and a `\r` before it, are its last row's) — every byte
        // around each line's end, and bytes all over the file.
        let ends = body
            .iter()
            .enumerate()
            .filter(|(_, b)| **b == b'\n')
            .flat_map(|(i, _)| (i as u64).saturating_sub(2)..=i as u64 + 1);
        let all: Vec<u64> = (0..body.len() as u64).step_by(20_011).chain(ends).collect();
        assert!(all.len() > 1_000);
        for x in all.into_iter().filter(|x| *x < body.len() as u64) {
            let k = shown.partition_point(|(start, _, _)| *start <= x) - 1;
            let at = got!(w.at_byte(x));
            assert_eq!(at, down[k], "byte {x} is in the row at byte {}", shown[k].0);
            let row = got!(w.page(at, 1)).0.remove(0);
            assert_eq!(row.cut.text(), shown[k].2, "byte {x}");
        }
        // The end of the file, found from its end alone, is the last of them.
        let end = got!(w.end(1, false));
        assert_eq!(Some(&end), down.last());
    });
}

/// The same with lines of 65 bytes in a larger window, as the live check ran it: the first
/// mark's 256 lines are longer than one read, and placing byte 0 — which the jump replaces —
/// read them in two, a sequential run that brought block 1 as readahead.
#[test]
fn a_viewer_opened_at_a_far_place_does_not_read_the_start_of_the_file() {
    bounded("opened at a far place, 65-byte lines", || {
        let size = 2_181_038_080u64;
        let at = (20_000_000 - 1) * 65 + 3;
        let line = |i: u64| format!("line {:010} of 33554432 {}", i + 1, ".".repeat(36));
        let text: Text = Arc::new(move |off, len| {
            pieces(off, len, 65, |i| {
                let mut bytes = line(i).into_bytes();
                bytes.push(b'\n');
                bytes
            })
        });
        let mut net = written(size, text);
        let mut win = net.window("big.txt");
        win.jump_to(Jump::Byte(at));
        let mut drv = Driver::new(1000.0, 640.0);
        run(&mut drv, &mut win, &mut net, "the first screen", |w, _| {
            has_rows(w)
        });
        assert_eq!(rows(&win)[0], line(20_000_000 - 1));
        net.out();
        let block = at / BLOCK * BLOCK;
        assert_eq!(
            net.reads(),
            [
                (0, BLOCK as u32),
                (block - BLOCK, BLOCK as u32),
                (block, BLOCK as u32),
                (block + BLOCK, BLOCK as u32)
            ]
        );
    });
}

/// `SOPEN_STATE` `loading=1` (06 §11): a streamed text window is ready to be shot at the first
/// frame drawn with rows from the stream, and a page read still on its way is shot as it is.
/// Without it the window is ready once the screen's bytes have arrived. Neither is ready
/// before a row has come.
#[test]
fn loading_1_is_ready_at_the_first_rows_and_shoots_what_is_on_its_way() {
    bounded("loading=1", || {
        let body = numbered(8_000);
        for loading in [false, true] {
            let at = format!("loading {loading}");
            let mut net = net(body.as_bytes(), gate());
            let mut win = net.window("big.log");
            win.shoot_loading = loading;
            let mut drv = Driver::new(800.0, 500.0);
            // Nothing has come: a dim `loading…` row, and not ready either way.
            drv.idle(&mut win, 2);
            assert_eq!(loading_rows(&drv), 1, "{at}: {:?}", painted(&drv));
            assert!(!win.ready(), "{at}: ready before a row came");
            run(&mut drv, &mut win, &mut net, "the first screen", |w, _| {
                has_rows(w)
            });
            assert!(win.ready(), "{at}: the first rows are drawn");
            let first = rows(&win);
            // A page read that does not arrive: the page on screen stays, the row says so.
            let held = gated(&mut win);
            held.lock().unwrap().pending = usize::MAX;
            drv.key(&mut win, Key::PageDown, Modifiers::NONE);
            drv.idle(&mut win, 2);
            assert_eq!(rows(&win), first, "{at}: the page stays");
            assert!(status(&drv).ends_with("loading…"), "{at}: {}", status(&drv));
            assert_eq!(
                win.ready(),
                loading,
                "{at}: a page read on its way is shot only with loading=1"
            );
            // It arrives: ready either way, on the page asked for.
            held.lock().unwrap().pending = 0;
            run(&mut drv, &mut win, &mut net, "the page", |w, _| {
                rows(w) != first
            });
            assert!(win.ready(), "{at}");
            // (The status row is drawn before the page is read: the pass after says it.)
            drv.idle(&mut win, 1);
            assert!(!status(&drv).contains("loading"), "{at}: {}", status(&drv));
        }
        // A file read in place has nothing on its way: the key changes nothing for it.
        let tmp = tempfile::tempdir().unwrap();
        let mut local = twin(tmp.path(), "local.log", body.as_bytes());
        local.shoot_loading = true;
        let mut drv = Driver::new(800.0, 500.0);
        assert!(!local.ready(), "not before a pass has drawn it");
        drv.until(&mut local, 60, |w| w.ready());
        assert!(has_rows(&local));
    });
}

// ---------------------------------------------------------------------------------------------
// Review round 1.

/// A point-unit wheel event `dx` points sideways.
fn swipe(dx: f32) -> Event {
    Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::Vec2::new(dx, 0.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    }
}

/// A slow sideways swipe moves an unwrapped line (06 §7.2): each frame's wheel event is less
/// than a column, and the parts add up across frames — in both directions — instead of each
/// being dropped.
#[test]
fn a_slow_sideways_swipe_moves_an_unwrapped_line_and_keeps_its_remainder() {
    let tmp = tempfile::tempdir().unwrap();
    let mut body: Vec<u8> = (0..400u64).flat_map(|i| word(i).into_bytes()).collect();
    body.push(b'\n');
    let mut win = twin(tmp.path(), "long.txt", &body);
    let mut drv = Driver::new(800.0, 500.0);
    drv.until(&mut win, 60, |w| w.ready());
    drv.key(&mut win, Key::W, Modifiers::NONE);
    drv.until(&mut win, 60, |w| w.ready());
    let cw = drv.ctx.fonts_mut(|f| f.glyph_width(&chrome::font(), '0'));
    drv.move_to(&mut win, Pos2::new(300.0, 200.0));
    // A quarter of a column a frame (the content follows the fingers: a negative delta moves
    // on into the line).
    for frame in 1..=10u64 {
        drv.frame(&mut win, vec![swipe(-0.25 * cw)], Modifiers::NONE);
        assert_eq!(win.left, frame / 4, "after {frame} quarter columns");
    }
    // Two and a half columns so far: the half is kept, and two more quarters make the third.
    drv.frame(&mut win, vec![swipe(-0.25 * cw)], Modifiers::NONE);
    assert_eq!(win.left, 2);
    drv.frame(&mut win, vec![swipe(-0.25 * cw)], Modifiers::NONE);
    assert_eq!(win.left, 3);
    drv.idle(&mut win, 2);
    assert!(
        rows(&win)[0].starts_with(&word(0)[3..]),
        "{:?}",
        rows(&win)[0]
    );
    // And back, as slowly.
    for frame in 1..=12u64 {
        drv.frame(&mut win, vec![swipe(0.25 * cw)], Modifiers::NONE);
        assert_eq!(win.left, 3 - frame / 4, "back {frame} quarter columns");
    }
    drv.idle(&mut win, 2);
    assert!(rows(&win)[0].starts_with(&word(0)));
}

/// The text the last pass painted whole — inside its clip — that ends with `tail`.
fn painted_whole_ending(drv: &Driver, tail: &str) -> Option<String> {
    drv.texts()
        .into_iter()
        .find(|(rect, clip, t)| t.ends_with(tail) && rect.right() <= clip.right() + 0.5)
        .map(|(_, _, t)| t)
}

/// Unwrapped, End puts the end of a long line on screen whatever its last characters are
/// (06 §7.2): tabs, which paint as several columns each, and characters of several bytes. A
/// second End is then the end of the file. Read in place and through a Source.
#[test]
fn unwrapped_end_shows_the_end_of_a_line_of_tabs_and_wide_characters() {
    bounded("unwrapped End", || {
        let long = "word ".repeat(3_000);
        let tabs = format!("{long}{}LAST", "\ta".repeat(60));
        let wide = format!("{long}{}끝", "한글 ".repeat(80));
        for (what, line, tail) in [("tabs", &tabs, "LAST"), ("wide", &wide, "끝")] {
            let body = format!("{line}\nthe line after\n");
            for stream in [false, true] {
                let at = format!("{what}, stream {stream}");
                let tmp = tempfile::tempdir().unwrap();
                let mut net = net(body.as_bytes(), gate());
                let mut drv = Driver::new(800.0, 500.0);
                let mut win = if stream {
                    let mut win = net.window("long.txt");
                    run(&mut drv, &mut win, &mut net, "the index", |w, _| {
                        w.doc.whole() && w.ready()
                    });
                    win
                } else {
                    twin(tmp.path(), "long.txt", body.as_bytes())
                };
                drv.until(&mut win, 60, |w| w.ready());
                drv.key(&mut win, Key::W, Modifiers::NONE);
                quiesce(&mut drv, &mut win, &mut net, 200);
                assert!(rows(&win)[0].starts_with("word word"), "{at}");
                drv.key(&mut win, Key::End, Modifiers::NONE);
                quiesce(&mut drv, &mut win, &mut net, 200);
                drv.idle(&mut win, 1);
                assert!(
                    painted_whole_ending(&drv, tail).is_some(),
                    "{at}: the line's end is not on screen: {:?}",
                    rows(&win)[0]
                );
                assert_eq!(win.line, Some(0), "{at}: still that line");
                assert_eq!(rows(&win).len(), 2, "{at}");
                // Already at its end: the end of the file.
                drv.key(&mut win, Key::End, Modifiers::NONE);
                quiesce(&mut drv, &mut win, &mut net, 200);
                assert_eq!(
                    rows(&win).last().map(String::as_str),
                    Some("the line after"),
                    "{at}"
                );
            }
        }
    });
}

/// A row that would hold only the `\r` before a line's end is no row, whichever way it is
/// reached: a line of 16,383 letters, a space, then `\r\n` has its restart point on the `\r`.
/// Down, up, the line's last row and a jump to the terminator agree on the same rows, wrapped;
/// not wrapped, the line is one row without the `\r`.
#[test]
fn a_cr_alone_past_a_restart_point_is_no_row_from_any_side() {
    let tmp = tempfile::tempdir().unwrap();
    let restart = wrap::RESTART as usize;
    // Enough before it that the line after it starts at a mark: the index then names the
    // line's end without having read its last byte.
    let mut body = String::new();
    // (2,559 lines: the line after the long one is line 2,560, where a mark falls.)
    for i in 0..2_559 {
        body.push_str(&format!("short line {i:05}\r\n"));
    }
    let start = body.len();
    body.push_str(&"x".repeat(restart - 1));
    body.push_str(" \r\n");
    let cr = (start + restart) as u64;
    body.push_str("the line after\r\nand the last\r\n");
    let mut win = twin(tmp.path(), "cr.txt", body.as_bytes());
    let mut drv = Driver::new(800.0, 500.0);
    drv.until(&mut win, 60, |w| w.ready());
    let room = win.room;
    let mut memo = wrap::Memo::default();
    memo.reset(room);
    let mut w = wrap::Wrapper {
        doc: &mut win.doc,
        memo: &mut memo,
        width: room,
        read: wrap::read_cap(room),
    };
    let line = w.line(2_559).unwrap();
    assert_eq!(line.start, start as u64);
    assert!(
        line.cr,
        "the index did not leave the line's last byte unread"
    );
    let (mut down, mut p) = (Vec::new(), wrap::Pos::of(&line));
    let mut blank = Vec::new();
    loop {
        let row = w.page(p, 1).unwrap().0.remove(0);
        if row.cut.shown.is_empty() {
            blank.push(p);
        }
        down.push(p);
        match w.next(p).unwrap() {
            Some(q) => p = q,
            None => break,
        }
    }
    assert_eq!(blank, [], "a blank row going down");
    let mut up = vec![p];
    while let Some(q) = w.prev(p).unwrap() {
        if q.at < line.start {
            break;
        }
        up.push(q);
        p = q;
    }
    up.reverse();
    assert_eq!(up, down, "the same rows going back up");
    let of_line: Vec<wrap::Pos> = down
        .iter()
        .copied()
        .filter(|p| p.at == line.start)
        .collect();
    let last = *of_line.last().unwrap();
    assert_eq!(w.last_of(line).unwrap(), last, "the line's last row");
    for at in [cr - 1, cr, cr + 1] {
        assert_eq!(w.at_byte(at).unwrap(), last, "a jump to byte {at}");
    }
    assert_eq!(
        w.snap(wrap::Pos {
            off: restart as u64,
            ..last
        })
        .unwrap(),
        last
    );
    // Not wrapped: the line is one row, the next line follows it, and no `\r` is painted —
    // from its start and from its end.
    drv.key(&mut win, Key::W, Modifiers::NONE);
    win.jump_to(Jump::Byte(cr - 5));
    drv.idle(&mut win, 3);
    for at_end in [false, true] {
        if at_end {
            win.left = cr - start as u64 - 10;
            drv.idle(&mut win, 2);
        }
        let shown = rows(&win);
        let k = shown
            .iter()
            .position(|r| r.starts_with("xxxx"))
            .unwrap_or_else(|| panic!("the long line is not on the page: {shown:?}"));
        // (From byte 16,374 the row is the line's last ten bytes, and shorter lines show
        // nothing.)
        let (row, after) = if at_end {
            ("xxxxxxxxx ", "")
        } else {
            (shown[k].as_str(), "the line after")
        };
        assert_eq!(shown[k], row);
        assert_eq!(shown[k + 1], after);
        assert!(shown.iter().all(|r| !r.contains('♪')), "{shown:?}");
    }
}

/// A jump is one ask also when its line starts right at the place and runs on (06 §7.2): a
/// newline on a block boundary past the lines known, then a line longer than the jump's
/// blocks reach. The line's first piece is placed from the bytes the jump asked for — two
/// blocks here — and nothing more is asked for before its page is up.
#[test]
fn a_jump_to_the_start_of_a_long_line_is_still_one_ask() {
    bounded("a jump, a long line from the place", || {
        let size = 1u64 << 30;
        let g = 512u64 << 20;
        let long = 300_000u64;
        let text: Text = Arc::new(move |off, len| {
            (off..off + len as u64)
                .map(|o| {
                    if o == g {
                        b'\n'
                    } else if o > g && o <= g + long {
                        word((o - g - 1) / 16).as_bytes()[((o - g - 1) % 16) as usize]
                    } else if o % LINE == LINE - 1 {
                        b'\n'
                    } else {
                        b'.'
                    }
                })
                .collect()
        });
        let mut net = written(size, text);
        let (mut win, mut drv) = opened(&mut net, "big.log");
        let before = fetched(&net);
        let sent = net.reads().len();
        go_to(&mut drv, &mut win, &format!("0x{:X}", g + 2));
        net.out();
        let asked = [(g - BLOCK, BLOCK as u32), (g, BLOCK as u32)];
        assert_eq!(net.reads()[sent..], asked, "the jump's one ask");
        run(&mut drv, &mut win, &mut net, "the page", |w, _| {
            w.ready() && rows(w).first().is_some_and(|r| r.starts_with(&word(0)))
        });
        net.out();
        assert_eq!(
            net.reads()[sent..],
            asked,
            "asked again before the page was up"
        );
        let after = fetched(&net);
        assert_eq!(after.demand - before.demand, 2 * BLOCK, "{after:?}");
        assert_eq!(after.prefetch, before.prefetch, "{after:?}");
        let x = text_x(&drv, &rows(&win)[0][..31]);
        assert!(
            gutter(&drv, x).contains(&format!("0x{:X}", g + 1)),
            "{:?}",
            gutter(&drv, x)
        );
    });
}

/// The index's allocation is bounded, not only its length (06 §7.2): room is never made for
/// more marks than the bound, thinning compacts the marks where they are — the same
/// allocation before and after, no second one beside it — and the room does not grow back
/// past the bound afterwards.
#[test]
fn thinning_compacts_the_index_in_place_within_its_bound() {
    // (Not a power of two: room that doubles would pass it.)
    let limit = 1_000;
    let size = 1u64 << 30;
    let mut scan = Scan { limit, ..scan() };
    let line = *b"\n";
    let mut events = 0;
    while events < 3 {
        let (thinned, room, at) = (scan.thinned, scan.marks.capacity(), scan.marks.as_ptr());
        let full = scan.marks.len() == limit;
        scan.feed(&line, size);
        assert!(scan.marks.capacity() <= limit, "{}", scan.marks.capacity());
        if scan.thinned > thinned {
            events += 1;
            assert!(full, "thinned before it was full");
            assert_eq!(room, limit, "full, in an allocation of the bound");
            // As thinning left them, before the mark that set it off was added: where they
            // were, with the room they had.
            assert_eq!(
                scan.after_thin,
                (at as usize, room),
                "thinning moved the marks, or made another allocation"
            );
            assert_eq!(
                scan.marks.capacity(),
                room,
                "thinning made another allocation"
            );
            assert_eq!(scan.marks.as_ptr(), at, "thinning moved the marks");
            assert!(scan.marks.len() <= limit / 2 + 2, "{}", scan.marks.len());
        }
    }
    assert_eq!(scan.peak, limit);
    // Emptied (the pass hands its marks to the document): no allocation is left behind.
    let taken = std::mem::take(&mut scan.marks);
    assert_eq!(scan.marks.capacity(), 0);
    assert!(taken.capacity() <= limit);
}

/// A place in the piece after a character that a grid point falls in (06 §7.2): the line's
/// first piece ends on a grid point, the piece from there ends three bytes short of the next
/// one — at the start of a four-byte character — and a byte past that start is in the piece
/// that begins with the character, found by going on piece by piece, not one step only.
#[test]
fn a_byte_past_a_character_on_a_grid_point_is_in_the_piece_that_starts_with_it() {
    bounded("a character across a grid point", || {
        let g = 4 * SPAN;
        let mut body = Vec::new();
        while (body.len() as u64) < g - REACH - 40 {
            body.extend_from_slice(b"a short line\n");
        }
        body.resize((g - REACH) as usize, b'.');
        body.push(b'\n');
        // The long line: from G - REACH + 1, plain up to three bytes before G + GRID.
        let start = body.len() as u64;
        assert_eq!(start, g - REACH + 1);
        let crossing = g + GRID - 3;
        body.resize(crossing as usize, b'a');
        body.extend_from_slice("😀".as_bytes());
        body.extend(std::iter::repeat_n(b'b', 2 * GRID as usize));
        body.extend_from_slice(b"\nthe line after\n");
        let mut net = net(&body, gate());
        let mut doc = TextDoc::streamed(net.source.clone());
        doc.set_cap(BLOCK);
        loop {
            match doc.grow(BLOCK, BLOCK) {
                Ok(Some(_)) if doc.size() >= BLOCK => break,
                Ok(_) => {}
                Err(e) if is_pending(&e) => net.settle(),
                Err(e) => panic!("{e:#}"),
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let mut any = twin(tmp.path(), "any.txt", b"any\n");
        let mut drv = Driver::new(800.0, 500.0);
        drv.idle(&mut any, 1);
        // 640 points of the grid: 80 cells.
        let room = 80;
        let mut memo = wrap::Memo::default();
        memo.reset(room);
        let mut w = wrap::Wrapper {
            doc: &mut doc,
            memo: &mut memo,
            width: room,
            read: wrap::read_cap(room),
        };
        macro_rules! got {
            ($op:expr) => {
                loop {
                    match $op {
                        Ok(v) => break v,
                        Err(e) if is_pending(&e) => net.settle(),
                        Err(e) => panic!("{e:#}"),
                    }
                }
            };
        }
        // The pieces of the long line, going down from its start.
        let first = got!(w.holding(start)).expect("the line");
        assert_eq!((first.at, first.loose), (start, false));
        let (mut down, mut p) = (Vec::new(), first);
        loop {
            down.push(p);
            match got!(w.next(p)) {
                Some(q) => p = q,
                None => break,
            }
        }
        let pieces: Vec<u64> = {
            let mut at: Vec<u64> = down.iter().map(|p| p.at).collect();
            at.dedup();
            at
        };
        assert_eq!(pieces[..3], [start, g, crossing], "{pieces:?}");
        // The byte before the next grid point: in the piece that starts with the character.
        for x in [crossing, g + GRID - 1, g + GRID, g + GRID + 100] {
            let held = got!(w.holding(x)).expect("a piece");
            assert_eq!((held.at, held.loose), (crossing, true), "byte {x:#x}");
            assert_eq!(held.off, x - crossing);
        }
        let top = got!(w.at_byte(g + GRID - 1));
        let row = got!(w.page(top, 1)).0.remove(0);
        assert!(row.cut.text().starts_with("😀bbbb"), "{:?}", row.cut.text());
        let slice = &body[crossing as usize..crossing as usize + row.cut.bytes];
        assert_eq!(row.cut.text(), String::from_utf8_lossy(slice));
        // The byte before the character is still the piece before it.
        assert_eq!(got!(w.holding(crossing - 1)).unwrap().at, g);
        // Up from the end agrees with down.
        let mut up = vec![p];
        while let Some(q) = got!(w.prev(p)) {
            if q.at < start {
                break;
            }
            up.push(q);
            p = q;
        }
        up.reverse();
        assert_eq!(up, down, "the same rows going back up");
    });
}

/// Unwrapped, End on a line that is on screen whole is the end of the file — also a line with
/// a tab that fills the window to its last column: its width is what it paints as from
/// column 0, not a tab at its widest.
#[test]
fn unwrapped_end_on_a_tabbed_line_that_fits_is_the_end_of_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    // `a`, a tab to column 4, then letters to column `columns`; and sixty lines after it.
    let body = |columns: usize| {
        let mut body = format!("a\t{}\n", "a".repeat(columns - TAB));
        for i in 0..60 {
            body.push_str(&format!("row {i}\n"));
        }
        body
    };
    // (A file of as many lines first: how many columns its window has.)
    let mut win = twin(tmp.path(), "probe.txt", body(2 * TAB).as_bytes());
    let mut drv = Driver::new(800.0, 500.0);
    drv.until(&mut win, 60, |w| w.ready());
    let (room, columns) = (win.room, win.room);
    assert!(columns > 2 * TAB, "{columns}");
    // Exactly the window's width.
    let mut win = twin(tmp.path(), "tabs.txt", body(columns).as_bytes());
    drv.until(&mut win, 60, |w| w.ready());
    assert_eq!(win.room, room, "the same window");
    drv.key(&mut win, Key::W, Modifiers::NONE);
    drv.until(&mut win, 60, |w| w.ready());
    assert_eq!(
        rows(&win)[0].chars().count(),
        columns,
        "the line fills the row"
    );
    drv.key(&mut win, Key::End, Modifiers::NONE);
    drv.until(&mut win, 60, |w| w.ready());
    drv.idle(&mut win, 1);
    assert_eq!(win.left, 0, "End scrolled a line that fits");
    assert_eq!(rows(&win).last().map(String::as_str), Some("row 59"));
    assert!(
        rows(&win).iter().all(|r| !r.starts_with('a')),
        "{:?}",
        rows(&win)[0]
    );
}
