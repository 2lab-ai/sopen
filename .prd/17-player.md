---
title: sopen — the player, displays and the features the ffmpeg programs allow
type: spec
tags: [sopen, spec, xtools, player, video, displays]
---

# 17 — The player: displays and an mpv-class video viewer

Status: PL-display and PL-span shipped (2026-12-06: §4's `N` / `Shift+N` and `Shift+F`, A1 each; A2
is the owner's look); PL-transport shipped (2026-12-06: §5's volume, mute, chapters, start / end and
speed, A3, A4, A5, A8, A9 — §5 "As built"); PL-loop-list shipped (2026-12-06: §5's A-B loop, next /
previous file, resume and dropping a file, A3, A5, A6, A8, A9 — §5 "As built (PL-loop-list)"); the
other units of §9 are planned. It extends 08 §4a
(full screen, fit, zoom) and the media window's keys (08, 04's key table), and 10 §8 for what a
terminal does with each feature.
Each unit of §9 names the rows of 04, 08 and 10 it rewrites when it lands; until then those rows stand.

Source: `xtools/ssot.md` scope item 12 and owner messages 33–35 (verbatim there). Prior art and
measurements: `research/player.md` (2026-12-01; mpv 0.42 `input.conf`, VLC, IINA, MPC, winit and
macOS display behaviour). Code facts below were read on main 150f85b (2026-12-06).

## 1. What the owner asked, and what is already built

- Message 33: images and video in full screen with `f`; fit by default; zoom, shrink and move freely,
  video above all. Message 35: `f` keeps the aspect at its largest; `r`/`l` turn 90°; `0` flips to
  fill; drag and scroll zoom; video loops by default, with a key to turn the loop on and off.
  **All built** (VW-zoom #227, VW-orient #233–#235, X7-video #237): `F` is an OS-level full screen in
  both windows (`gui/mod.rs:1529-1583`), fit/fill/zoom/pan/100 % are `gui/zoom.rs`, R/L turn, Shift+L
  is the loop (on for video, `gui/media.rs:2194`, `:4995-5003`), and a full-screen or zoomed video
  decodes at the size it is drawn (`decode_shown`, `gui/playback.rs:51-61`).
- Message 34: with several displays, use them all at once or move easily to a chosen one — in full
  screen too, researched well; and sopen should be an all-round video player too. **Built:** moving
  the window or its full screen to the next / previous display (PL-display, §4) and the span over
  every display (PL-span, §4: `Display::Span`), and §5's volume, mute, chapters, start / end and
  speed (PL-transport, §5 "As built"), and its A-B loop, next / previous file, resume and dropping a
  file (PL-loop-list, §5 "As built (PL-loop-list)"). **Not built:** the rest of §5's table.

## 2. The engine (scope item 12: "the player features … that the ffmpeg programs allow")

The player stays on ffmpeg and ffprobe as external programs (AGENTS.md:135-138: no libav linked).
Measured 2026-12-06 with `ffmpeg -filters/-muxers/-decoders/-encoders` on Homebrew ffmpeg 9.1 (macOS
and Linux) and Ubuntu 26.04's ffmpeg 8.0.1 (CI's):

| Needed for | ffmpeg 9.1 (Homebrew) | 8.0.1 (Ubuntu) |
|---|---|---|
| speed: `atempo`, `setpts` | yes | yes |
| deinterlace: `bwdif` (`yadif`) | yes | yes |
| text subtitles: decoders subrip, webvtt, mov_text, ass; muxers srt, webvtt | yes | yes |
| bitmap subtitles: decoders dvdsub, pgssub, dvbsub, xsub; the `overlay` filter | yes | yes |
| styled (ASS) rendering: `subtitles`/`ass` filters | **no** | yes |
| HDR tone mapping: `zscale`, `libplacebo` | **no** | yes |
| screenshot: png encoder, image2 muxer | yes | yes |

So, in this spec's units: text subtitles are drawn as text (an ASS track's text, without its styling);
bitmap subtitles (DVD, Blu-ray PGS, DVB) are burned into the decoded frames with `overlay`, which every
build measured has (a first count that said "no" searched the codec names, not the decoders' names);
HDR is shown as decoded, without tone mapping; hardware decoding stays off (VideoToolbox through a
pipe measured slower, `research/player.md`). Two different things would lift the first and third:
- **An ffmpeg that has the filters**, still an external program: one built with libass and zimg (as
  Ubuntu's 8.0.1 is) can burn styled ASS into the decoded frames (`subtitles`) and tone-map
  (`zscale`, `tonemap`). That needs no rule change; the owner's Homebrew builds lack the filters. A
  later row may add both, used only where the probe below finds them.
- **libmpv in sopen's process** (E4 in the research): a change to AGENTS.md:135-138 and a licence
  question (sopen ships MIT binaries), which only the owner decides. Nothing here depends on it.

**No feature probes ffmpeg by version**: a unit that uses a filter asks `ffmpeg -filters` once per
ffmpeg path (as `major_version` caches `-version`, `ffmpeg.rs:2055-2074`) and says on the status row
what is missing (`deinterlace: this ffmpeg has no bwdif`) instead of failing a playback.

## 3. Rules every feature keeps

1. **Playback only.** Speed, volume, mute, the audio track shown, subtitles, deinterlace, the A-B loop
   and resume change what plays, never the file: Save and Export write exactly what they write today.
2. **Through the edited timeline.** Times the file carries (chapters, subtitle cues) are source
   times; they are mapped through the edit list's pieces to timeline times, and a time inside a
   removed piece is skipped (a chapter there is not listed; a cue there is not shown).
3. **Every restart goes through `play()`**, so a remote screen (10 §8, T22) still plays nothing: a
   speed change, a track change or deinterlace turned on while playing restarts the playback there.
   Only the picture may restart alone (`Player::restart_video`, X7-video) when only its decode changes.
4. **A remote file is read and written where it is.** Sibling files (subtitles, the folder's next
   file) are listed through the same remote listing the browser uses; a screenshot is a new file next
   to the video on its host. **Nothing is ever written over** (AGENTS.md:98-126): a new name.
5. **Keys** follow 04's rules (`.prd/04-file-keys.md:62-85`): exact modifiers for letters and named
   keys; **punctuation is read from typed text** in both backends (04 rule 2) — `[ ] { } \ < > #`:
   `{` comes with Shift in the window (egui-winit 0.37 `lib.rs:1154-1160`) and without it in the
   terminal (crossterm 0.29 `parse.rs:129-135`, `term_input.rs:289`), macOS non-US layouts type `[ ] \`
   with Option, and egui has no key for `< > #`; both backends send the text (egui-winit
   `lib.rs:1163-1180`, `term_input.rs:243`). One table, one help text in both backends (T27).
   A key a terminal cannot deliver, or a feature a terminal cannot have, is said window-only in that
   text. Shift+PgUp/PgDn and Shift+arrows on their own are avoided: terminals take them for scrollback.
6. **Where it applies** is stated per feature (§5): the window; the terminal's video view (10 §8,
   local screen for anything that plays); a sound's window (an egui window; in a terminal still a
   hand-off box, X6-media).

## 4. Displays (message 34)

**The model.** Displays are winit's `available_monitors()` (eframe 0.37's `Frame::winit_window()`,
winit 0.30.13), ordered by their origin, left to right then top to bottom — not winit's order — in
the platform's space: logical points on macOS and Wayland, X11's one space of pixels ("As built").
A display is named on the status row as `display 2/3 — <name> 3840×2160 ×1.5` for 3 s after a move
(winit's scale factor; on Wayland it is a whole number, `wayland/output.rs:87-90`, so a KDE display at
150 % says `×2`).

| Key | Window, not full | Full screen |
|---|---|---|
| `N` | the window moves to the next display, centred on it, its size kept if it fits the display's size, else shrunk to fit (winit gives no work area, `monitor.rs:112-164`) | full screen moves to the next display |
| `Shift+N` | the previous display | the previous display |
| `Shift+F` | span: full screen over every display | span on / off (off = full screen on the display the window was on) |

- **macOS**: full screen is winit's simple full screen (`gui/mod.rs:1559-1572`); a hop is leave,
  move, enter in one pass — winit restores the saved frame synchronously on leaving
  (`macos/window_delegate.rs:1749-1795`) [가설: not run]. Span = the window full screen on its own
  display and one borderless viewport over each other display, each drawing its slice of the picture
  fitted to the displays' bounding box (one window cannot cover two displays on macOS; a native full
  screen is a Space of its own).
- **X11**: `Fullscreen::Borderless(Some(monitor))` moves and fills.
- **Wayland**: a client cannot place its window: windowed `N` says
  `the desktop moves windows here (KDE: Meta+Shift+→)` on the status row; in full screen `N` asks
  `set_fullscreen(output)` with the chosen output, which the compositor honours [가설: not run].
  Span = one viewport per other output as on macOS, each `set_fullscreen(output)` on its own.
- **One display**: `N`, `Shift+N` and `Shift+F` say `one display` on the status row.
- **A display unplugged** under a full screen: the full screen is the display the window is on (winit's
  `current_monitor`); under a span: the span is laid out again over the displays left, or, one left,
  ends — full screen kept on the window's display, `one display` said.
- **A terminal**: none of these (window-only in the help text). F12 brings the window.
- **The image window** gets `N`, `Shift+N`, `Shift+F` too: full screen is shared (`Display`).

**As built (PL-display, 2026-12-06; fix round 1 the same day)** — `src/gui/display.rs`, the shell's
half in `gui/mod.rs` (`displays_of`, `Winit` — its `display::Screen` —, `rehome`):
- **The list** is read by the shell only for a pass that may want it — one whose input holds an `N`
  press (or an `F` press, for PL-span's `Shift+F`), every pass of a span, or every pass of a run whose
  keys are played inside the window's own pass (a hook's, or `SOPEN_KEYS` alone:
  `fnkeys::scripted_run`) — ordered by `display::listed` in the platform's own space
  (`display::space`, kept as `Displays::space`):
  - **macOS and Wayland**: logical points, winit's origin ÷ the display's scale (winit's is the
    logical one × that scale, `macos/monitor.rs:242-249`, `wayland/output.rs:61-75`), so a ×2 display
    and a ×1 one compare on the desk's points;
  - **X11** (a window with a position, not macOS): winit's origin as it is — a CRTC's pixel in one
    space for every display (`x11/monitor.rs:173-175`), its scale each CRTC's own when no `Xft.dpi`
    is set (`x11/util/randr.rs:142-152`), which dividing would misorder (0 ×1, 1920 ×1, 3840 ×2.5
    would sort 0, 1536, 1920).

  The window's `current_monitor()` is found by its handle, and a window is placeable where it has a
  position (Wayland has none, `wayland/window/mod.rs:263-265`). The list is in the pass's context
  (`display::of`) for that pass only; a pass without one, and a terminal, take no display key.
- **The keys**, exactly `N` / `Shift+N`, a held key once (`zoom::pressed_once`), in the image window,
  an image that does not decode reached by ← / → (`image::Broken`), the media window (a sound's too:
  windowed only) — in a window of its own and as the browser's view 1. Not taken while a streamed image
  still loads, nor in the black `opening …` pass between two images (both a moment long).
- **The move is one request, not a display**: the window asks `display::Move` (the target as listed)
  and full screen stays asked on `Display::Current`, so nothing remembers a target — a display
  unplugged under a full screen leaves nothing pointing at it, and the next pass's full screen is the
  display the window is on. The shell applies it after the window's pass and after full screen, by the
  same rule (never in a scripted run but under `SOPEN_FULLSCREEN_LOG`), through **one seam with the
  test kit** (`display::apply`: the plan, then a `display::Mover` told to hop or to place as planned —
  winit's in the shell, a recorder in the kit, so a wrong dispatch fails the windows' tests). Since
  PL-span the pass's whole sequence — full screen entered or left, the move, the window put back — is
  one function both call (`display::carry`, its platform a `display::Screen`: `gui::Winit` or the
  kit's recorder), so a step dropped from it fails the windows' tests (A1:
  `pl_display_leaving_a_moved_full_screen_on_x11_puts_the_window_back` without `Hops::moved`,
  `pl_display_closing_a_moved_full_screen_puts_nothing_back` without the close filter). It logs
  `moved full screen to display 2/3 <name> WxH@X,Y …` or `moved the window to …` with the frames after
  it. On macOS the window is entered again only where it has a screen (winit `expect`s one,
  `window_delegate.rs:1775`), the line says whether that screen is the target (`on the display` /
  `on another display (<name>)`), and an enter refused lets the next pass enter where it is.
- **Leaving a moved full screen on X11** puts the window back, centred, on the display it is on: a
  move there asks borderless full screen on the other monitor while full, and winit keeps the full
  frame's corner, on the display left, as where leaving puts the window (`x11/window.rs:802-803`,
  `:741-748`). What is kept — that the full screen was moved, and the window's frame as full screen
  was entered — is `display::Hops`, which the shell and the test kit both drive (the kit told which
  platform it stands for); leaving, where `display::rehome` says so (moved, placeable, not macOS), the
  shell reads the display the window is on, leaves, and places the window centred there at that frame,
  logging `rehomed the window on <name> …` (the display read before leaving is `Screen::home`: the
  window's `current_monitor()` in the shell, the fake list's current one in the kit). macOS needs none
  (its move left and entered again, the frame kept on the new display); Wayland cannot place a window
  (its compositor restores it).
- **A run that plays only `SOPEN_KEYS`** is not a scripted run in the shell's sense (`Hooks::scripted`:
  a screenshot, cells, an autosave or an autoexport, `gui/mod.rs:689-691`): its keys act on the screen
  as typed ones do — its `N` moves the window, as its `F` takes the screen, and its `Shift+F` spans
  two displays or more. A receipt pairs it with `SOPEN_SCREENSHOT` or `SOPEN_CELLS`.
- **Not run anywhere** — no session has two displays, and the owner's look (A2) is macOS and KDE
  Wayland: macOS's hop in one pass (winit's own native full screen moves a window by `setFrameOrigin`
  and toggles in the same call, `window_delegate.rs:1319-1340`, which counts on the window's screen
  following its frame at once; the log line now says); Wayland's `Borderless(Some(output))` while
  already full. **X11 is run by no session and no owner look**: its order, its move while full, the
  rehome after `F` (whether the window manager applies the place after its own restore) and the
  window's place across displays of different scales are A1's fake lists and winit's source only.
- **Measured here** (the Mac session, one display): `SOPEN_KEYS=N` on an image says `one display` on its
  status row (`SOPEN_SCREENSHOT`, looked at; `SOPEN_CELLS` cannot show it — a window of its own draws
  that row with egui, one hand-off box in the grid), and so does the browser's viewer on the same image
  (`SOPEN_STATE='open=…'`); `help=1` shows the `N · Shift+N` line; with
  `F,N,Shift+N` under `SOPEN_FULLSCREEN_LOG` the log holds `entered` and `left` only — no `moved` line,
  no platform call for a key with one display.

**As built (PL-span, 2026-12-06)** — `src/gui/display.rs` (`span_key`, `span`, `spanned`, `viewports`,
`forwarded`, `carry`), the shell's half in `gui/mod.rs` (`show_span`, `span_said`, the raw input
hook), the windows' in `gui/image.rs` and `gui/media.rs`:
- **The key**: exactly `Shift+F`, a held key once (`zoom::pressed_once`), in the image window and a
  video's media window — a window of its own or the browser's view 1 — with the pass's list
  (`display::wanted` reads it for any `F` press): from the window or from full screen it spans; with
  one display it says `one display` and nothing else; with no list or an empty one it does nothing
  (F's own test: `Shift+F` is another key). Not a sound's window (no picture, no full screen), not an
  image that does not decode (`image::Broken`: no picture), not while a streamed image loads nor in
  the `opening …` pass. A terminal: nothing (window-only; F1's `Shift+F` line, after `N · Shift+N`'s,
  says `in the window`); a window that spans, carried into a terminal by F12, keeps full screen there,
  not the span. The status row says `span: 3 displays — 7040×1440` for 3 s: the displays'
  box in the list's space — points on macOS and Wayland, pixels on X11 (`display::span_words`).
- **Leaving**: `Shift+F` or Esc leave the span — full screen stays, on the window's display; Esc
  again leaves full screen; `F` leaves both. While it spans, `N` / `Shift+N` say `spanning every
  display (Shift+F leaves it)` and move nothing; the view's keys (`0`, `A`, `1`, `+`, `-`), the wheel
  and the drags do nothing — a span shows the whole picture contained — and the view is the window's
  again after it. ← / → to the folder's next image keeps full screen (08 §4a's `Kept`) but not the
  span: `Shift+F` again.
- **The ask** is `full_screen(ctx, Display::Span)` in every pass that keeps it (`Display::spanning`),
  cleared as each pass begins, as `F`'s. Going between `Current` and `Span` is no change of the
  window's full screen (`display::carry` compares on / off): no platform call, `Hops` kept — a full
  screen moved before a span still puts the window back on X11 (`pl_span_is_no_change_of_full_screen`).
- **The slices** (`display::span`, pure): the displays' bounding box in the list's space
  (`Monitor::area`; a display that says no size left out of it), the picture contained in it,
  centred (`zoom::fit_scale`), and per display its slice — the whole picture in its viewport's
  points (on X11 its pixels over its scale) and its part: the source in picture units, the texture's
  coordinates, where it is drawn. A gap between displays keeps its share of the picture, unseen, as a
  bezel. A1 (`display/tests.rs`): side by side, stacked, different sizes, ×2 beside ×1 in points,
  X11's ×1 beside ×2 in pixels, a gap, one display, an empty list, a display without a size.
- **The window** draws its own display's slice (`display::spanned`, which also hands the shell its
  texture and shape; its map is that slice's picture, the window's corner taken as its display's),
  its status row on that display only. **The shell** asks one viewport per other display
  (`display::viewports`, the kit's rule too — none while the full screen applied is not the span, in
  a scripted run but under `SOPEN_FULLSCREEN_LOG`, with one display, or with the window's display not
  in the list): an egui immediate viewport — a window of its own: eframe turns egui's embedded
  viewports off on macOS and Linux, `native/winit_integration.rs:49-59`, and sopen never turns them on
  — undecorated and not made active (the window keeps the keyboard), drawing its slice of the
  window's texture on black in every pass of the window — a video's new frame (`tex.set`,
  `media.rs:2454`) in every slice. **macOS**: over its display's points
  (`with_position`, `with_inner_size`: egui-winit sets them as points at creation, `lib.rs:2354-2358`,
  and as the new window's pixels after it, `:2528-2531` — the same points); not `with_monitor`, which
  ends in winit's `toggleFullScreen`, a Space of its own (`macos/window_delegate.rs:782`, `:1418`).
  **Elsewhere**: borderless full screen on its display (`with_monitor(i)`, i the display's handle's
  place in the window's own `available_monitors()` — egui's index is winit's order, not the list's;
  creation reads the event loop's list, `egui-winit lib.rs:2225`, `SetMonitor` the window's, `:2067`).
  A viewport is its display's: its id is the display's (`Monitor::key`: name, origin and size as
  listed), not its place in the list — winit's lists shift as displays go (X11 skips a CRTC turned
  off, `x11/monitor.rs:251-255`; Wayland removes the output, `wayland/state.rs:328-334`), and egui
  sends `SetMonitor` itself only when a builder's index changes (`viewport.rs:955-959`). A viewport
  new since the last pass, or whose display's place in winit's list changed, is put on its display
  once more (`display::retargets`, `SetMonitor`) — fix round 1: keyed by the place, unplugging the
  middle of three displays handed its window, unmoved, to the right one's slice. How each is made is
  `display::builder`'s.
- **Leaving closes them**: the shell stops asking; egui drops a child viewport a pass did not show
  (`egui context.rs:3260-3270`) and eframe its window (`wgpu_integration.rs:1330-1340`). The pass a
  close goes through has no full screen (`full_screen_after`), so none is asked then.
- **Input from any display**: a span viewport's keys and typed text (`display::forwarded`) reach the
  window's next pass as its own (`display::with_span_keys`) — `Shift+F` and Esc there leave the span;
  its pointer does not (and none in a scripted run, whose input is ignored). A viewport's own pass is
  left as it is by the shell's input hook and pass hooks (`gui::FKeyInput`, `gui::span_pass`: any
  viewport but egui's root), so F12 and Cmd/Ctrl+digits typed there are made in the window's pass,
  as typed in it — the switch asked, F1…F10 — and the key help, a dialog, cut-off rows, page views
  are the window's alone (fix round 1: the hooks ran in every viewport's pass, taking F12 there and
  drawing F1's help on every display).
- **Measured rooms**: winit lists a Wayland output by its mode's pixels and a whole-number scale
  (`wayland/output.rs:48-58`, `:87-90`; its position, the logical one times that scale, gives the
  logical origin exactly, `:61-75`), so at 150 % its room is listed too small (a 3840×2160 output:
  1920×1080 points, not 2560×1440). What a full-screen window says of its display is kept
  (`display::Rooms`, by `Monitor::key`): the window's own — full screen by winit's word, which
  macOS's simple full screen is not, so never there — and each viewport the pass showed full screen
  on its display, where the list is in points (macOS, Wayland; X11's pixel sizes are exact). What a
  window says is its pass's own screen in points (`display::reported`: the screen rect egui-winit
  makes from the inner size alone, `egui-winit lib.rs:328-334`) — not `ViewportInfo::inner_rect`,
  which needs the window's position (`lib.rs:1430-1431`) that Wayland never gives (winit's
  `inner_position` is always an error there, `wayland/window/mod.rs:268-270`): read so, nothing
  was ever measured on Wayland (fix round 2). The next pass's list carries it (`Monitor::measured`,
  `room()`) and the span is laid out on it; until a display is measured it is laid out as listed
  (not black); measured again at another size, the new one; at another resolution it is another
  display by its key, laid out as listed until measured — what was measured of a display the list
  no longer has is forgotten.
  `SOPEN_FULLSCREEN_LOG` gets `span: display K/N measured WxH, listed WxH` once where they differ by
  more than a point — the line A2 reads.
- **A display unplugged**: the list is read every pass of a span; the span is laid out again over the
  displays left (`pl_span_follows_the_displays_as_they_go`), or, fewer than two left, ends
  (`display::span_holds`) — full screen kept, `one display` said.
- **`SOPEN_FULLSCREEN_LOG`** adds a line each time the viewports change: `span: the window on display
  2/3, viewports on display 1/3 <name> WxH@X,Y over X,Y WxH; …` (elsewhere `… full screen on it`),
  then `span left: 2 viewports closed`. It says what was asked for, not what AppKit or the compositor
  made of it.
- **What the kit drives and what it does not**: the list read for a pass (`display::reads`: every
  pass of a span), the viewports, their ids and what is put on its display again
  (`display::viewports`, `display::retargets`), how each is made (`display::builder`), what a
  viewport's keys give the window (`display::forwarded`, `display::with_span_keys`), which
  viewports need winit's list of monitors (`display::placed`: only those full screen on a monitor —
  not macOS's, not a pass without a span, which every window's every pass runs through; fix round
  2) and what is measured (`display::Rooms`, `display::reported`: the kit runs each such viewport's
  pass with the screen its platform would give, no `inner_rect`) are one function each that the
  shell and the test kit both call, so dropping one fails tests. The shell's own steps run in no
  test: finding a display's place in winit's list, showing an immediate viewport and painting its
  slice, sending `SetMonitor`, counting the viewports shown (for `span left: n`), and measuring the
  window's own display (the kit's window keeps the test's size and says no full screen)
  (`gui::show_span`, `gui::measure_span`).
- **[가설], not run** (no session sees two displays; A2): on macOS, whether a borderless viewport
  covers its display's menu bar and Dock (the window's simple full screen sets the app's presentation
  options to auto-hide them, `window_delegate.rs:1766-1767` — on every display [가설]) and lands on its
  display's frame; on Wayland, whether creation's output is the one asked (the event loop's list in
  the window's order [가설]; the `SetMonitor` after it reads the window's), and whether **a display at
  a fractional scale** is laid out right once measured (a 3840×2160 output at 150 % — scale 2 [추정:
  KDE rounds the `wl_output` scale up] — listed 1920×1080, measured 2560×1440 [가설: that a
  full-screen viewport's screen rect there is its output's logical size — its inner size over the
  window's fractional scale]) — A2's first look
  on KDE, the log's `measured` line decisive; on X11, the viewports' borderless full screen on their
  monitors; everywhere, the slices' alignment across bezels and the window's own slice, laid out
  from its display's corner.
- **Measured here** (the Mac session, one display): `SOPEN_KEYS=Shift+F` on an image says `one
  display` on its status row and nothing else (`SOPEN_SCREENSHOT`, looked at); `help=1` shows the
  `Shift+F` line after `N · Shift+N`'s; with `F,Shift+F` under `SOPEN_FULLSCREEN_LOG` the log holds
  `entered` and `left` only — no `span` line — and the full screen's status row says `one display`
  (shot, looked at).

Span's slices and viewports are **[가설]** on real displays: no session can see two (the Mac session's
machine has one; no window may open on the owner's Linux laptop; CI has no display). What a session
measures: the slice geometry and the viewports asked for, against the test kit's fake monitor lists
(A1). The slices' alignment and the viewports on real displays are the owner's look (A2). **PL-span
merges on A1 alone** — with one display `Shift+F` only says `one display`, so no span viewport can be
made where a session runs, and `SOPEN_FULLSCREEN_LOG` says the viewports asked for, not their frames;
PL-display merges on A1 and the installed build's status row. The release note says what A2 has not
yet seen, and a defect A2 finds is an F row (visible by default when used).

## 5. Player features (the video view; a sound's window where it plays)

Keys: taken before PL-transport (`gui/media.rs:4980-5091` on 150f85b) were F, Esc, Shift+L, R, L, 0, A,
1, +, −, Space, I, O, E, M, Delete, Backspace, ←/→ (±1 s), Shift+←/→ (±5 s), Alt+←/→ (±1 frame),
Cmd/Ctrl combinations, F-keys, and §4's N, Shift+N (PL-display) and Shift+F (PL-span); the viewer takes
plain 1, 2, 3, F9, Esc/F3, Enter and Insert (`view_keys.rs:105-118`, `:338`, `:355`). PL-transport took
↑/↓, Shift+M, PgUp/PgDn, Home/End and the typed `[ ] { } \ ₩`; J, D, S and T are free in the media
window, the image window, the browser's viewer rows (`browser/keys.rs:616-624`) and the view keys; the
only other M is Cmd+Shift+M (a git-panel key, `keys.rs:670`).

| Feature | Key | What it does | Where |
|---|---|---|---|
| Volume | ↑ / ↓ | ±5 %, 0–100 %, on the status row; kept for the run. **Built** (PL-transport): the output's gain at once, no restart | window, terminal (local), sound |
| Mute | Shift+M | mute on / off (M, Mono → Stereo, becomes exact so Shift+M is free — a behaviour change with its own test). **Built** (PL-transport): the window's; `M` exact, a held one toggling once | window, terminal (local), sound |
| Chapters | PgUp / PgDn | previous / next chapter (§3.2's timeline times; the status row names it `chapter 3/12 — Title`); a file with none: −/+60 s. **Built** (PL-transport): numbered among the chapters the edited timeline holds; PgUp more than 5 s into a chapter goes to its start | window, terminal, sound |
| Start / end | Home / End | the first / the last frame. **Built** (PL-transport): End stops playback there | window, terminal, sound |
| Speed | `[` `]` · `{` `}` · `\` (typed) | ×0.9 / ×1.1 · ×0.5 / ×2 · back to 1× (`\`, or `₩`, which a macOS Korean layout types for it [추정: which key types `₩` there is not checked]), 0.25×–4× (`atempo` chained past 0.5–2, `setpts`; the playback's frame and sample counts and its clock scale with it, `playback.rs:1-11`, `:900-983`); status `speed 1.5×`. **Built** (PL-transport): the window's speed; a change while playing restarts through `play()` at the playhead | window, terminal (local), sound |
| A-B loop | (none) | with the loop on (Shift+L, on by default for video) and a selection (I/O), a playback **started inside the selection** loops the selection; started outside it, the whole plays as today — so a selection made for a cut does not change Space from elsewhere (08 gets the line, with a test). **Built** (PL-loop-list): decided where the owner starts the playback or moves the playhead, kept by every restart after; a selection shorter than 0.5 s is not looped (round 1: one a frame long would start ffmpeg again every frame); cleared (Esc) while it loops, the playback plays on from the playhead | window, terminal, sound |
| Next / previous file | `>` / `<` (typed) | the folder's next / previous video or sound, by 08 §4a's step rules (the list's bar follows, unsaved edits ask first: `08-viewer.md:228-237`), in name order as the browser lists it, wrapping as images do (`image/walk.rs`); full screen, volume, mute and speed kept; the subtitle choice and the audio track start again from the new file's defaults. **Built** (PL-loop-list): contain / fill kept too (08's step rule); the next file opens paused; the audio track starts again from the new file's first pick (PL-tracks); subtitles are not built yet (PL-subs) | window, terminal, sound |
| Resume | (none) | a file opened again starts where it was left (> 5 s in, > 5 s before the end), the status row says `resumed at 12:34 · Home: from the start`; not when an earlier session's recovery rows are up (they ask first). Kept in sopen's state directory (`SOPEN_STATE_DIR`, `cache.rs:49-60`), keyed by host, path, size and modification time, forgotten after 90 days; not kept for a file shown at a git revision. **Built** (PL-loop-list): `<state>/resume.json`, written when the window closes or its file is replaced | window, terminal, sound |
| Audio track | `#` (typed) | the next audio stream in file order (`-map 0:a:N`). sopen picks the first one itself — the first stream ffprobe marks `default` (ffmpeg 8.0.1 and 9.1 keep an input's mark on a stream mapped straight from it, copied or encoded, but mark only the first of the streams that come out of a filter graph — as Save's render maps them, `-map [caN]` with no `-disposition` — Matroska and MOV alike, and M4A for the filter outputs, measured; so a saved file's first stream is the one marked), else the first — and maps it explicitly in playback and the waveform (before PL-tracks neither passed `-map`, `playback.rs:987-1017` and `media/wave.rs:176-200` on 2256ac5, so ffmpeg's own rule picked — a stream marked default, then the one with the most channels, 8.0.1 and 9.1 alike; a file whose default is not ffmpeg's pick changes which track plays first, a test says so); status `audio 2/3 — kor`; the waveform stays on that first pick (another track's waveform would re-read the whole file, remotely too). **Built** (PL-tracks): `Probe::first_pick` and each stream's `default`, `language`, `title` and `layout` (`ffmpeg.rs:964`, `Track`); `-map 0:a:N` right after the input in every sound playback decodes (`audio_cmd`, `playback.rs:991-1021`: the first piece's, started by the playback, `:886`, and each next piece's, `:738` — so a restart, a seek, a speed, a loop, an edit list's next piece play the stream chosen; a new decode size leaves the sound running) and in the waveform's three entries (`wave::command`, `media/wave.rs:177-208`: the window's start and its resume after a preview, and the preview, `preview.rs:338`); the waveform's lanes and names and the sound's line follow the pick's channels, layout and rate (`Media::wave_channels`, `wave_rate`) while `Media::channels`, Mono → Stereo and everything Save reads stay the first stream's. `#` is the window's (`MediaWindow::track`, beside the speed: the pick when the window is made, kept by a Save's reload where the saved file has it when `#` chose it — else the saved file's first pick, which can be another stream than the file's was (`reload`, `media.rs:4824-4829`) — not carried by `<` / `>`), read from the typed text — a window sends Shift+3 as its digit key with Shift and the text (no view key: a digit with Shift is `Press::Other`), a terminal the text alone; a playing playback starts again at the playhead, a paused one does not; `one audio track`, `no audio track`; the language unless `und`, else the title; the info row and a terminal's status row keep `audio 2/3` while it is not the first pick (`playing_words`); playback pans Mono → Stereo only while the stream playing is mono (`play_source`, `media.rs:3004-3014`), as Save pans mono tracks only (`ffmpeg.rs:1950-1956`) — a stereo stream `#` chose plays as it is | window, terminal (local), sound |
| Subtitles | J | off → each subtitle (embedded streams in file order, then sibling `.srt`/`.vtt` with the video's stem) → off; a bitmap track (DVD, PGS, DVB) is burned into the decoded picture (`[0:v][0:s:N]overlay`, before `scale`) for playback and the paused frame; a text track is drawn at the picture's foot in the window with a size and colour that are `chrome.rs` tokens the unit adds (AGENTS.md:185-190; larger in full screen), one cells row under the frame in a terminal; status names the track. Cue times are read with the input's start time kept (`-copyts`) so they match chapters and the timeline | window, terminal |
| Deinterlace | D | `bwdif=mode=send_frame` (one frame out per frame in, before `fps`) on / off for playback and the paused frame; status `deinterlace` | window, terminal |
| Screenshot | S | the frame at the playhead at the source's size, turned as shown, not cropped, as PNG next to the video: `<stem> 0-12-34.567.png`, a new name if it exists (`write_new_sibling`, `remote/mod.rs:937`, returns the name it used); status names it. Not on a file shown at a git revision, which refuses Save and Export already (`media.rs:30-32`): S says so | window, terminal |
| Always on top | T | the window above others, on / off (winit's window level). **Wayland**: winit 0.30.13 cannot set it (`wayland/window/mod.rs:430` is empty) — `T` says `keep above: the desktop's window menu (KDE: Alt+F3 ▸ More Actions ▸ Keep Above)` on the status row | window (macOS, X11; Wayland says how) |
| Full screen by mouse | double-click the picture | as `F` | window |
| Open by dropping | drop a file on a window | in the browser: opens it as Enter would; in a window of its own: replaces its file as `>` does (unsaved edits ask first) when it is a video or sound, else the status row says `not a video or sound: open it from the browser`. **Wayland**: winit 0.30.13 sends no dropped file there (only macOS, X11, Windows do) — the help text says `not on Wayland`. **Built** (PL-loop-list): the browser of this machine's folders only; the media window of its own | window (macOS, X11) |

Notes:
- Volume above 100 % (mpv's boost) is not offered: it clips through cpal's f32 path.
- `.`/`,` (mpv's frame step) are not added: Alt+←/→ is the frame step, one table.
- Up/Down change volume, not ±60 s (mpv): PgUp/PgDn take the big steps, and ↑/↓ volume is the
  common viewer convention (the browser's viewer does not use ↑/↓).
- Typed-text keys (`[ ] { } \ < > #`) depend on the keyboard layout; the help text names the
  character.
- Embedded subtitles of a remote file are read through the byte server; extracting a track may read
  much of the file [추정] — PL-subs measures it on a remote MKV and says so on the status row
  while it reads.
- Bitmap tracks, measured first by PL-subs (each restart is a fresh input seek: `media.rs:2592-2597`,
  `:643`, `playback.rs:966`): (1) a cue already on screen at a seek point may never be read [추정] —
  measured on MKV and m2ts with a play start and a paused frame inside a cue that began more than a
  keyframe interval earlier; if it is lost, the stated limit is "a bitmap cue in progress at a seek shows
  from its next update" (a preroll — a second input of the same file for the subtitle stream, seeked
  earlier — is a later row); (2) a track whose first cue is after the seek point must not stall the
  overlay (a fixture with a late first cue, ffmpeg 8 and 9); (3) on a turned picture the subtitle canvas
  keeps the source's size, so it is scaled to the turned frame's width and laid at its foot: subtitles
  stay upright, as text ones do; (4) overlay before `scale` composites at source size — the CPU cost of a
  4K PGS track is measured. The speed's `setpts` applies to the subtitle input too.

**As built (PL-transport, 2026-12-06)** — the keys in `gui/media.rs` (`MediaWindow::player_keys`,
`typed_of` with `SPEED_KEYS`, `step_volume`, `toggle_mute`, `set_speed`, `chapters`, `chapter`, `jump`,
`stop_at_the_end`, `playing_words`), the playback's half in `gui/playback.rs` (`Shared::set_gain`,
`atempo`, `speed_within`, `Source::speed`, `Player::{speed, set_gain, gain}`), the chapters in
`ffmpeg.rs` (`Chapter`) and `gui/media/timeline.rs` (`places`):
- **Where**: the media window — a video's and a sound's, a window of its own and the browser's view 1
  — and a video's view in a terminal (10 §8), one key handler for all. Each key with exactly its
  modifiers (`zoom::exactly`, a toggle `zoom::pressed_once`); ↑ / ↓ and PgUp / PgDn step on while held.
- **Volume** is the run's (`media::VOLUME`, percent; a test window gets one of its own), **mute and
  speed are the window's** (a new window plays at 1×, heard: a forgotten mute does not carry to the
  next file — PL-loop-list's `<` / `>` keep the same window, so they carry there). The volume and the
  mute are the mixer's gain (`Shared::gain`, an `f32`'s bits read at every callback): changed at once
  with no restart, given to `Player::start` so a restart is at the level from its first sample, and
  synced every pass (another window's ↑ / ↓). No boost past 100 % (§5's note).
- **The speed**: `atempo` after `aresample=first_pts=0` and Mono → Stereo's `pan` (2× / 0.5× filters
  chained, the rest last; none at 1×, so a 1× command is byte for byte today's); the picture's `setpts`
  divided by the speed before `fps` — and three eighths of a frame later (`SPEED_SHIFT`): unshifted,
  at 2× every other frame falls half-way between two of the filter's slots, where the time base's
  rounding sent it to either (0, 2, 4, 6 came out 1, 2, 5, 7 on ffmpeg 9.1, measured; the window's
  2× test caught it), and a quarter put every fourth at 4× on the half (1, 4, 9, 13 for 0, 4, 8,
  12; fix round 1). So shifted, slot `k` shows the last frame before `k + ⅛` slots' time, every
  frame at least ⅛ of a slot from a half at 2×, 3×, 4×, 1.5×, 0.5× and 0.25× — none off at twelve
  speeds on a 30 fps Matroska file; a 120 fps one's millisecond times (the container's own rounding,
  ±0.5 ms, which no shift absorbs), scaled at a slow or a fast speed, can still move a frame by one
  slot, without drift — snapping times to the source's frame grid first is the row PL-speed-grid;
  each piece's
  frames and samples on the grid of the played time (`parts(.., per_s / speed)`), frames timed
  `t0 + index × speed / fps`, and the clock `speed` times the played time in all three of its ways
  (the sound heard, the wall clock without sound, the wall clock taken over) — half a frame and the
  next wake in timeline time and played time alike. `Player::restart_video` (X7-video's switch) keeps
  the playback's speed. A change while playing starts the playback again at the playhead through
  `play()` (rule 3); the status line is set after it (`play()` clears the row). A key that leaves
  the speed as it is (`}` at 4×, `\` at 1×) only says it: no restart, no gap in the sound.
- **The speed's keys** are read from the pass's typed text (`Event::Text` and an input method's
  `Ime(Commit)`, as the browser's keys read it; none while a field has the typing), each character
  taken out of its text: `{` arrives with Shift in the window and without in a terminal, `₩` as text
  alone; with Cmd/Ctrl neither backend sends text. ×0.9 / ×1.1 multiply (0.9 then 1.1 is 0.99, as
  mpv's); the row says two decimals at most (`speed 0.45×`).
- **Chapters**: ffprobe's `start_time` less the format's — the clock the packets are on, from which
  `-ss` counts (a Matroska file whose timestamps start at 2 s has its chapters at 2 s on, measured on
  8.0.1 and 9.1; MP4 and MOV clamp a first chapter to 0, so the A4 fixture is Matroska) — less the
  timeline's origin, the first tick at or after it — one that starts before the file's first sample
  at it, tick 0 (an MP3's encoder delay puts the file's start 0.025 s after an ID3 chapter at 0;
  fix round 1: that chapter was dropped) — at every place that tick plays (`timeline::places`: none
  where removed, twice where pasted twice), one a tick (of several, the one that starts last: the
  one playing there), numbered among those listed. PgDn: the
  next after the playhead's tick; past the last, as End. PgUp: the start of the chapter the playhead is
  in, or within `CHAPTER_BACK` (5 s, mpv's `chapter-seek-threshold`) of its start the one before — so
  pressed again while playing it never lands on the same one; before the first, the start. A file
  with none: 60 s back or on — on past the end, as End. A seek is as ← / →'s (`moved`, then
  `seek`; a playback goes on from there), the chapter named after it.
- **End** stops playback at the last frame (played from there it would end at once, and the loop
  would take it to the start — `play()` starts from 0 within 0.05 s of the end); Home plays on from 0.
- **The rows**: each key's line on the status row; the info row, and a terminal's status row after
  what the file is (§6), keep `speed 1.5×`, `muted` or `volume 80 %` while they are not the file's.
  F1's lines (`key_lines`, one text in both backends): `PgUp · PgDn`, `Home · End`, `↑ · ↓`, `Shift+M`,
  `[ · ] · { · } · \` — none window-only.
- **On a remote screen** (§6, rule 3): ↑ / ↓, Shift+M and the speed say `F12 plays it in the window`
  and change nothing (a level changed there would surprise the window it is carried to); PgUp / PgDn,
  Home and End move the paused frame.
- **Tested** (`gui/media/transport_tests.rs`, the window: A3 per key — the mixer's gain and what the
  recorder got of it, silent muted and half as loud at 50 %; the speed's restarts and the player's
  speed, and none for a key that leaves it as it is; Home / End playing and paused; A4 on the
  late-starting Matroska with a piece removed; an MP3's chapter before its first sample; A9 `{`
  as the window sends it, as text alone and as a commit, `₩`; at 2× a 2 s clip ending after 1 s of
  sound, tone then silence, every frame shown the one of its time and due by the drop rule; Save's
  bytes the same after every player key, rule 1; F1's lines. `gui/term/tests/video.rs`, the
  terminal: the keys on a local screen through `Sink::Recording`, A5 on a remote one (each key's
  F12 line), chapters and
  `{` / `₩` as the terminal sends them, the keys through the browser's view. `gui/playback.rs` and
  `chain_tests.rs`: the mixer's gain set while it plays, `atempo`'s chain, the clock's three ways at
  2×, the picture at 2×, 4×, 0.5×, 0.25× and 1.37× (fractional counts across an edit's boundary)
  on a driven clock, on H.264 in MP4 and FFV1 in Matroska, the sound at 2×, 4× and 0.5× — its count
  and its halves. `ffmpeg/tests.rs`: the chapters' start less the format's. `timeline/tests.rs`: `places`
  against the expanded timeline.) No test bounds how late a first frame or a pass is.
- **Not measured**: how `atempo` sounds at 4× and 0.25× (two filters chained) — tested for length
  and for which part of the piece plays, not listened to; the decode's cost at 4× (the picture's
  decoder reads four source frames a played frame).
- **Found, not fixed** (before this unit): a Matroska file whose timestamps start late is as long as
  its last timestamp to ffprobe (the A4 fixture, 4 s from 2 s, says 6 s), so the window's timeline
  runs 2 s past the picture, the last frame held.

**As built (PL-loop-list, 2026-12-06)** — the window's half in `gui/media.rs` (`loops_at`,
`loop_span`, `start_play`, `resume_once`, `keep_place`, `typed_of`, the `Window` hooks `take_step`,
`steps_media`, `kept`, `keep`, `tell`; `Fresh`, `read_local`, `read_remote`, `walked`), the place's
store in `gui/media/resume.rs`, the browser's half in `gui/browser.rs` (`step_viewer`, `dropped`) and
`gui/browser/panel.rs` (`media_step`), the window of its own's in `gui/image/walk.rs` (its `Walk`
walks videos and sounds too: `local_media`, `remote_media`, `Walking::dropped`), the opener's in
`main.rs` (`open_streamed`'s remote walk, the state folder to `media::open` / `open_stream`):
- **The A-B loop**: whether the playback loops the selection is decided where the owner starts it
  (Space, the transport's Play, a terminal's Play: `start_play`) or moves the playhead (← / →,
  PgUp / PgDn, Home, a click or a drag on the timeline: `moved`) — the loop on and the playhead
  inside a selection at least half a second long (`SHORTEST_LOOP`, `loopable`: a shorter one would
  start the decoders again every few frames, so a playback started inside it plays on as one from
  outside does) — and kept by every restart after (a speed, a decode size, a turn, an edit, the
  loop's own): a whole playback that a speed key restarts inside the selection stays whole, and the
  whole file's wrap to 0 is whole even where a selection starts at 0. Moving the playhead into the
  selection while a whole playback runs starts looping it (the coordinator's decision of
  2026-12-06, round 1: kept as built, reversible). Looping, the playback's pieces end at Out
  (`timeline::extract` to Out, its length Out's) — `Player`'s own end — and the wrap starts at In;
  a playhead found outside (an In or Out set while it played) starts at In. Its selection cleared
  (Esc) or made too short (I / O) while it loops: it plays on from the playhead as a whole playback,
  started again there through `play()` once the pass's keys are read (`unloop`), as Delete leaves
  it; and `play()` drops the loop of a playback whose selection is gone (Delete, an undo), so such a
  key starts it again once and a selection made again later is looped only by a playback started
  inside it. Every read of a playback's clock for the playhead — a pause, a restart (a speed, a
  turn, a decode size, its picture alone decoded again, Esc, `Shift+L`), the window hidden, a Save or Save
  As stopping it, the place kept on close — goes through `clock_of` (`Player::end`), so it never
  passes the playback's own end: a looped selection's Out, which its picture never passed (rounds
  2 and 3); while it plays, the playhead is `Player::pump`'s position, clamped the same way.
  `Shift+L` off while it loops the selection plays on past Out from the playhead.
- **`<` / `>`** are read from the pass's typed text (`Event::Text`, an input method's commit), as
  the speed's keys are (rule 5), in both backends — egui has no key for them; on a remote screen too
  (nothing plays there). The window asks its host (`take_step`); the browser steps by
  `panel::media_step` — files whose name is a video's or a sound's (`kind::by_extension`), the one
  on screen counted whatever its name (a `.ts`) — under 08 §4a's rules: the list's bar follows; the
  viewer leaves first (its close prompt; Cancel drops the step); refused, on the viewer's own row,
  where the active list does not show its folder, the tree or the editor is open
  (`< / > go through the folder the list shows: this file is not from it`), or no other video or
  sound is there (`no other video or sound in this folder`). The window of its own walks its folder
  as the image window does — listed once, at the first step, on this machine or over a connection of
  the file's host (`remote_media`: never listed here, A6) — each next file probed on the walk's
  worker (a remote one through a stream of its own, nothing fetched) and its window made as the first
  was (`Fresh`: its sound's output, the run's volume, the state folder, scripted or not); one whose
  probe fails says why in place (`image::Broken::typed`), `<` / `>` still stepping — and so does one
  a step or a drop opened that probes but none of whose frames decode (round 1: the window asks to
  close, `Walking::close_requested` refuses it and puts `Broken::typed` in its place; its failure is
  not the run's, `walked`'s settle), where the file the window opened on ends the window and the
  run as before. Kept across the step (`Kept::played`): a video's full screen and contain / fill
  (08's step rule), the speed and the mute — through a file that cannot be shown too (`Broken`
  keeps them); a sound has no full screen, so a video after it starts windowed. The next file opens paused,
  as Enter opens it; the audio track starts again from the new file's first pick; subtitles are not
  built yet (PL-subs).
- **Resume** (`resume.rs`): `<state>/resume.json`, a list of entries `{host, path, size, mtime_s,
  mtime_ns, at, saved}` — `host` the cache's host key (`local` here), `at` the place in the source's
  seconds (mapped through the edit list's pieces when it is written and read), `saved` when it was
  written. Written in one step (a temp beside it, 0600, renamed over it; the folder made 0700), one
  write at a time under the folder's `resume.lock` (`cache::Locked`, waited for up to a second, else
  nothing kept: round 1), when a window closes or its file is replaced (`<` / `>`, a drop), never
  every pass, and only if the owner
  moved the playhead since the window put it there; a place within 5 s of either end forgets the
  file's entry (watched to its end, it starts from the start); every write drops entries older than
  90 days and the file's earlier one (any size and time), and a read takes none of them. Looked for
  once (`resume_once`), when the decoders run and what an earlier session left is listed: not when a
  row asks something (its journal's rows, an interrupted Save's file), not at a revision, not once
  the owner played or moved the file; then the paused frame there and `resumed at 12:34 · Home: from
  the start` (whole seconds). The state folder is the opener's (`main.rs`: `SOPEN_STATE_DIR`, else
  XDG state) or the browser's (`Start::state_dir`, offered to its viewers through the context:
  `resume::offer`); a window told none — every test's but resume's own — reads and writes nothing. A
  scripted run reads it (a receipt can shoot `resumed at …`) unless its state gives `t=`, and never
  writes — the browser's viewers in one included (offered read only: `open_on` tells the browser,
  and the browser the terminal makes from HOST's handed-back state takes it from the one it
  replaces, `Browser::keep_places`, round 1); a preview, a file at a revision and a file that could
  not be shown never write.
- **Dropping**: the shell lets winit's `DroppedFile` through as egui-winit hands it over
  (`RawInput::dropped_files`); `ViewportBuilder::with_drag_and_drop` is a Windows-only switch
  (egui-winit 0.37 `lib.rs:2441-2446`), so nothing is set. The browser (`Browser::dropped`, each pass
  before its keys) opens a dropped file as Enter opens one of its list's — the bar on it where the
  active list shows its folder — the viewer on screen leaving first by the step's path (its close
  prompt); a list of another machine's folder takes none (`<path> is on this machine and this list
  shows box's files: open it from a list of this machine`: its viewer's F4 and views would reach the
  remote host's file of that path), nor do the editor, the tree or a dialog, nor what holds Enter —
  an opening, the editor's read or a listing on its way (said); a dropped folder is listed in the
  active list as Enter enters one (over a viewer: `<path> is a folder: drop it on the list`). The
  media window of its own (`Walking::dropped`): a video or a sound replaces the one on
  screen as `>` does — its close prompt first — and the walk goes on in the dropped file's folder on
  this machine (a remote walk becomes a local one only once the file on screen has left); anything
  else says `not a video or sound: open it from the browser`. An image window of its own takes none.
- **The help** (`key_lines`, one text in both backends): `< · >`, `Drop a file` (`in the window; not
  on Wayland`) and Shift+L's line names the selection's loop.
- **Tested** (`gui/media/loop_list_tests.rs`, the window: the A-B loop started inside — every frame
  the selection's, the second pass from In —, Space from outside playing on past Out, a whole
  playback started before In whose speed restart is inside the selection (it runs to the end, so the
  restart is inside whatever the pace) staying whole to its wrap to 0, the wrap to 0 into a
  selection from 0, Esc while it loops playing on from the playhead past the old Out, a selection
  made again after it not looped by that playback, Delete while it loops starting it again once and
  whole, a selection of 0.4 s not looped (0.5 s is), a
  sound's selection looped once `Shift+L` turns its loop on; resume written on close and read on
  open, Home and the end's guard forgetting it, the state file and its lock alone in its folder,
  recovery rows asking first, a changed file's time, a revision and a script; `<` / `>` as the
  window sends them, as text alone and as a commit, and what the next file keeps; F1's lines.
  `gui/media/resume.rs`: the store — the key's four parts, the 5 s guards, 90 days, a torn file, a
  write that may not wait refused while another holds the lock (no timing), one that may wait not
  written until the lock is let go, and four writers at once — each free to wait a hang's ceiling —
  keeping every place.
  `gui/term/remote/tests.rs`: the hand-back browser taking the run's rule for places.
  `gui/browser/panel.rs`:
  `media_step` over an image, a text file, a folder named like a video and a `.ts`.
  `gui/browser/tests/pl_loop_list.rs`, the browser's viewer: the steps (`>` as the window sends it
  and as text) and the bar, what is kept, the close prompt (Cancel, Discard), a lone video, `>` from
  a file of another folder (`… this file is not from it`); a dropped file with no viewer, over one,
  from another folder, a folder (listed; over a viewer, said), a remote list refusing it, a drop
  over unsaved edits (the prompt; Cancel keeps the file and its edits, Discard goes on); resume
  through a preview's hand-over, and a scripted run's browser reading it and writing nothing.
  `gui/image/walk.rs`, the window of its own: the steps, the title, what is kept, its output the
  test's; A6 over this machine's `sftp-server`, counting the connections the walk makes (one for the
  listing, one per file) — it skips where there is no `sftp-server`, as on the ff8 image
  (`sopen-ff8:img`), so only macOS runs it; a drop refused, asking first (Cancel keeping the edits),
  from another folder, on a remote walk making no connection, and a drop answered Cancel not
  carried out by a later close; a stepped file that does not probe and one that probes but does not
  decode, each said in place with `>` stepping on and no failure for the run, a real close there
  (Cmd/Ctrl+W) closing the window, the first file's failure ending the window as before; the speed
  and the mute carried across both. Every prompt and line said there and in the browser's tests is
  waited for (a prompt is painted invisibly in the first pass it is drawn in — egui sizes a new
  area first — so neither a fixed count of passes nor the browser having settled shows it: round
  2, found on a 32-CPU Linux host), and the loop's tests count the playbacks started from the one
  before their key. `gui/term/tests/video.rs`, the terminal: the A-B loop on a local screen, A5's
  resume (the paused frame, no player, no output opened), `>` through the browser's view on a local
  and a remote screen, and A5's step asking its host with nothing played.) No test bounds how late a
  first frame or a pass is: the loop's clips are 8 s (10 s in the terminal), so no wait reaches an
  end it does not ask for, and its waits are deadlines.
- **Measured here** (the Mac session, the debug build, `SOPEN_SCREENSHOT`, looked at): a 12 s
  320×180 clip with a place kept at 6 s opens in a window of its own paused on frame 60, its
  timecode `00:00:06.000`, the clock `0:06.00 / 0:12.00`; the row says `resumed at 0:06 · Home: from
  the start` whole from about 820 points wide (`SOPEN_WINDOW_SIZE=820x500`), and the window's
  default width for such a clip, 640 points, cuts it at `resumed at 0:06…` (the info row ends in
  `…` where it is too narrow, as before this unit) — the state file unchanged after it (a scripted
  run). The browser on that folder with `SOPEN_STATE='open=a.mkv' SOPEN_KEYS='text:>'` shows the
  next video, `256×144 · 10.00 fps · 0:03.00`, a text file between them skipped.
- **Not run on a real display**: a drop from a file manager (winit's `DroppedFile` on macOS and X11)
  — the kit plays `RawInput::dropped_files` as egui-winit fills it.

## 6. The terminal (10 §8)

A video's view in a terminal (X7-video) takes every key the table marks "terminal". Anything that
plays (volume, speed, a track) does nothing audible on a remote screen, where nothing plays; the
status row says `F12 plays it in the window` as Space does. The cells view adds: the subtitle row, the
audio stream (`audio 2/3`, PL-tracks), the speed and volume on the status row. Display keys, T,
double-click and dropping are window-only.

## 7. Acceptance (each a test or a receipt)

- A1 `N`/`Shift+N`/`Shift+F` against a fake monitor list (test kit): the ordered list, the chosen
  display, the platform call logged by `SOPEN_FULLSCREEN_LOG`; one display says `one display`.
- A2 the owner looks: on a Linux laptop with two displays (KDE Wayland) and on a Mac with an external
  display — `N` in full screen and windowed, `Shift+F` — the owner's receipt, because no session may
  open a window on the owner's laptop and the Mac session has no screen capture.
- A3 each feature's key in both backends (`TestWindow`, a terminal backend with `Sink::Recording`):
  its effect on the player (gain, rate, map, filter), its status line, and that Save writes the same
  bytes as before (rule 1).
- A4 chapters and cues through an edit that removes a piece holding one (rule 2), on a fixture whose
  start time is not 0 (made with `-output_ts_offset`, which both CI ffmpegs keep — AAC priming may
  not survive the edit list, AGENTS.md:139-146), so a cue read without the start time kept fails.
- A5 remote screen: no key starts anything (rule 3) — the play counter and the recorder's opens.
- A6 a remote file: sibling subtitles found through the remote listing; a screenshot written next to
  it with a new name when one exists (rule 4).
- A7 ffmpeg without `bwdif` (a `SOPEN_FFMPEG` wrapper that hides it): D says what is missing.
- A8 the help text: one text, window-only keys said, Wayland's `not on Wayland` said (T27).
- A9 the typed-text keys in both backends: `{` sent as the window sends it (key with Shift, plus
  text) and as the terminal does (text, no Shift) both change the speed.

## 8. Not in scope

Styled ASS rendering and HDR tone mapping (a later row, where the ffmpeg has the filters, §2), hardware
decoding (§2);
playlists beyond the folder; network streams beyond sopen's remote files; video filters other than
deinterlace; audio equalisers; a recent-files list (resume keeps positions, not a list).

## 9. Work units (sizes [추정] until measured; X7-video came in at 2× its estimate)

Each ships to receipt: merge → preview → the installed build's check (no window or sound on the
owner's laptop; the Mac session has no screen capture — display units add A2 as an owner item).

| Unit | What the owner sees | Must-fix bar | Receipt | Size |
|---|---|---|---|---|
| PL-display | `N` / `Shift+N` move the window or its full screen to the next / previous display; the display named | a full screen left on the wrong display or half-moved; a key acting with one display; the window's own full screen changed | A1, the installed build on the Mac: `N` read from `SOPEN_KEYS`, its status row `one display` from `SOPEN_SCREENSHOT` / `SOPEN_CELLS` (AGENTS.md:231-232), the help text; A2 (owner) after merge | ~300 product; **shipped** 2026-12-06 at 751 product lines (514 without comments and blanks), 807 of tests, fix round 1 included (§4 "As built") |
| PL-span | `Shift+F` spans every display | a viewport left after span off; the slices' geometry wrong against the fake monitors; a crash on unplug | A1; A2 (owner) after merge | ~400; **shipped** 2026-12-06 at 1014 product lines added, 181 removed (691 added without comments and blanks), 1303 of tests, the PL-display review's shared sequence (`display::carry`) and fix rounds 1–2 (viewports by display, measured rooms from the pass's screen, the viewports' F-keys, winit's list read only for them) included (§4 "As built") |
| PL-transport | volume ↑/↓, mute Shift+M (M exact), chapters PgUp/PgDn, Home/End, speed `[ ] { } \` | a Save that differs; anything audible on a remote screen; A/V drift at a speed; a speed key dead in one backend | A3, A4, A5, A9 | ~400; **shipped** 2026-12-06 at 549 product lines added, 75 removed (383 added without comments and blanks), 1448 of tests, fix round 1 included (§5 "As built") |
| PL-loop-list | A-B loop of a selection started inside it, `<` / `>` folder files, resume, dropping a file (not on Wayland) | a resume over recovery rows; a remote folder listed locally; a file stepped to that is not playable; Space from outside a selection looping it | A3, A5, A6 | ~350; **shipped** 2026-12-06 at 1036 product lines added, 93 removed (747 added without comments and blanks), 1952 of tests — the step and the drop in a window of its own through the image window's walk, made to walk videos and sounds too; review rounds 1 and 2 included (a late decode failure said in place, the speed and mute through a broken file, the hand-back browser's places, the loop's Esc / Delete / shortest selection, resume's lock; the playhead clamped to a playback's end, tests that wait for what they assert) (§5 "As built (PL-loop-list)") |
| PL-tracks | `#` audio track; sopen's first pick mapped in playback and the waveform (the first half of the PL-tracks-subs row, split 2026-12-11) | Save or Export writing other bytes after `#`; a restart (a seek, a speed, a loop, an edit list's next piece, a new decode size) playing another track than the one chosen; the waveform reading another stream than playback's first pick, or failing where the pick's channels differ from the first stream's; `#` starting or changing anything on a remote screen; `#` dead in one backend, or acting as another key (a view switch, the digit 3) in the window | A3, A5, A8, A9 | ~200 |
| PL-subs | J subtitles (embedded text and bitmap, sibling srt/vtt) | a cue shown at the wrong timeline time after an edit; a remote sibling missed; a bitmap track left burned in after J turns it off | A3, A4, A6 | ~350 |
| PL-misc | D deinterlace, S screenshot, T on top (Wayland says how), double-click full screen | a screenshot written over a file; D failing a playback where the filter is missing | A3, A6, A7 | ~300 |

Order: PL-display (message 34's explicit ask) → PL-span → PL-transport → PL-loop-list →
PL-tracks → PL-subs → PL-misc. Each unit updates 04's key table, 08's keys and 10 §8 for what it adds.
