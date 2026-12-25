# xtools — done (append-only)

Loop: ./loop.md · Each closed row or round appends one block at the bottom; nothing above it ever
changes. Rows here are snapshots, frozen when they moved. A later pass is a `re-verified` line in a
loop.md round section; a regression reopens as a new loop.md row with Source `regression:<ID>`.

## R0 (part 1) — VR-M closed 2026-11-24

- Round 0 is still open (XR-T, VR-W, XR-E, X-SPEC); this block moves its first closed row. Result:
  the trace and the draft below. Commit: b6cdc8e (PR #95).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| VR-M | ✅ done 2026-11-24 | Trace of today's Enter viewers, their keys and the text model's encoding assumptions: `../research/viewer-modes.md`; draft of 08's mode and encoding sections: `../research/viewer-modes-08-draft.md` (model separated from screen; its work units provisional until XR-T). The orchestrator re-read six of its citations in the code (kind.rs 157-165 and 238-240: UTF-16 never reaches text; text.rs 1612: lines found by the byte 0x0A; hex.rs 3650-3659: typed text read, not consumed; image.rs 3267: `1` = 100 %; testkit.rs 240-252: `Driver::key` sends no typed text) — all as cited. | research unit |

## R0 (part 2) — VR-W closed 2026-11-24

- Result: `../research/web-view.md`. Both platforms show the OS's own engine inside a rectangle of
  sopen's window, with no switch of the app's backend. macOS uses a WKWebView subview, plus a key
  monitor that gives Esc, the F-keys and Cmd+W/Q back, and the view is hidden under popups. Linux
  Wayland, where no child view is possible (wry accepts only X11 handles), uses WebKitGTK 4.1
  loaded at runtime and drawn offscreen into an egui texture. sopen still starts without it (the
  prototype's `ldd`: libc, libm, libgcc_s only). Remote pages load through a custom scheme.
  Plain XML and RSS render as run-on text in both engines; XSLT-styled XML renders.
- The orchestrator read the receipts (Linux `egui1-2-clicked.png`: CSS and a relative image
  applied, script not run, checkbox clicked; `egui-missing-unavailable.png`: the fallback) and
  wry 0.57.3 `src/webkitgtk/mod.rs:150-153` (only `RawWindowHandle::Xlib`). All as reported.
  Not measured: a real scaled display, real pointer and Korean IME input on Linux, and video on
  Linux (the laptop has no `gst-plugins-good`).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| VR-W | ✅ done 2026-11-24 | The OS's web engine in xtools on macOS and Linux Wayland, loaded at runtime (sopen must still start without it), remote pages and their resources, a page's security, XML in each engine. Output: `../research/web-view.md`. | research unit |

## R0 (part 3) — XR-T closed 2026-11-24

- Result: `../research/tui-gui.md`. Recommended architecture: **(A) one cell-grid UI core with two
  backends**, a terminal backend and a GUI backend that paints the same cells (the VGA font, glyph by
  glyph per cell) and hosts pixel regions at cell rectangles (images, video, native views).
  - Killed: (B) a separate TUI kept 1:1 with today's egui GUI by tests (the GUI must move onto the grid
    first anyway), and (D) the window as a terminal emulator (no native web view; kitty pictures over
    ssh at 6–8 fps).
  - (C) egui's shapes projected onto cells stays as a lint for screens not yet moved: the F7 dialog had
    158 glyphs off the grid, the hex window 1,337.
  - Measured: the 1:1 proof, the TUI→GUI switch in one process and across machines (the state sent over
    ssh, 1.1 s end to end), and terminal-picture rates.
  - The migration order starts with the file list in cells (`--tui`).
- The orchestrator recomputed the 1:1 proof from the dumps. The file list plus F7 with Hangul typed
  covers 3,000 cells. Under vt100, tmux and Linux, against the GUI backend's painted cells:
  - 0 background differences;
  - 0 foreground differences on painted glyphs;
  - 1 character difference, the `[GUI]`/`[TUI]` mode button, by design.
- It also read the prototype's GUI screenshot: PC Shell's look, with Hangul names on whole cells.
- XR-T also found that the owner's laptop terminals are kitty and herdr-app, not Konsole. The
  orchestrator confirmed this with `ps` (see the Tension added to `../research/fkeys-linux.md` §5).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| XR-T | ✅ done 2026-11-24 | The architecture of message 23 with a running prototype: TUI first and a GUI that is the same screen 1:1, the gap in today's GUI, the TUI→GUI switch, terminal graphics, video in a terminal, the migration order. Output: `../research/tui-gui.md`. | research unit |

## R1 (part 1) — the first code units, closed 2026-11-25

- Merged on 2026-11-24 and 2026-11-25. Each unit had one review round, and every must-fix was
  fixed before merge. CI passed on macOS and Linux for each merge commit's PR head.
  - Model units of 08: VM-6 the view keys (#97), VM-5 the view set (#98), VM-1 the encoding core
    (#99).
  - TUI floor of 10: XW-0 the crates (#104), XW-cells the cell core (#105), XW-input the terminal
    translator (#106), XW-help one help text (#107).
- Review fixes that changed a contract:
  - **#104.** unicode-width is pinned to 0.2.2. ratatui-core's halfwidth sound-mark compensation
    double-counts on 0.2.3, so `ﾊﾟ` took 3 cells against a terminal's 2.
  - **#106.** A terminal paste gives V's release after `Paste`, as a window's Cmd/Ctrl+V does.
  - **#107.** Help lists only the rows this machine can press. Key names stay neutral (`Ctrl/⌘+…`).
- Prerelease with VM-1, VM-5 and VM-6 and the specs: `preview-2026-11-24-1548-e974df9fc18e`,
  installed on both machines. The TUI floor ships with XW-kit's prerelease.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| VM-1 | ✅ done 2026-11-25 | 08 §13: the encoding core (#99) | coder |
| VM-5 | ✅ done 2026-11-24 | 08 §13: the view set (#98) | coder |
| VM-6 | ✅ done 2026-11-24 | 08 §13: the view keys (#97) | coder |
| XW-0 | ✅ done 2026-11-25 | 10 §17: ratatui-core, crossterm, unicode-width; the empty modules (#104) | coder |
| XW-cells | ✅ done 2026-11-25 | 10 §17: the cell core shared by the window and the terminal (#105) | coder |
| XW-input | ✅ done 2026-11-25 | 10 §17: crossterm events become egui events, as the window sends them (#106) | coder |
| XW-help | ✅ done 2026-11-25 | 10 §17: one help text on every machine, `Ctrl/⌘+…` (#107) | coder |

## R1 (part 2) — X-W1 closed 2026-11-25

- **Result.** `../09-web-view.md` §3.1, in the block "X-W1 result (2026-11-25)". Prototypes ran outside the repo on both engines: macOS WKWebView through objc2-web-kit, and Linux WebKitGTK 2.52.6 offscreen in an isolated headless session. Both used a real-time fake link at 50 ms RTT and 2 MB/s.
- **Held on both engines:**
  - a handler answering from a worker thread;
  - late pieces taken on the engine's thread;
  - no call after a stop, which macOS throws on;
  - turns that keep a later CSS request ahead of a long response.
- **A run of ranges on one handle held only with a spec change.** Media needs one checked handle per path and view, plus a 256 KiB block cache. A video played in 428–477 ms; re-checking every range never played within 60 s.
- **RTT counts.** About 4 and about 2 RTT, as §3.1 said. The first byte takes 5 RTT, and a page with N resources costs (N+2)×5 RTT in series.
- **What the units inherit (written in §3.1):**
  - WV-C: per-view handles, the block cache, checks plus the first piece in one turn. Batching is still to decide.
  - WV-A: the tombstone, and the stop that can come after the last byte.
  - WV-B: a GInputStream subclass, and a request stopped before its head. Linux sends no cancel then; the only signal is `resource-load-started`/`failed`.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| X-W1 | ✅ done 2026-11-25 | 09 §12: the stream-fed page handler prototype on both engines, before WV-C and WV-0 | research unit |

## R1 (part 3) — XR-E and X-SPEC closed 2026-11-25

- **XR-E.** Research in `../research/editor.md`, from primary references:
  - **Look:** PC Tools 6 Desktop / Notepads, with Turbo C++ 3.0's edit window.
  - **Buffer:** a piece table over the file's own bytes, measured against ropey and against a String.
  - **Highlighting:** syntect, already linked (0 bytes added), against tree-sitter.
  - **Keys:** played through the terminal translator.
  - **Layout:** the F4 layout drawn as cell mock-ups.
- **X-SPEC.** Item 3, the editor, is written as `../12-editor.md` (E1–E40).
- **Review.** Two engines.
  - **Round 1 was FIX.** 6 GPT findings + 12 Claude must-fixes. Orchestrator decisions:
    - E31: in a terminal, `^S` is confirmed only by a real F2 or a click.
    - E32: the guarded replace — a local exchange-and-verify, and a remote check before the rename plus a link check after it.
    - E33: `sopen file.txt` ends with the editor.
  - **The fix-check was FIX.** 4 + 7 gaps in the new mechanisms' failure states: a failed swap-back, an interrupted remote check, journal generations and durability, the CRLF boundary, the column's delete dialog, "Shift known" expiring, and the prompt lines.
  - **The orchestrator checked those fixes at their lines.**
- **Items 2, 4 and 5 were written earlier** (10, 08, 09; #100). With this, every item of `ssot.md` has its contract.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| XR-E | ✅ done 2026-11-25 | The editor of message 21: the PC Tools / Turbo C IDE editor's look and keys from primary references, the F4 layout, the left panel's tabs, the text buffer for local and remote files, saving through 07's safe paths, VS Code / Zed kept reachable. Result: `../research/editor.md`. | research unit |
| X-SPEC | ✅ done 2026-11-25 | The numbered document for item 3 (the editor), after XR-E, reviewed by two engines before any code. Items 2, 4 and 5 are written: 10, 08 and 09, merged 2026-11-24 (#100); item 1 shipped as #96. | orchestrator |

## R1 (part 4) — the window on cells, encodings and the web core, closed 2026-11-25

- **The window on cells (10 §17).**
  - **XW-kit** (#108): the test kit's text queries answer from cell layers too.
  - **XW-shell** (#110): route B (`create_native`, one event loop per process), F12 / Alt+G / Alt+digits, and the start-up failure path.
  - **XW-grid** (#113): the panes and the viewer sit at grid rectangles.
  - **XW-list** (#119) ships **X1a**.
    - The list, title, status and F-key rows are drawn in cells; Hangul takes two cells.
    - The kit's exact queries answer only from a whole cell text. Eleven s3/s4 lookups that had passed on the status row now hit their labels.
    - Release frame cost: 0.71 ms against 0.23 ms (F-list-perf).
- **Encodings (08 §13).**
  - **VM-2** (#114): the text document per encoding.
  - **VM-3** (#120): UTF-16/32 files with no known extension route to text.
    - Corroborated binary signatures refuse the pattern's guess. MZ needs a PE header or the DOS stub; ID3 needs its version and flags.
    - The text bar's encoding is never cut.
    - 09's page charset follows `pick`.
  - **VM-4** (#121): CP949 / EUC-KR through `encoding_rs`.
    - Character starts are proven by a sync byte, a line start within REACH, or a lazy phase checkpoint; with none, rows show ░, never a wrong glyph.
    - The guess (D39 (a)–(e)) is a Korean-first prior; real Chinese prose is stopped by (b)/(d). An ASCII-share criterion was tried and deleted.
    - encoding_rs and its WHATWG data are in THIRD-PARTY-NOTICES §6a; the stripped binary grows by 166 KB.
- **Web (09 §12).**
  - **WV-E1** (#117): `--browser`.
  - **WV-0** (#118): the component core and the scheme contract, which is head, exact-length body or fail; a stop at any point; head-less stops matched by URL and Range.
- **XW-dialogs** (#125): the list's dialogs and the F2 field in cells.
  - Fields keep egui's editor, laid out on cells, so clicks, IME and scrolling follow the cells.
  - A dialog stays between the title and status rows, at most 76 columns wide, with a black-cell shadow.
- **WV-C** (#124): the page server.
  - Paths: steps refuse `..` with no filesystem call, then realpath and a root check; a folder without its `/` is sent to `NAME/`.
  - Freshness: one checked handle per view plus a block cache; a fault forgets the file.
  - Range per RFC 9110; the charset comes from WHATWG's prescan or `pick`.
  - The budget counts bytes read; the local reader is FIFO-safe. Pipelining is WV-C2.
- **ED-0 + ED-buf** (#122): the editor's piece table.
  - The original file is shared and never copied; add blocks never move; the line index is LF counts per 4 KiB.
  - A CR LF pair is never split; undo is stored as pieces.
  - `restore` rebuilds a document for the journal; a piece from another buffer is `Stale`.
  - EB-1's memory bound counts what the file and buffer add.
- **Reviews.** Two engines per unit, then one fix-check; the orchestrator verified the last fixes at their lines.
- **Prereleases, installed on both hosts:**
  - preview-2026-11-24-2256-c9e2949510d2 (WV-E1);
  - preview-2026-11-25-0010-d7b90ce8cd82 (XW-list, WV-0);
  - preview-2026-11-25-0038-ddafaca53216 (VM-3);
  - preview-2026-11-25-0216-602a9e7157db (VM-4);
  - preview-2026-11-25-0243-380ec0c77e4b (ED-buf);
  - preview-2026-11-25-0340-f58623c45457 (XW-dialogs, WV-C).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| XW-kit | ✅ done 2026-11-25 | 10 §17: the test kit's text queries also answer from cell layers (#108) | coder |
| XW-shell | ✅ done 2026-11-25 | 10 §17: route B, F12 / Alt+G / Alt+digits, the start-up failure path (#110) | coder |
| XW-grid | ✅ done 2026-11-25 | 10 §17: the panes and the viewer at grid rectangles (#113) | coder |
| XW-list | ✅ done 2026-11-25 | 10 §17: the list, title, status and F-key rows in cells; ships X1a (#119) | coder |
| VM-2 | ✅ done 2026-11-25 | 08 §13: the text document per encoding, the bar's encoding, `SOPEN_STATE enc=` (#114) | coder |
| VM-3 | ✅ done 2026-11-25 | 08 §13: UTF-16/32 sniffed as text; corroborated signatures refuse the guess; the bar's encoding never cut (#120) | coder |
| VM-4 | ✅ done 2026-11-25 | 08 §13: CP949 / EUC-KR through `encoding_rs`: decoder, sync bytes, grid cut, lazy phase checkpoints, the default's step 3 (#121) | coder |
| WV-E1 | ✅ done 2026-11-25 | 09 §12: the CLI half of the address window, `--browser` (#117) | coder |
| WV-0 | ✅ done 2026-11-25 | 09 §12: the component core, the scheme contract, the shell's part (#118) | coder |
| XW-dialogs | ✅ done 2026-11-25 | 10 §17: the list's dialogs and the F2 field in cells (#125) | coder |
| WV-C | ✅ done 2026-11-25 | 09 §12: the page server (#124) | coder |
| ED-buf | ✅ done 2026-11-25 | 12 §16: ED-0 (folded in) and ED-buf, the piece table (#122) | coder |
| F-k_d1 | ✅ done 2026-11-25 | s6's k_d1: the Trash check runs on a worker; the test waits for it (#111) | coder |

## R1 (part 5) — the macOS web engine, encode, the views and the TUI, closed 2026-11-25

- **WV-A** (#126): the macOS engine — WKWebView in the window, a non-persistent data store per view, the rule list in a private store, link previews off, download menu items dropped; the close containment fix and Objective-C exceptions caught.
- **ED-enc** (#127): `Encoding::encode`, refusing a character the encoding cannot hold with the character, its offset and the encoding (`Refused`).
- **VM-7** (#128) answers owner message 20 in the window.
  - Keys 1/2/3 and 9 View switch the views; a view with unsaved edits asks first, and a running Save is waited for.
  - Hex for every file opens viewing (D35); F8 picks the text encoding in cells.
  - Each window counts its landed Saves, read before any switch; a hidden media view stops polling and parks its waveform.
  - What VM-7 did not build is VM-7b (08 §13).
- **XW-term** (#129) ships **X1b**: `sopen --tui`.
  - egui's cell layers painted to the terminal, diffed; 24-bit colour or the 256-colour table; kitty keyboard flag 1, mouse, OSC 52 (capped at 256 KiB).
  - The terminal is restored on close, panic and signals (exit 128+n); a real hang-up ends the run (it spun at about 92 % CPU before the review); an idle TUI makes no passes.
  - F12 or the `[GUI]`/`[TUI]` button switches in process, keeping dialogs, focus and textures; the button works over a modal.
- **Reviews.** Two engines per unit, then one fix-check; the orchestrator verified the last fixes at their lines. VM-7's fix-check found a refusal lost when the viewer leaves; XW-term's found the mode button's press surviving the switch.
- **Prereleases, installed on both hosts:**
  - preview-2026-11-25-0551-b01e688ce90b (WV-A);
  - preview-2026-11-25-0623-cb69ae806e10 (ED-enc);
  - preview-2026-11-25-0708-d472fa49f50e (VM-7);
  - preview-2026-11-25-0746-6a86f31b0541 (XW-term).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| WV-A | ✅ done 2026-11-25 | 09 §12: the macOS engine (#126) | coder |
| ED-enc | ✅ done 2026-11-25 | 12 §16: `Encoding::encode` and its refusal (#127) | coder |
| VM-7 | ✅ done 2026-11-25 | 08 §13: the egui binding of the view keys and the views (1/2/3, 9 View, F8 encodings) (#128) | coder |
| XW-term | ✅ done 2026-11-25 | 10 §17: the terminal backend and `sopen --tui`; ships X1b (#129) | coder |

## R1 (part 6) — pages, the help in cells, the editor's model, shared streams and receipts, closed 2026-11-25

- **WV-D** (#131) answers owner message 18: `.html`/`.htm` and styled `.xml` render as pages in the preview and the viewer (scripts off, outside requests blocked and counted, the folder as root); Page·Hex·Text; the source with the reason when no engine. #135 made its hand-over tests deterministic.
- **XW-help2** (#132): F1's help drawn in cells in both backends, shown in the terminal, one `⌘` face in every window.
- **ED-ops** (#133) and **ED-save** (#136): the editor's commands over the buffer (bounded work on one huge line) and its save path (§9.1's steps through `replace_guarded`: the local exchange, the SFTP link guard, reconcile by identity; the SFTP window before the rename stated as a limit).
- **VM-7b** (#137): one remote file's views share its stream and one save session, given back only once a hidden view's work ended; a viewer back within 06 §6.
- **XW-receipts** (#138): `SOPEN_CELLS` writes either backend's screen as text; TS-6 — an ambiguous-wide terminal gets §10's chrome stand-ins in one start-up round trip.
- **X3-hex** (#139): the hex viewer in cells in both backends — in the TUI the hex view where a hand-off box stood; the CP437 column's stand-ins through §10's table; the title row keeps the mode button's width (TS-1).
- **Docs:** the ledger (#130); X2 and X3 cut into units (#134).
- **The Linux host** was offline from about 19:50 to 22:40 KST (11-25); PRs' ubuntu CI stood in as the Linux gate and prereleases went to the Mac only until it returned (preview-2026-11-25-1338-d8733a5ee00a installed on both).
- **Reviews.** Two engines per unit, then one fix-check; the orchestrator verified the last fixes at their lines. Two CI-only failures were test races (a free-space-dependent oracle; a Save read after it landed), fixed in the tests.
- **Prereleases:**
  - preview-2026-11-25-0939-e59eda3fc46a (WV-D);
  - preview-2026-11-25-1008-623d6fc33266 (XW-help2);
  - preview-2026-11-25-1056-8e1391e16ad0 (ED-ops);
  - preview-2026-11-25-1148-c14204ebfe3e (ED-save);
  - preview-2026-11-25-1338-d8733a5ee00a (XW-receipts);
  - preview-2026-11-25-1406-ca5fee3974e1 (VM-7b);
  - preview-2026-11-25-1751-d98f95eb71eb (X3-hex, built at #140's commit after two cancelled macOS builds).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| WV-D | ✅ done 2026-11-25 | 09 §12: the page view in the browser (#131, #135) | coder |
| XW-help2 | ✅ done 2026-11-25 | F1's help in cells in both backends (#132) | coder |
| ED-ops | ✅ done 2026-11-25 | 12 §16: the editor's commands over the buffer (#133) | coder |
| ED-save | ✅ done 2026-11-25 | 12 §16: the editor's save path without a screen (#136) | coder |
| VM-7b | ✅ done 2026-11-25 | 08 §13: views of one remote file share its stream and one save session (#137) | coder |
| XW-receipts | ✅ done 2026-11-25 | 10 §17's X3: `SOPEN_CELLS` and TS-6 (#138) | coder |
| X3-hex | ✅ done 2026-11-26 | 10 §17's X3: the hex viewer in cells (#139) | coder |

## R1 (part 7) — the binary dialog, the text viewer, `--gui`, the switch's state and the views in a terminal, closed 2026-11-26

Five units merged and shipped one by one, each prerelease installed on the Mac and the Linux host.

- **X3-binary** (#143): the binary dialog in cells — the file's line, `[ Hex ]` and `[ Save to… ]`, the path field, the progress and the clash note; the window fitted to its rows.
- **X3-text** (#145): the text viewer and its preview in cells in both backends, wrapped and scrolled sideways by cells; in the TUI the text view where a hand-off box stood. CP437 stand-ins apply to chrome and control-character glyphs only: content keeps its letters (TS-1, TS-4, TS-6).
- **X2-gui** (#144): `--gui` — the window here, or with no display §7.1's line and exit 1 before anything is read; refused beside `--app` and `--tui`. A forward passes it only when the owner gave it (the automatic rule waits behind `AUTO_GUI` for XF); an older HOST that refuses it at parse time gets the run once more without it. HOST's bytes pass as they are read: a prefix on its lines held a terminal query once (the fix-check's find), so there is none.
- **X2-state** (#146): the switch's state, one JSON line, `"v": 1`, taken from one browser and given to a new one; checked as untrusted input wherever it is read or given; paths rewritten out and back; a dialog reopened only on its side, folder and entries, the pass that reopens it dropping its input. Nothing sends it yet: X2-host and X2-switch will.
- **VM-8** (#147): 08's views in the terminal — the window's slots with pages not drawn, so `index.html` opens on its source (3) in the TUI and on its page (1) in the window; a preview made under one backend is made again after a switch; the view keys through the translator.
- **Receipts** on the installed builds: the hex view and the text viewer in `--tui` (Hangul in two cells); the binary dialog's cells with a Hangul file name; `--gui --tui` exits 2; `--gui` without a display exits 1 with its line on the Linux host; `index.html` in `--tui` opens on its source, the bar reading `1 Page · 2 Hex · 3 Text`.
- **Reviews.** Two engines per unit, then one fix-check; the orchestrator verified the last fixes at their lines. CI-only failures were timing tests outside the units (F-timing), passed on a rerun of the failed job.
- **Prereleases:**
  - preview-2026-11-26-0456-3adfa7be05c1 (X3-binary);
  - preview-2026-11-26-0646-ca4b291f9d8a (X3-text);
  - preview-2026-11-26-0852-fa141481f257 (X2-gui);
  - preview-2026-11-26-0954-8e0c880d8956 (X2-state);
  - preview-2026-11-26-1027-3b186f4fca4b (VM-8).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| X3-binary | ✅ done 2026-11-26 | 10 §17's X3: the binary dialog in cells (#143) | coder |
| X3-text | ✅ done 2026-11-26 | 10 §17's X3: the text viewer and its preview in cells (#145) | coder |
| X2-gui | ✅ done 2026-11-26 | 10 §17's X2: `--gui` and its forward, with an older HOST's retry (#144) | coder |
| X2-state | ✅ done 2026-11-26 | 10 §17's X2: the switch's state, `"v": 1` (#146) | coder |
| VM-8 | ✅ done 2026-11-26 | 10 §17's X3 (08 §13's row): 08's views in the terminal (#147) | coder |

## R1 (part 8) — the hex window's questions, the preview side in cells and HOST's half of the switch, closed 2026-11-26

Three units merged and shipped one by one. The Linux host was back for #149's prerelease; from then on each prerelease is installed on the Mac and the Linux host.

- **X3-questions** (#149): the hex window's questions in cells — the close prompt, the first Save above 256 MiB, Write in place and Save As (one cell modal shared by the hex, image and media windows) — and the rows below its grid, with Tab into their buttons. Raising the close prompt starts its journal write, and the window is not ready until it lands.
- **X3-preview** (#151): the browser's preview side in cells — its frame titled with the file, the read's progress, `…` and why there is no preview. A text or hex preview paints its own cells inside it; a picture, a video, a sound, the info card and a page in a window keep egui's frame until X6, each one hand-off box in a terminal. The frame does not change while a file is prepared: a ready preview keeps its own, and before that the file's last ready preview or its name decides.
- **X2-host** (#150): `sopen --here --gui --state-stdin -- FOLDER`, HOST's half of the switch — the state from the first line of input, the window at that state, `sopen-xtools-state <json>` on F12, `[TUI]`, the close button or Cmd/Ctrl+Q and +W; exit 2 before any window for a state it cannot take. When the input ends with nothing to lose the window closes; otherwise HOST says `sopen-xtools-kept` and keeps the window. HOST's fds 1 and 2 go through relays, so nothing sopen writes sees EPIPE. §7.3's [추정] measured: a command run by `ssh -T` gets no SIGHUP when the local ssh is killed.
- **A merge of main broke three tests without a conflict.** #149 drew the close prompt in cells, so X2-host's `switch_host` tests found no `Cancel` to click; they now let the window settle first (`click_prompt`). The module gate runs again after every merge of main, before the push.
- **Receipts:** the hex view's Save As and close prompt, the same cells in the window and `--tui`; a Hangul `.txt`, a `.png` and a binary under the bar, the window's `SOPEN_CELLS` and the TUI's identical below the head line; `--state-stdin`'s F12 state cue, the kept cue with the window open at 25 s, and exit 0 with its output dead from the start.
- **Reviews.** Two engines per unit, then one fix-check; the orchestrator verified the last fixes at their lines. CI-only failures were timing tests outside the units (F-timing), passed on a rerun of the failed job.
- **Prereleases:**
  - preview-2026-11-26-1158-9f716b30e3a3 (the ledger, #148; the Mac only, the Linux host offline);
  - preview-2026-11-26-1346-9a6f00a05959 (X3-questions);
  - preview-2026-11-26-1552-2ac751ea2847 (X3-preview);
  - preview-2026-11-26-1726-01751df2b2d0 (X2-host, built after one cancelled run).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| X3-questions | ✅ done 2026-11-26 | 10 §17's X3: the hex window's questions and rows, and Save As, in cells (#149) | coder |
| X3-preview | ✅ done 2026-11-26 | 10 §17's X3: the preview side's frame and progress line in cells (#151) | coder |
| X2-host | ✅ done 2026-11-26 | 10 §17's X2: HOST's half, `--state-stdin` and its two cues (#150) | coder |

## R1 (part 9) — the switch across machines, and the editor's screen and dialogs, closed 2026-11-27

Three units merged and shipped one by one, each prerelease installed on the Mac and the Linux host. With X2-switch, **X2 ships**: F12 in `sopen --tui` with a target opens the window on HOST, and its close brings the TUI back with HOST's state.

- **X2-switch** (#154): the TUI's half of 10 §7.3.
  - **The run:** HOST's half goes over the forward's ssh (`-T`, `BatchMode=yes`, `SSH_ASKPASS_REQUIRE=never`) with the state on its input. Meanwhile the terminal is dimmed under §7.3's line with only Ctrl+C read.
  - **Coming back:** HOST's cue gives its state to a fresh browser; when HOST keeps its window, our ssh client ends at once; each outcome is its line. What HOST says is bounded and matched exactly.
  - **Before the switch:** it waits for every running write, including one a closed viewer left. Unsaved edits ask (Save, Save As, Discard, Cancel); Discard drops them only once HOST's state is back. An open git dialog or plan asks too.
  - **HOST's side:** it now hands back the viewer after its close prompt is answered, and the windows' Discard is one path (`Window::discard`).
- **ED-screen** (#153): 12 §4 in cells.
  - The frame, gutter, syntect rows, caret, block, scroll bar and the three rows.
  - One highlighter for the viewer and the editor through `LineSource`. The editor's worker reads a snapshot; a one-slot mailbox; no reply painted on a newer document; kept states every 64 lines.
  - EH-3: 18.73 MiB over a 16 MiB Rust file; its 16 MiB run is a hand run.
  - Release frame cost: 0.34 ms.
- **ED-dialogs** (#155): the editor's dialogs in cells.
  - **E6:** every prompt opens on Cancel; Enter presses the focused button; letters answer nothing.
  - **The boxes:** the close prompt, the conflict dialog, Ctrl/⌘+R's question, the encoding question and the F10 menus. Find, Replace's question and Go to line are on the status row.
  - **The exit protocol and E24** (no edits while a Save runs).
  - **The binding contract** for ED-layout: inputs to `press()` until a dialog is up, then `dialogs_ui` reads only the rest.
- **Receipts:**
  - **X2-switch, live across machines** (the TUI on the Linux host in a pty, the window on the Mac):
    - Branch builds: F12 at 4.07 s, the dimmed screen at 4.60 s; a folder made in HOST's window by F7 was listed in the TUI at 8.73 s; a second run shot HOST's window.
    - The installed builds after the release: the dimmed screen 0.5 s after F12, back with HOST's folder at 2.1 s.
  - **ED-dialogs:** the close prompt and the File menu over Hangul text at 80×25 are the same cell by cell in the window and the terminal.
- **Reviews.**
  - Two engines per unit (GPT by area, Claude whole), then one fix-check; the orchestrator verified the last fixes at their lines.
  - The editor units' reviewers found the multi-event-per-frame class: the kit's key helpers add idle frames that had hidden it. Briefs for UI units now ask for two events in one `drv.frame`.
- **CI:** CI-only failures were timing tests outside the units (F-timing), passed on a rerun of the failed job. #153's Preview needed three runs (one cancelled for runner capacity, one on F-timing's macOS web view test).
- **Prereleases:**
  - preview-2026-11-26-1849-258c75bf71fd (the ledger, #152);
  - preview-2026-11-26-2121-bd0433d29ce1 (ED-screen);
  - preview-2026-11-26-2308-51f7d3e6373d (X2-switch);
  - preview-2026-11-27-0001-405242b80cf8 (ED-dialogs).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| X2-switch | ✅ done 2026-11-26 | 10 §17's X2: the TUI's half over ssh, §7.3's outcomes, the question before switching; ships X2 (#154) | coder |
| ED-screen | ✅ done 2026-11-26 | 12 §16: §4 in cells, the shared highlighter, EH-1–EH-3 (#153) | coder |
| ED-dialogs | ✅ done 2026-11-27 | 12 §16: the editor's dialogs in cells with E6, ES-5 (#155) | coder |

## R1 (part 10) — the X4 cut and its first units, the address in xtools, channels, closed 2026-11-27

Eight PRs merged and shipped one by one, each prerelease installed on the Mac and, while it answered, the Linux host. Owner messages 25 and 26 came in this round; with WV-B and WV-E2, `sopen URL` opens the address in an xtools window by default.

- **The X4 cut** (#157): 10 §17's X4 in 14 units, with X4's rule for shared files (each unit's tests in its own `git_panel/tests_x4_<unit>.rs`, created by X4-graph; in a shared file a unit edits only the lines its row names, the second to merge rebases); X6, X7 and XF cut first.
- **X4-lanes** (#158): the git graph's lane glyphs in code page 437, one row a commit.
- **The URL fix** (#160): `sopen URL` with a KDE Plasma 6 HOST printed "opened … in the browser" and nothing opened. The forward imported `XDG_CURRENT_DESKTOP=KDE` but not `KDE_SESSION_VERSION`, so `xdg-open` ran the missing `kfmclient` and its exit-code shim reported success. The forward now imports `KDE_SESSION_VERSION`, `KDE_FULL_SESSION`, `XDG_SESSION_DESKTOP` and `DESKTOP_SESSION`. Post-release receipt through the real forward with a recording browser on the Linux host: the address and `KDE_SESSION_VERSION=6` reached it.
- **X4-kit** (#159): the dialog parts the git panel's dialogs need — choices (`(•)`/`[X]`, marked, not coloured), a multi-row message field (cut by cells, rows reused only for the very same text), a list with a bar, several fields and check boxes; the kit takes its own keys before egui's once-per-pass click.
- **X4-tree** (#161): the F10 tree in cells in both backends; a `SOPEN_CELLS` run waits until no tree request is in flight and blanks the title row's clock with the mode button; the switch-state test's flake fixed.
- **Channels** (#162, owner message 25): `sopen channel [stable|preview]` and `sopen update`, as llmux does — the channel is what brew installed; a switch installs the target first, relinks only if needed and retires the other formula last, so a failure never leaves no sopen on PATH; stable is refused before anything changes until the tap has its formula (the first `v*` release is the owner's).
- **WV-B** (#163): the Linux web engine — WebKitGTK loaded at runtime, one GTK thread for the process, offscreen views copied into egui textures, the sandbox probed and read back, a file view's main frame held to its scheme (every `about:` refused: a top-level `about:srcdoc` replaced the page, measured). Linux has no blocked-request count and shows no IME preedit (09 §2.3, §3.3).
- **WV-E2** (#164, owner message 26): `sopen URL` opens an xtools window with the address on every route; `--browser` keeps the system browser; no engine or no display falls back after a line.
- **Receipts:**
  - WV-B on the Linux host under a private headless KWin: the preview and the Enter viewer of an HTML file (CSS, a local image, a blocked outside image, Hangul, scripts off); 69 engine tests; quitting with a page open 5 times; the owner's session unchanged before and after every run.
  - WV-E2 on the Mac with the installed build: `sopen --here http://127.0.0.1:<port>/` → `opened … in xtools`, the page in the window with its script run and Hangul shown.
  - Channels on the Mac with real brew: `channel: preview (via brew)`; `sopen update` → up to date; `sopen channel stable` → the no-release line, exit 1, nothing changed.
- **Reviews:** two engines per unit, then one fix-check; the orchestrator verified the last fixes at their lines. The ~5,000-line WV-B split its reviewers by focus (GPT on the security contract, Claude on FFI and lifecycle). Found and fixed: a channel switch that could leave no `bin/sopen`, a GTK thread that could start twice, a file view that could show an `about:` document, a sandbox never read back, a receipt rule that could pass a changing screen, cues said after an early input end.
- **CI:** #162's first macOS run failed a stderr test that assumed two lines arrive in one read (macOS wrote them apart): reading and forwarding are now separate threads.
- **The Linux host** stopped answering ssh after #161's install; #162–#164 are installed on the Mac only, and WV-E2's Linux end-to-end receipt waits (F-wv-rest).
- **Prereleases:**
  - preview-2026-11-27-0138-dc7a9c97cc2b (the X4 cut);
  - preview-2026-11-27-0252-5be0be979975 (X4-lanes);
  - preview-2026-11-27-0359-4c7d3e73989d (the URL fix);
  - preview-2026-11-27-0514-d1cb4712b1aa (X4-kit);
  - preview-2026-11-27-0543-90f19943c845 (X4-tree);
  - preview-2026-11-27-0651-5f5819b8d386 (channels);
  - preview-2026-11-27-0805-4f752f12d09f (WV-B);
  - preview-2026-11-27-0837-17032859f5fd (WV-E2).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| X4-cut | ✅ done 2026-11-27 | 10 §17: X4 in 14 units, X4's rule for shared files, X6/X7/XF's first cut (#157) | orchestrator |
| X4-lanes | ✅ done 2026-11-27 | 10 §17: the graph's lane glyphs in code page 437 (#158) | coder |
| F-url-kde | ✅ done 2026-11-27 | The forward imports the desktop's KDE variables, so `sopen URL` opens on a KDE HOST (#160) | coder |
| X4-kit | ✅ done 2026-11-27 | 10 §17: choices, the message field, the list, several fields and check boxes in the dialog kit (#159) | coder |
| X4-tree | ✅ done 2026-11-27 | 10 §17: the F10 tree in cells; the cells receipt waits for the tree (#161) | coder |
| CH-update | ✅ done 2026-11-27 | Owner message 25: `sopen channel [stable|preview]` and `sopen update` (01 A18, §4b; #162) | coder |
| WV-B | ✅ done 2026-11-27 | 09 §12: the Linux web engine (#163) | coder |
| WV-E2 | ✅ done 2026-11-27 | 09 §12, owner message 26: the address window by default on every route (#164) | coder |

## R1 (part 11) — the git panel in cells, closed 2026-11-28

Thirteen PRs merged and shipped one by one, each prerelease installed on the Mac and the Linux host. With them every part of the git panel is drawn in cells in the window and in `sopen --tui`, except the planner's own dialogs (X4-planner2).

- **X4-graph** (#166): the panel's frame and graph in cells, and every X4 unit's test file.
- **X4-planner** (#168): the history planner's pane — rows, bar, scroll bar, note, buttons and keys' hint.
- **X4-pane** (#170): the details pane and the in-progress banner; a click on a step's button is the step's key.
- **X4-dialogs** (#171): the action dialog through the kit. What runs is what the screen showed: the TUI skips a pass while input waits, so every guard keeps the painting of the last pass that reached the screen (`cells::OnScreen`); a second move of the keyboard in one pass drops the Enters and Spaces after it.
- **X4-find** (#173): Find's field with its `Aa` toggle and the history search.
- **X4-lists** (#174): the command log, its entry shown whole, and the Backups list; a restore runs only from a list that was on screen.
- **X4-menu** (#175): the menu (F10, Shift+F10, a right click) and the filters (Ctrl+K). One git dialog at a time across panels side by side: the keyboard follows the open dialog, and an integration's dialog waits in its channel.
- **X4-dialogs2** (#177): every other action's form, the result dialog and "Stop git?" in cells; egui's action dialog is deleted. "Stop git?" asks about one run by its id and its Yes stops that run alone.
- **X4-quick** (#178): the quick edits' dialogs — Reword, Squash, Author and date, the plan's confirmation. `OnScreen` now tags each painting with its frame and its context, so a dialog not drawn in the last printed frame counts as unseen; a click or a keyboard move ends an input method's composition.
- **The Linux address window** (#167): its failures say their line once.
- **CI** (#169): the build jobs' limit is 60 minutes; macOS runners took 8 to 21 minutes for the same suite in one day, and #168's check was cancelled four times at 30.
- **Test fixes:** the hung-up terminal test no longer shares its pty with other tests' children (#172); a stand-in program written by a test is started through the busy retry, and the busy tests wait for a refusal (#176).
- **Receipts** (Mac, `--here`, an empty `SOPEN_CONFIG`, a private tmux): the window's `SOPEN_CELLS` and `sopen --tui`'s are byte-identical for each X4 unit's screens, on fixtures with Hangul names and messages:
  - the graph at 160×40 and a 90×30 side; the planner at 160×40;
  - the pane at 160×40 and 100×30, the uncommitted row and an edit stop's banner;
  - F7's Commit typed in Hangul, a restore's dialog, Fetch's and Edit a remote's forms; Merge's and Push's dialogs and a refused Check out's result;
  - Find and the search typed in Hangul;
  - the Backups list at three sizes (the log and its entry only in the in-test harness: their run times differ between two processes);
  - F10 on a merge, the repository's menu, also at an edit stop, and the filters;
  - F2 Reword, F8 Drop, a Hangul Reword, Author and date, and Squash.
- **Reviews:** two engines per unit (GPT and Claude), then one fix-check; the orchestrator verified the last fixes at their lines. Found and fixed, among others: a guard that trusted a painting from before a gap; a pass that copied a whole message (63 MB in ten idle passes for a 1 MiB Amend message, now none); a hidden box that blanked real cells; a stop question that outlived its write, then one matched by its words; an input method's composition left open by a click; a run's end dropped while a dialog waited (`try_recv` in a match whose arm waited).
- **Merging:** after X4-find merged, X4-lists' head merged cleanly with main but did not build; the merge script now refuses a head that does not contain main.
- **Prereleases:**
  - preview-2026-11-27-1026-f32f8056e6cc (part 10's ledger);
  - preview-2026-11-27-1426-9364048679ec (X4-graph);
  - preview-2026-11-27-1822-70714d3f0f79 (the Linux address window);
  - preview-2026-11-27-2041-4aa73975f1d6 (CI 60 minutes);
  - preview-2026-11-27-2141-b2c764b692db (X4-planner);
  - preview-2026-11-27-2226-90f8850f6963 (X4-pane);
  - preview-2026-11-27-2300-7eebce300b46 (X4-dialogs);
  - preview-2026-11-27-2331-1330e4bcbee0 (the hung-up terminal test);
  - preview-2026-11-28-0003-2393cd66cefd (X4-find);
  - preview-2026-11-28-0034-dcd6860b39c3 (the busy-stub fix);
  - preview-2026-11-28-0110-c12cde9f06fe (X4-lists);
  - preview-2026-11-28-0158-acfe74614909 (X4-menu);
  - preview-2026-11-28-0259-5f96aead6154 (X4-dialogs2);
  - preview-2026-11-28-0403-ee259ab2146f (X4-quick).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| X4-graph | ✅ done 2026-11-27 | 10 §17: the git panel's frame and graph in cells (#166) | coder |
| F-wv-linux | ✅ done 2026-11-27 | The Linux address window's failures say their line once (#167) | coder |
| F-ci-limit | ✅ done 2026-11-27 | The build jobs' limit is 60 minutes (#169) | orchestrator |
| X4-planner | ✅ done 2026-11-27 | 10 §17: the history planner's pane in cells (#168) | coder |
| X4-pane | ✅ done 2026-11-27 | 10 §17: the details pane and the banner in cells (#170) | coder |
| X4-dialogs | ✅ done 2026-11-27 | 10 §17: the action dialog in cells; what runs is what the screen showed (#171) | coder |
| F-hungup | ✅ done 2026-11-27 | The hung-up terminal test's pty is close-on-exec (#172) | coder |
| X4-find | ✅ done 2026-11-28 | 10 §17: Find and the history search in cells (#173) | coder |
| F-txtbsy | ✅ done 2026-11-28 | A just-written stand-in starts through the busy retry; busy tests wait for a refusal (#176) | coder |
| X4-lists | ✅ done 2026-11-28 | 10 §17: the command log and the Backups list in cells (#174) | coder |
| X4-menu | ✅ done 2026-11-28 | 10 §17: the menu and the filters in cells, one git dialog at a time (#175) | coder |
| X4-dialogs2 | ✅ done 2026-11-28 | 10 §17: every git dialog in cells, egui's action dialog gone (#177) | coder |
| X4-quick | ✅ done 2026-11-28 | 10 §17: the quick edits' dialogs in cells; `OnScreen` by frame and context (#178) | coder |

## R1 (part 12) — X4 closed: the planner's dialogs, the switch state's v2, and the git panel's dialog fixes, 2026-11-28

Eight PRs (#179 to #186) merged and shipped one by one, each prerelease installed on the Mac and the Linux host. With X4-planner2 no dialog of the git panel is egui's. With X4-state, F12 carries the tree and the git panel across, so X4 is whole except for X4-state2 (a history edit's own dialog's text, v3).

- **The ledger of part 11** (#179).
- **F-docs-cells** (#180): `docs/tui.md`'s cells lists are one line a part, and AGENTS.md points to them.
- **F-git-outcome** (#181): a result up stays until it is closed. Later results wait behind it, at most 8; past them, the next result up says how many were not shown. A result closes only once the screen showed it.
- **F-git-listq** (#182): a git dialog's run is never dropped under the tree or the list's question.
  - The tree counts as another dialog, and what a dialog returns is carried out.
  - The integration's dialogs wait for the list's question and the tree.
  - A pass in which any dialog slot of a shown panel changed during the git pass drops its keys.
  - Find's `Aa` takes no click while another dialog holds the keyboard.
- **X4-planner2** (#183): the planner's own dialogs in cells (a row's message, the author and dates, Esc's question, the run's confirmation), reading the pass's keys in order. A covered dialog counts as unseen, and the planner's ids are its own. The egui form parts and `dialogs::width` are deleted.
- **F-git-drafted** (#184): the host keys a dialog's reads by its serial and revision and borrows the draft. Ten idle passes with a 1 MiB message copy 0 bytes (31 MB before).
- **F-git-covered** (#185): a git dialog under another dialog is not on screen.
  - The F12 question counts as another dialog.
  - `cells::set_covered`: a covered pass records no painting.
  - The filters, the search and the log's entry leave their keys to a dialog drawn over them.
  - No covered dialog takes the keyboard.
- **X4-state** (#186): the switch state's v2.
  - **What crosses:**
    - the tree's bar and its folders;
    - each git panel's bar (looked up on HOST, then paged to), marks, details, filters and Find;
    - an action's dialog, the filters' dialog and the history search, with what is typed;
    - the planner's plan, which the question says goes.
  - **How the line is held:**
    - every list is bounded as it is parsed, and the line is held to 64 MiB both ways;
    - every commit id is looked up before use;
    - Archive's destination never crosses;
    - HOST fits its state to the line before sending it back, and says what it left out.
  - **Version:** v1 is still read, and v3 is refused.
- **Receipts:**
  - **X4-planner2.** On the Mac (`--here`, an empty `SOPEN_CONFIG`, a private tmux, 100×30), the window's `SOPEN_CELLS` and `sopen --tui`'s are byte-identical for the run's confirmation, a reword's message (also with Hangul typed), Author and date, and Esc's question.
  - **X4-state, the F12 receipt.** From `sopen --tui` through a stand-in ssh, with HOST's half reading the repository over SFTP and remote git:
    - the bar on a commit, two marks and Find typed into came back with the same rows and colours;
    - a plan with a squash row: the question came first, HOST showed the plan, and it came back as a change;
    - the fixture repository was unchanged.
  - **X4-state, the round trips.** In-process round trips of every listed state, among them a Hangul CRLF Commit message kept byte for byte.
- **Reviews:** two engines a unit (GPT and Claude), then one fix-check; I verified the last fixes at their lines. Found and fixed, among others:
  - a success that cleared a failure's dialog unread;
  - a dialog that closed itself and had its run dropped under the tree;
  - the list's Enter closing a run's end never on screen;
  - a covered planner question closing on [Enter, Enter] and losing the plan;
  - a host clone of the whole planner model every pass;
  - the filters taking Enter from a result drawn over them;
  - text typed into a dialog over the filters, lost;
  - a hidden panel's plan said to go and then dropped;
  - a state check stricter than the UI, which lost HOST's state on the way back;
  - an unbounded line;
  - Archive's path accepted on receipt.
- **Merging:**
  - Branches that met in a file were merged into each other before their turn, so each landed as a tree already gated: F-git-outcome into F-git-listq, F-git-listq into X4-planner2, and F-git-covered into X4-state.
  - F-git-covered's test of a dialog under F12's question moved onto a restore's dialog and a quick edit's, because under v2 a run's reopened confirmation switches without asking.
- **Prereleases:**
  - preview-2026-11-28-0456-ebc67fbfec47 (part 11's ledger);
  - preview-2026-11-28-0556-38c25a960bbf (F-docs-cells);
  - preview-2026-11-28-0631-fdc553856350 (F-git-outcome);
  - preview-2026-11-28-0734-d3e6196af5f1 (F-git-listq);
  - preview-2026-11-28-0813-4d3742248770 (X4-planner2);
  - preview-2026-11-28-0856-4a0035a54070 (F-git-drafted);
  - preview-2026-11-28-0949-7a5e0f75d84c (F-git-covered);
  - preview-2026-11-28-1037-a540d1f09ea6 (X4-state).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| F-docs-cells | ✅ done 2026-11-28 | The TUI's cells lists one line a part (#180) | orchestrator |
| F-git-outcome | ✅ done 2026-11-28 | A result up stays until it is closed; later ones wait (#181) | coder |
| F-git-listq | ✅ done 2026-11-28 | A git dialog's run is never dropped under the tree or a question (#182) | coder |
| X4-planner2 | ✅ done 2026-11-28 | 10 §17: the planner's own dialogs in cells (#183) | coder |
| F-git-drafted | ✅ done 2026-11-28 | The host checks a dialog's reads by its revision, not a copy (#184) | coder |
| F-git-covered | ✅ done 2026-11-28 | A git dialog under another dialog is not on screen (#185) | coder |
| X4-state | ✅ done 2026-11-28 | 10 §17, §7.4: the switch state's v2 carries the tree and the git panel (#186) | coder |

## R1 (part 13) — X5 closed: F4 edits in place; X4-state2, the dialog and remote fixes, F-timing's halves and F-git-kill, 2026-11-29 to 11-30

Twenty-four PRs (#187 to #210) merged one at a time, each with its own prerelease but #209: its Preview run failed its macOS gate on the tree family's F-timing test, which #210 fixes, and #210's prerelease carries both. #206's and #208's first Preview runs failed their Ubuntu gates on F-timing tests (below); the reruns passed. With X4-state2 X4 is whole. With ED-layout and its three follow-ups (ED-stream, ED-recover, ED-progress) **X5 ships**: F4 edits in place in xtools's editor, reads a remote file on the preview's stream, offers a crash's journal back, and saves on a worker that Esc stops. #210 merged one chain of eight branches, F-git-kill's last. 32 rows close: 30 merged (#188 to #210), F-tree-pool as spec'd, and F-tui-row3 with this ledger.

- **The ledger of part 12** (#187).
- **F-git-ids** (#188): every id of the git panel's rows, buttons and double-click pairs is keyed by its panel, so two panels side by side never act on each other's. These controls sense clicks alone, so Tab no longer reaches them.
- **F-menu-own** (#189): a box the git panel opens during its own pass (an action dialog or a quick edit from its menu, a menu from a right click or F10) stands over blank cells in that pass too, on the panel's side and on the side drawn before it (`blank_over`, `cells::keep`).
- **X4-state2** (#190): the switch state's v3 carries a history edit's own dialog with what is typed: a quick edit's Reword, Squash or Author and date, and the planner's message and author dialogs. One dialog of a panel crosses, the one in front; the question names any typed dialog behind it. v1 and v2 still read; v4 is refused. **X4 is whole.**
- **F-click-slop** (#191): `interact_radius` is 0 in both themes, so a click lands only on the control whose cells hold it. The four rects that caught a blank's click are deleted, and a crop handle's outer half grabs again.
- **F-dialog-wrap** (#192): `ops::dialog::wrap` walks a line once; a golden comparison with the old one over 3,000 texts shows the same output. `Part::Wrapped` shares rows, wraps them once a width and paints only the slice that shows: ten idle passes of a result with 64 KiB of stderr copy 0 bytes (2,882,440 before).
- **F-git-own-two** (#193): a read the git panel asked for, or a run's question asked again, waits for the owner's dialog and never takes its place. Questions wait in a queue of at most eight, the status row follows the dialog in front, no 100 ms tick runs while only held reads wait, and F12's question names what it would drop.
- **F-backup-stdout** (#194): nothing prints over the TUI's screen. The hex, image and media windows' Save lines go to stderr, which the TUI holds until it lets the terminal go; the library denies `clippy::print_stdout` outside its tests.
- **F-ssh-tty** (#195): ssh never asks over the TUI's screen. Once a TUI has held the terminal, every ssh start (the master, the remote switch, git's remote ssh and its stop session) runs in a session of its own with `BatchMode=yes`, and a refusal is a status-row line that says what to do.
- **ED-layout** (#196), X5's first cut: F4 edits in place. The list narrows into a column with Dir and Git tabs and the editor takes the preview's place; F2 saves through ED-save's guarded Save; every exit goes through the close prompt. A remote read is bounded by its stat and cancelled by Esc, and a special file is refused. The switch state's v4 carries where the editor stood, never its text.
- **F-restore-scroll** (#197): a run of choices scrolls inside its box on a short screen, and a choice the screen did not show is never acted on. An idle pass over a 20,000-entry restore went from about 1.17 s to about 19 ms (debug build).
- **ED-stream** (#198): F4 on a previewed remote text reads on the preview's stream, so it fetches only what the preview did not. The editor's Saves go over an `Origin` that connects at its first use and closes with the editor; a link retargeted after its preview is read and saved at what it names now.
- **F-write-stub** (#199): stand-ins are placed by a child (`testutil::write_stub`, through `install -m 755`), so the test process never holds a write descriptor on one. `testutil::run_fresh` and the busy retries are deleted, and a guard test fails on a stand-in written any other way. Found on the way and fixed: the TUI's tmux tests shared one tmux server a process and read each other's screens; each now has a server of its own.
- **ED-recover** (#200): F4 offers an earlier session's text journal back, Restore · Later · Discard, with the focus on Later. Restore rebuilds the buffer from the journal's own original and pieces and never applies them to a changed file. A host named `local` keeps journals of its own (`local@`). Its known limit is F-recover-deleted.
- **F-lost-line** (#201): `Part::Whole` is never cut. A lost line wraps over as many rows as it needs; where it cannot stand whole, Run is off and the box says why.
- **F-window-refusal** (#202): a refused reconnect says why, in the window too: the listing, a git read and a git write lead with the refusal's line (`remote::refused_line`). A refused reconnect stops a switch state's walk up its parents: 2 connects, one a panel, where it made 20.
- **ED-progress** (#203), X5's last unit: Save, Overwrite, Save copy, Reload, §9.4's re-read, Restore and Discard run on the editor's worker, with progress on the status row, and Esc stops them until they commit. A stopped Save leaves the file as it was and names anything it could not remove. **X5 is whole.**
- **F-wide-cut** (#204): in an ambiguous-wide terminal every kit dialog is laid out by the cells that terminal prints, and Run stays on only if the printer prints the lost line and every plan row whole. Its rest is F-wide-rest.
- **F-box-jump** (#205): a row waiting for reads never widens a dialog's box, so the box no longer narrows as the reads land (76, 74, then 72 cells for a 1 MiB Reword, each width a full layout of the message). That re-layout was `s4::f_git_drafted_idle_passes_copy_no_draft_at_the_host`'s timeout on Ubuntu CI.
- **F-tree-viewer-esc** (#206): a viewer over the tree takes its own keys. While a viewer or the editor is on its way over the tree, only Esc acts, and it stops that open. Its tests: 9 RED on its base, and 2 of the editor's regression guards, green there. Enter on a link row still closes the tree once its target resolves: reachable (a diff landing after F10, then Enter on a link row) and kept, since it carries out the owner's Enter.
- **F-timing-git** (#207): the git panel's tests wait on what they test (a stand-in's gate, a pid file's content, the run's own ending) under one 60 s hang guard. One product race is fixed: `GitRunner::start` attached a process to its handle only after the spawn, so Esc in that gap took a Pull's fetch for a write and stopped nothing. A git that ends by a signal names it.
- **F-timing-views** (#208): the viewers' tests wait on what they test. A hex or media window refused Restore whenever it had a journal of its own, even once its edits were undone; Restore now retires that spent journal first, and only while it holds nothing the window still needs.
- **F-timing-term** (#209): the tests that end a process wait on its end, not a clock, and every sopen `tests/cli.rs` starts gets the default signal handling back. 09's WV-A2 now checks no clock. Its Preview run failed its macOS gate on `f_tree_viewer_esc::enter_in_a_viewer_over_the_tree_never_lists_the_trees_row` (`browser/tests.rs:162`: the tree family, F-timing-tree below), so it has no prerelease of its own; #210's carries it.
- **#210**, one chain (`fix/git-kill`):
  - **F-restore-land**: a hex Restore that cannot put every byte back keeps its journal whole, save record included, and says how many bytes were not put in. A cut-off Save's record is ended only once every byte is in, and closing keeps it.
  - **F-timing-edit**: every file lock unlocks when it drops (`cache::Locked`, enforced by `clippy.toml`), so a forked child cannot keep a dropped journal's lock and hide that journal from the recovery scan.
  - **F-landed-note**: a reopen always says what a cut-off Save came to: a Save that landed with no edits after it says so, where the hex window said nothing. One kind-aware check, `journal::edits_hold_none`, tells a journal with no edit in every window, and Discard keeps a cut-off Save's record and drops the edits in all three windows.
  - **F-tree-status**: a result set while the tree is open (Esc's `cancelled…` for an opening it stopped, a copy that finished) shows on the tree's row over its hint; a tree key or click clears it only once a row has drawn it.
  - **F-menu-file**: a commit's, a stash's or a comparison's file row has a menu of its own (F10, a right click): File at this revision (Shift+F3's action, which legacy encoding cannot type, 10 T17), Version before and Diff against the working file, each only where its endpoint exists. Its review found F-git-submodule-file.
  - **F-wide-rest**: in an ambiguous-wide terminal panel and hand-off titles, the title row's place, the graph's labels, subjects and authors, the status rows and the git foot, typed fields and their caret, and every run a box line ended early are laid by the cells that terminal prints. Its rest, 49 sites outside `cells.rs` that cut by grid cells, is F-wide-sites, parked.
  - **F-timing-tree**: the tree family of F-timing (four sightings in a day, below) was a switch put-back race, not 05 §6.2's shared cap. `Step::TreeRows` waited only for a state carrying the tree's part, so a viewer or the editor went back before the tree had rows: under a viewer the window never became ready, under the editor the tree was put away with none. The put-back now waits for the rows or the tree's reason for none; 5 of 20 runs failed under load before, 0 of 20 after.
  - **F-git-kill**: nothing sent the SIGKILL. Rust's `Command` forks when it has a `pre_exec` (the runner's setsid), and in the child libSystem's fork handler trapped on libnotify's once-gate, held by the TUI clock's first `localtime_r` on another thread (`brk 0xb001`), so the kernel ended the child before its exec. `spawn::start` starts children with `posix_spawn` on macOS, no fork, in a session of its own when asked; the git runner, the stop session's ssh, the ssh master, the remote switch's ssh and the F-key watchdog use it, and Linux keeps its fork path. 0 of 50 starts, against 2 of 30 for the old binary beside it (9 of 50 under load before); the repro, 15 of 150 before, 0 of 150.
- **F-tree-pool**, closed as spec'd, with no PR: four held deep scans hold back the info lines because 05 §6.2 counts abandoned local calls for the whole process, at most 4, and at the cap starts no tree call and says why on the status row (`T-watchdog` pins it). A hung filesystem is what the cap is for.
- **F-timing, what is fixed** (moved from its row in loop.md, which keeps what is open):
  - **Fixed before this part:** `the_tree_and_a_git_pin_cross` (#161 roots its trees at its repository); `a_terminal_that_hung_up_is_an_error_at_once`, seen seven times from 2026-11-26 (#172: its pty descriptors are close-on-exec); a just-written stand-in's ETXTBSY in `s3::a_failing_read_leaves_the_plan_refused` (#176's busy retry, which #199 replaced with `write_stub`); macOS runners took 8 to 21 minutes for one suite, and #168's check was cancelled 4 times at 30 minutes (#169: 60).
  - **Reworked in `fix/timing-git`:** `s3::g_r5_a_waiting_hook…` (no hook pid within 10 s, 2026-11-25); `git::tests::runner::a_record_or_an_output_past_its_bound_is_stopped` (2026-11-25); `x4state::enters_while_rewords_dialog_comes_back_run_nothing` (4 keys sent while a read was on its way, 8 needed; #195's macOS Preview gate, 2026-11-28); `s3::g_a3_g_r3_esc_stops_a_pull_during_its_fetch_and_leaves_head` (its upload-pack left running, #197's Ubuntu check: the spawn race above); `s3::closing_the_window_waits_for_a_running_write` (no pid in its hook's file, 2026-11-29). `s4::f_git_drafted_idle_passes_copy_no_draft_at_the_host` (its 20 s, on #198's and #200's Ubuntu checks and once in a Mac gate) was F-box-jump's re-layout (#205).
  - **Reworked in `fix/timing-views`:** `gui::image::robustness_tests::malformed_headers_never_panic_the_header_read` (2.86 s against `CASE_LIMIT` 2 s; a case is now bounded by its thread's CPU time); `s5::d2_the_first_frame_and_the_screens_info_lines_arrive_in_time` (three times; now `d2_each_folder_is_listed_once_and_the_first_frame_waits_for_no_deep_scan`, which checks 05 §6.3's listings); `fnkeys::tests::r3_a_dead_watchdog_is_replaced_before_the_next_acquisition` (#139's macOS runner); `gui::image::stream_tests::continue_reads_the_file_and_the_window_becomes_the_image_window` (#146's Ubuntu CI, and #206's first Ubuntu Preview gate on 2026-11-29: `fx.win.ready()` after three idle passes, which the half now waits for); `gui::hex::tests::stream::questions::r1_nothing_to_write_is_not_due_for_ever` (#152's macOS gate); `gui::web::mac::tests::wv_a_the_context_menu_offers_no_download_and_no_new_window` (#153's macOS gate; its waits are 60 s); `gui::hex::tests::stream::a_refused_restore_keeps_its_row` (the Restore-after-undo race above, 2026-11-29).
  - **Reworked in `fix/timing-term`:** `switch_host::tests::tw2_ctrl_c_ends_hosts_input…` (past its 11.5 s, 2026-11-28) and `gui::term::remote::tests::tw2_ctrl_c_ends_hosts_input_and_the_terminal_comes_back_as_before` (10.19 s and 11.15 s against 10 s, 2026-11-28 and 11-29), whose elapsed bounds are gone; `tests/cli.rs`'s `code_takes_priority_over_zed_for_text` (it waited for its record file to exist, not for its content); the five `tests/cli.rs` Ctrl-C tests that failed together (the background gate, below).
  - **Reworked in `fix/timing-edit`:** `edit::file::tests::a_restore_failing_after_the_settle_keeps_its_lines` (0 recoveries, not 1: the dropped session's journal lock was still held by a forked child).
  - **Fixed in `fix/timing-tree`:** the `f_tree_viewer_esc` tests' four sightings (below), by F-timing-tree's put-back.
- **Sightings worth keeping:**
  - **The Actions outage**, 2026-11-29 from about 03:02 to 03:33Z: at 03:02:47Z, 15 minutes into `cargo test`, #200's merge's CI Ubuntu check and both of Preview's gate checks were cancelled at once with no failure; then CI's rerun and the Previews dispatched at 03:10 and 03:22Z failed at once with "This run likely failed because of a workflow file issue" and no jobs. The Preview dispatched at 03:31Z ran and tagged #200's prerelease.
  - **The background gate:** a gate started with `&` in a non-interactive shell inherits SIGINT ignored, and sopen keeps an inherited ignored signal ignored, so the sopen under a test never sees the test's Ctrl-C. The five `tests/cli.rs` failures in F-box-jump's gate were that, not load (loop.md's build facts).
  - **F-git-kill:** `git version ended without an exit status` once in three `SOPEN_CELLS` runs at load ~7 (2026-11-28); the same at a TUI's first start at load ~16, with five later starts fine (2026-11-29, about 00:30Z); and, with detection naming the signal, `git version · signal 9 · 0.0 s` in F-timing-git's run beside 54 busy processes, the unified log empty around it (2026-11-29, about 02:48Z): killed at its start, not by detection's 10 s bound; and a fourth at F-wide-rest's receipt (the real binary, `--tui --here`, a private tmux), where the git panel never opened, `git version ended by signal 9`, while `git version` took 6 ms in a shell (2026-11-29). Every one came at a TUI's or a receipt's start: F-git-kill's fork above.
  - **The tree family** (F-timing-tree): three `f_tree_viewer_esc` tests in F-menu-file's gate at load ~15.7, and `f1_in_a_viewer_over_the_tree_lists_the_viewers_keys` in its follow-up at ~22.6, both a 60 s wait for ready (`browser/tests.rs:162`), each passing alone; `the_status_row_of_a_viewer_over_the_tree_is_the_viewers` on #208's merge's Ubuntu Preview gate (run 46263848490, attempt 1, 20 s); `enter_in_a_viewer_over_the_tree_never_lists_the_trees_row` on #209's macOS Preview gate (run 46275124605).
  - **F-timing-web:** `gui::web::mac::tests::wv_a_the_view_follows_web` failed `its web process ended: not within 2 s` on #209's macOS CI (run 46268711500, 1386 s), 2026-11-29 about 14:30Z, and passed on its rerun; the WebKit tests' remaining 2 s waits are F-timing-web's row, parked.
- **Receipts** (on the Mac):
  - **X4-state2**, through a stand-in ssh: a two-line Hangul Reword crossed F12 and came back in `"v":3`; a Reword in front of the filters crossed, and the question named the filters' choices as dropped.
  - **F-ssh-tty**, with a stand-in ssh: a jump-host-shaped hop has no terminal, the rows stay whole, and the status row shows the remedy.
  - **ED-layout**, `sopen --tui` at 160×40: F4 on a Rust file, `// 한글 줄` typed, then F2 wrote `2f2f 20ed 959c eab8 8020 eca4 840a`; Esc gave back the list. The window's and the TUI's `SOPEN_CELLS` are identical for the Dir tab and the File menu.
  - **F-restore-scroll** at 80×25: a restore of 40 untracked files scrolled; 39 came back byte-identical.
  - **ED-stream**, a 6,291,456-byte text over ssh: the preview fetched 4,194,304 bytes, and F4 grew the same stream by 2,097,152.
  - **ED-recover**: F4, text typed, SIGKILL; the next F4 offered `836 B on disk`, Restore brought the line back and F2 saved it.
  - **F-lost-line**: at 40×14 Run was off and Enter deleted nothing; at 40×16 the lost line stood whole and Delete branch ran.
  - **F-window-refusal**: after a refused reconnect the status row says `ssh cannot ask here — open it with sopen in another shell first`, where it said only `cannot list …`.
  - **ED-progress**, a 50 MiB text: the Save's steps on the status row; Esc in the middle of the re-read left the file's SHA-256 unchanged and no staged copy.
  - **F-wide-cut**, a pty relay forcing an ambiguous-wide probe at 60×30: Delete branch's title, lost line and plan rows print whole.
  - **F-tree-viewer-esc**, a state with the tree and a viewer over it handed back through the real switch, at 120×40: Esc closes only the viewer, and the tree keeps its bar.
- **Reviews:** two engines a unit (GPT and Claude), then one fix-check; the orchestrator verified the last fixes at their lines. Found and fixed, among others:
  - a typed Reword dropped without a question when two dialogs shared a panel (X4-state2);
  - a jump host's ssh still asking, and a start begun while the terminal was free surviving the TUI taking it back (F-ssh-tty);
  - remote reads unbounded and not cancellable, and a focus report that let Ctrl+S save over the file (ED-layout);
  - a click acting on the previous pass's row (F-restore-scroll);
  - a lent stream that would save through a retargeted link to the old file (ED-stream);
  - a reconnect that judged a session dead from the folder's own stat (F-window-refusal);
  - a read that a stop had won still landing, and every stopped Save leaving its staged copy (ED-progress);
  - a viewer over a clean editor whose question HOST dropped, `viewer_stays` reading the editor alone, and 12's v4 text listing a Find field the state does not carry (ED-layout).
- **Merging:** branches that met in a file were merged into each other before their turn: F-git-ids into F-menu-own, F-menu-own into X4-state2, F-click-slop into F-dialog-wrap, F-dialog-wrap into F-git-own-two, F-ssh-tty into ED-layout, ED-stream into F-write-stub, F-write-stub into ED-recover, ED-recover into F-lost-line, F-lost-line into F-window-refusal, F-window-refusal into ED-progress, ED-progress into F-wide-cut, F-box-jump into F-tree-viewer-esc. Then F-tree-viewer-esc into F-timing-git, F-timing-views into F-timing-term (#209), and #210's chain: F-timing-term into F-restore-land, F-restore-land into F-timing-edit, F-landed-note on it; from there F-tree-status into F-menu-file, F-menu-file into F-wide-rest, F-wide-rest into F-timing-tree, F-timing-tree into F-git-kill, which merged main in before its turn.
- **Installed:** #197 to #208's and #210's prereleases on the Mac and the Linux host as each shipped (the drive's record); #187 to #196's installs are not recorded here.
- **Prereleases** (Preview keeps the last 15, so the oldest here are pruned; a pruned tag's name is from its run's log):
  - preview-2026-11-28-1143-b728a4d9ad38 (part 12's ledger);
  - preview-2026-11-28-1306-87f78b4c090c (F-git-ids);
  - preview-2026-11-28-1336-758a86466469 (F-menu-own);
  - preview-2026-11-28-1420-b92b97c91751 (X4-state2);
  - preview-2026-11-28-1508-e7a068e600a4 (F-click-slop);
  - preview-2026-11-28-1557-aed12efe0b8d (F-dialog-wrap);
  - preview-2026-11-28-1712-ddb2491b6737 (F-git-own-two);
  - preview-2026-11-28-1824-36a1058f9333 (F-backup-stdout);
  - preview-2026-11-28-1940-0dbb4d89a9cc (F-ssh-tty);
  - preview-2026-11-28-2120-24807eb67efb (ED-layout);
  - preview-2026-11-28-2235-11a51419655b (F-restore-scroll);
  - preview-2026-11-29-0011-55783a6627a0 (ED-stream);
  - preview-2026-11-29-0115-548791c5a889 (F-write-stub);
  - preview-2026-11-29-0331-e32f64106ffb (ED-recover, after the outage);
  - preview-2026-11-29-0435-4011af65508b (F-lost-line);
  - preview-2026-11-29-0540-b05fea9d682a (F-window-refusal);
  - preview-2026-11-29-0642-08ff2dcb09b4 (ED-progress);
  - preview-2026-11-29-0752-6b2ed7fca783 (F-wide-cut);
  - preview-2026-11-29-0901-5aee89ed7c25 (F-box-jump);
  - preview-2026-11-29-1004-9b33ecf14671 (F-tree-viewer-esc, its Preview run's second attempt);
  - preview-2026-11-29-1132-183add217f4c (F-timing-git);
  - preview-2026-11-29-1244-61a7e1a6a999 (F-timing-views, its Preview run's second attempt);
  - none for #209 (F-timing-term): its Preview run failed its macOS gate;
  - preview-2026-11-30-0230-feaf3a835bf2 (#210: F-restore-land, F-timing-edit, F-landed-note, F-tree-status, F-menu-file, F-wide-rest, F-timing-tree and F-git-kill, with #209's F-timing-term).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| F-git-ids | ✅ done 2026-11-28 | The git panel's ids are keyed by its panel; its controls take no Tab (#188 · 87f78b4c090c · preview-2026-11-28-1306-87f78b4c090c) | coder |
| F-menu-own | ✅ done 2026-11-28 | A box the panel opens in its pass stands over blank cells (#189 · 758a86466469 · preview-2026-11-28-1336-758a86466469) | coder |
| X4-state2 | ✅ done 2026-11-28 | 10 §17, §7.4: the switch state's v3 carries a history edit's own dialog; X4 is whole (#190 · b92b97c91751 · preview-2026-11-28-1420-b92b97c91751) | coder |
| F-click-slop | ✅ done 2026-11-28 | `interact_radius` 0: a click lands only on the control whose cells hold it (#191 · e7a068e600a4 · preview-2026-11-28-1508-e7a068e600a4) | coder |
| F-dialog-wrap | ✅ done 2026-11-28 | `wrap` walks a line once; kept rows are shared and laid out once a width (#192 · aed12efe0b8d · preview-2026-11-28-1557-aed12efe0b8d) | coder |
| F-git-own-two | ✅ done 2026-11-28 | A read or a question waits for the owner's dialog, never takes its place (#193 · ddb2491b6737 · preview-2026-11-28-1712-ddb2491b6737) | coder |
| F-backup-stdout | ✅ done 2026-11-28 | Nothing prints over the TUI's screen; the library denies `print_stdout` (#194 · 36a1058f9333 · preview-2026-11-28-1824-36a1058f9333) | coder |
| F-ssh-tty | ✅ done 2026-11-28 | ssh never asks over the TUI's screen: after a TUI has held the terminal, every ssh starts in a session of its own with BatchMode (#195 · 0dbb4d89a9cc · preview-2026-11-28-1940-0dbb4d89a9cc) | coder |
| ED-layout | ✅ done 2026-11-28 | 12 §16: F4 edits in place, the switch state's v4; X5's first cut (#196 · 24807eb67efb · preview-2026-11-28-2120-24807eb67efb) | coder |
| F-restore-scroll | ✅ done 2026-11-28 | A restore's entries scroll on a short screen (#197 · 11a51419655b · preview-2026-11-28-2235-11a51419655b) | coder |
| ED-stream | ✅ done 2026-11-29 | 12 §16: F4 reads a remote file on the preview's stream, ES-6 (#198 · 55783a6627a0 · preview-2026-11-29-0011-55783a6627a0) | coder |
| F-write-stub | ✅ done 2026-11-29 | Stand-ins are placed by a child (`testutil::write_stub`), `run_fresh` deleted; a tmux server for each tmux test call (#199 · 548791c5a889 · preview-2026-11-29-0115-548791c5a889) | coder |
| ED-recover | ✅ done 2026-11-29 | 12 §16: F4 offers a crash's journal back, Restore · Later · Discard (#200 · e32f64106ffb · preview-2026-11-29-0331-e32f64106ffb) | coder |
| F-lost-line | ✅ done 2026-11-29 | Run is never on while what is lost is cut (`Part::Whole`) (#201 · 4011af65508b · preview-2026-11-29-0435-4011af65508b) | coder |
| F-window-refusal | ✅ done 2026-11-29 | A refused reconnect says why, in the window too (#202 · b05fea9d682a · preview-2026-11-29-0540-b05fea9d682a) | coder |
| ED-progress | ✅ done 2026-11-29 | 12 §16: Save, Reload, Restore and Discard on a worker that Esc stops; with it X5 is whole (#203 · 08ff2dcb09b4 · preview-2026-11-29-0642-08ff2dcb09b4) | coder |
| F-wide-cut | ✅ done 2026-11-29 | An ambiguous-wide terminal prints every dialog row whole, or Run is off (#204 · 6b2ed7fca783 · preview-2026-11-29-0752-6b2ed7fca783) | coder |
| F-box-jump | ✅ done 2026-11-29 | A dialog's box keeps its width while its reads land (#205 · 5aee89ed7c25 · preview-2026-11-29-0901-5aee89ed7c25) | coder |
| F-tree-viewer-esc | ✅ done 2026-11-29 | A viewer over the tree takes its own keys (#206 · 9b33ecf14671 · preview-2026-11-29-1004-9b33ecf14671) | coder |
| F-tree-pool | ⚫ closed 2026-11-29 | Closed as spec'd (05 §6.2): held deep scans that hold back the info lines are the watchdog's cap of 4 abandoned calls, said on the status row; no PR | orchestrator |
| F-timing-git | ✅ done 2026-11-29 | F-timing's git half: the git panel's tests wait on what they test; `GitRunner::start`'s spawn-to-attach race fixed (#207 · 183add217f4c · preview-2026-11-29-1132-183add217f4c) | coder |
| F-timing-views | ✅ done 2026-11-29 | F-timing's views half; the hex and media Restore-after-undo race fixed (#208 · 61a7e1a6a999 · preview-2026-11-29-1244-61a7e1a6a999) | coder |
| F-timing-term | ✅ done 2026-11-29 | F-timing's term and CLI half: process-ending tests wait on the end; spawned sopen gets the default signals back (#209 · fe12b2cbe2c4 · no prerelease of its own; #210's carries it) | coder |
| F-restore-land | ✅ done 2026-11-30 | A hex Restore that cannot put every byte back keeps its journal whole (#210 · feaf3a835bf2 · preview-2026-11-30-0230-feaf3a835bf2) | coder |
| F-timing-edit | ✅ done 2026-11-30 | F-timing's editor half: every file lock unlocks on drop (`cache::Locked`, `clippy.toml`) (#210 · feaf3a835bf2 · preview-2026-11-30-0230-feaf3a835bf2) | coder |
| F-landed-note | ✅ done 2026-11-30 | A reopen always says what a cut-off Save came to, truly: one kind-aware "holds no edit" check (`journal::edits_hold_none`) in every window; Discard keeps the record and drops the edits in all three windows (#210 · feaf3a835bf2 · preview-2026-11-30-0230-feaf3a835bf2) | coder |
| F-tui-row3 | ✅ done TBD | Not sopen's: `capture-pane -p -e` trims a coloured space in the last column; AGENTS.md's `sopen --tui` receipt recipe now says `capture-pane -p -e -N` (the PR this ledger rides in, X6-regions': #TBD · TBD · TBD) | orchestrator |
| F-tree-status | ✅ done 2026-11-30 | A result set while the tree is open shows on the tree's row (#210 · feaf3a835bf2 · preview-2026-11-30-0230-feaf3a835bf2) | coder |
| F-menu-file | ✅ done 2026-11-30 | A file row's own menu: File at this revision, Version before, Diff against the working file (#210 · feaf3a835bf2 · preview-2026-11-30-0230-feaf3a835bf2) | coder |
| F-wide-rest | ✅ done 2026-11-30 | An ambiguous-wide terminal prints titles, rows and fields whole; its rest is F-wide-sites (#210 · feaf3a835bf2 · preview-2026-11-30-0230-feaf3a835bf2) | coder |
| F-timing-tree | ✅ done 2026-11-30 | F-timing's tree family: a state's viewer waits for the tree it covers (#210 · feaf3a835bf2 · preview-2026-11-30-0230-feaf3a835bf2) | coder |
| F-git-kill | ✅ done 2026-11-30 | Children start with `posix_spawn` on macOS, never by forking sopen (`spawn::start`) (#210 · feaf3a835bf2 · preview-2026-11-30-0230-feaf3a835bf2) | coder |

## R1 (part 14) — X6's regions and Hangul in the window, 2026-11-30

Three PRs merged one at a time, each with its own prerelease: X6's first cut, and the window's Hangul input, which the owner reported broken the same morning ("지금 sopen 안 에디터에서 한글 입력이 되지 않음"). #212's first macOS CI run failed on a media test it does not touch (F-timing's row); the rerun passed.

- **X6-regions** (#211): `cells::Kind` and `cells::Region` say which cells hold a picture, a video or a page. The window lays each region in painting order and makes its rect a click target; the terminal stands a row in for a page (`the page is drawn in the window — F12`) and a hand-off box for a picture or a video, until X7 draws them. It carries part 13 of this ledger: F-tui-row3's PR is #211 · c301c59d7199 · preview-2026-11-30-0459-c301c59d7199.
- **F-ime-window** (#212): the editor's key holder is focusable (`Sense::focusable_noninteractive()`), so egui keeps its focus from pass to pass. Before, the holder lost focus at every pass and asked for it again, `request_focus` interrupted the composition, egui-winit turned the input method off and on, and winit dropped the commit of each finished syllable. A platform model of egui-winit's and winit's rules drives the tests.
- **F-ime-rest** (this ledger's PR): while the holder has the keys, a click elsewhere does not take its focus (`SurrenderFocusOn::Never` for its pass, as egui's own completion popup does), so the composition survives a click in the text. The text shows no composition, and reads none of the pass's input-method events, while a host field over the editor (Save As, an ops field, a git dialog's field, F12's question) has the keys; a click that closes such a dialog moves the keys as on main (to the text for an ops dialog, to the Git tab for a git dialog). The list's and the editor's key holders leave the focus to git Find while its field has it (`GitView::find_has_keys`). The platform model moved to `testkit::ime`; the list's, the git panel's and the binary dialog's fields take Hangul through it. Enter right after a syllable is winit's (F-ime-enter).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| X6-regions | ✅ done 2026-11-30 | 10 §17: cells name their picture, video and page regions; the window lays and hit-tests them, the terminal stands rows in (#211 · c301c59d7199 · preview-2026-11-30-0459-c301c59d7199) | coder |
| F-ime-window | ✅ done 2026-11-30 | Hangul typed in the window's editor lands: the key holder keeps egui's focus (#212 · fe006606a87f · preview-2026-11-30-0644-fe006606a87f) | coder |
| F-ime-rest | ✅ done 2026-11-30 | Hangul survives a click in the text, takes git Find, and shows once with any host field over the editor (Save As, an ops field, a git dialog's field, F12's question); driven through the platform model, the real window is the owner's check (the PR this ledger rides in) | coder |
| F-ime-list | ⚫ closed 2026-11-30 | The list's and the git rows' first letter comes as Latin under the Korean source: no pass turns the input method on while they hold the keys (egui-winit `lib.rs:1258-1273`, winit `view.rs:466`). Kept so: there a letter is a command (a jump, Find by a letter), as in a menu (12 E10); Find's own field takes Hangul. No PR | orchestrator |

## R1 (part 15) — the font, 2026-11-30

One PR, the owner's report after #212: "한글 입력은 잘되는데 디폴트 한글 폰트 하단이 좀 짤림 … 디폴트 폰트를 젯브레인폰트로 써줘" (Hangul's foot is cut a little; make JetBrains Mono the default font). It carries part 14 of this ledger: F-ime-rest's PR is #213 · b13d2aafcdc1 · preview-2026-11-30-0935-b13d2aafcdc1.

- **F-font** (this ledger's PR): the cause, read from the laptop's 1× screenshot and re-measured on its face (Noto Sans Mono CJK KR): egui centres a fallback face's line in the row, and Noto CJK's 1.448 em line put the baseline so low that 구's stem and ㅇ's round ran a pixel line into the next row, whose background the cell painter draws over it. JetBrains Mono NL is now the first face at 40/3 points (its advance a cell's 8), with its line set to the cell's 16 in memory (the shipped file is upstream's); the VGA font stays second for the CP437 glyphs it lacks and draws every frame, so box lines still join row to row. A window pins the Hangul face the system gives the cells' family, lifted by whole points until its ink keeps a point clear of the row's foot at 1× and 2×, and a wide glyph is centred in its cells. Before and after were drawn from egui's meshes at 1× on the laptop's own font file: line 7's 구 reached the row's last pixel line before, and stops a line short after.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| F-font | ✅ done 2026-11-30 | JetBrains Mono NL is the default font in the 8×16 cell; the VGA font draws frames and the CP437 glyphs it lacks; Hangul's foot stays in its row on Noto CJK, WenQuanYi Zen Hei and Apple SD Gothic Neo at 1× and 2×, centred in its two cells; fonts' notices ship in THIRD-PARTY-NOTICES (the PR this ledger rides in) | coder |

## R1 (part 16) — the editor's selection, 2026-12-01

One PR, the first of the editor units in the order a review of the editor the owner asked for set on 2026-11-30 ("일반적인 코드 에디터로 사용할수 있는지"). It carries part 15 of this ledger: F-font's PR is #214 · 068414dd75d1 · preview-2026-11-30-1313-068414dd75d1. After that deploy, the laptop came back online, took the same preview, and ran `gui::fonts` headless under `SOPEN_REQUIRE_CJK=1`: 11 passed on its own Noto Sans Mono CJK KR.

- **ED-sel** (this ledger's PR): 12 E41 and E42. The editor's one block becomes a range of a kind:
  - A selection (Shift with a motion, a drag, Ctrl/⌘+A, a Find match) is replaced by typing, paste, Enter or Hangul, and deleted by Del or Backspace. A plain motion, a click or Esc ends it.
  - A marked block (Ctrl+K B, K, L, T) stays through all of those.
  - Tab on a range that holds a line break, or on a selection of a whole line, indents the lines and keeps the range.
  - Undo, Redo and F12 (switch state v5) keep the range with its kind, a marked block's markers in the order they were set.
  - Before, Backspace after a plain move deleted an old block off screen, typing went in beside a selection, and Esc with a selection left the editor.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| ED-sel | ✅ done 2026-12-01 | 12 E41 + E42: a selection and a marked block, one slot of a kind; Tab indents a multi-line or whole-line range; Esc ends a selection first; F12 carries the range and its kind (switch state v5) (the PR this ledger rides in) | coder |

## R1 (part 17) — the editor from the command line, 2026-12-01

One PR, the second of the editor units in the order a review of the editor the owner asked for set on 2026-11-30 ("일반적인 코드 에디터로 사용할수 있는지"). It carries part 16 of this ledger: ED-sel's PR is #215 · 9120699561cd · preview-2026-11-30-1649-9120699561cd, installed on both hosts. On the installed build, Shift+↓ twice and `X` gave `1 Xthree`, and Esc with a selection stayed in the editor.

- **ED-route** (this ledger's PR): 12 §11, E29, E33, ER-1.
  - `sopen <text>` with input and output both a terminal opens xtools on the file's folder with the editor open on it, and xtools ends with that editor, exit 0, after its prompt. It is a window where there is a display, and this terminal where there is none. Above 256 MiB the viewer opens instead, with a line.
  - `sopen --tui <text>` opens the editor too.
  - Any other run keeps the route to VS Code / Zed.
  - So `EDITOR=sopen` works. A real `git commit` made its commit after the editor closed, both through the window (`GIT_EDITOR='sopen --here'` on the Mac, the keys played by `SOPEN_KEYS`) and through the TUI (`GIT_EDITOR='sopen --tui --here'`, typed in tmux).
  - Found on the way and fixed:
    - Esc in a window that F12 opened from `--tui` closed only that window;
    - the journal's change key missed a run's second Backspace;
    - an `edit=` start lost its repository;
    - `kept` showed before the latest edit was kept;
    - a folder that cannot be listed left the editor unopened.
  - **No self-invocation:** a terminal editor that is sopen itself is refused. It is caught by its name, and by a marker that sopen sets in the editor it runs: the same editor on the same file, or four such editors deep. Before, `EDITOR=sopen` with no terminal and no VS Code or Zed ran sopen with no end.
- **ED-new** stays open: E47 cut to a local path that does not exist. An empty buffer opens; its first Save creates the file exclusively; a file that appeared meanwhile goes to E22's conflict. It is a planned row in 12 §16, next in ED-units.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| ED-route | ✅ done 2026-12-01 | 12 §11, E29, E33, ER-1: a text typed in a terminal opens xtools's editor and ends with it (the window with a display, the TUI without), `--tui <text>` the same, above 256 MiB the viewer; any other run keeps VS Code / Zed; a terminal editor that is sopen is refused (its name, and `SOPEN_IN_TERMINAL_EDITOR`: the same editor on the same file, or four deep); `edit=` keeps its repository and opens on the path when the folder cannot be listed; `keeping…` until the latest edit is kept (the PR this ledger rides in) | coder |

## R1 (part 18) — the WebKit tests wait on what they test, 2026-12-01

One PR, a test-only F row made a unit by the owner's rule of 2026-11-30 (a flake becomes a unit when it blocks a second ship). It carries part 17 of this ledger: ED-route's PR is #216 · bbef0d73839c · preview-2026-11-30-2146-bbef0d73839c, installed on both hosts. On the installed build, `sopen --tui --here notes.txt` opened the editor at once and Esc ended it, exit 0; `GIT_EDITOR='sopen --tui --here' git commit -e -m …` made its commit after Esc.

- **F-timing-web** (this ledger's PR): the macOS WebKit scenarios (`web/mac/tests.rs`, WV-A) wait at `PATIENCE` (60 s, under the 90 s watchdog, asserted at compile time) for what WebKit must do by itself — a page's load and title, a request reaching the server, a context menu, a snapshot, a view's release and its web process's end — where they waited 2, 5 or 10 s. A hang in one wait still fails there, by name. For WV-A, 09 WV-L1's 2 s is the time a machine at rest takes, printed, not a bound; WV-B (`web/gtk/tests.rs`) still bounds it at 2 s.
  - **Sightings:** `wv_a_the_view_follows_web` failed `its web process ended: not within 2 s` on #209's macOS CI (2026-11-29) and on #216's (2026-11-30, `tests.rs:1512`, 4218 passed, 1 failed); #209's passed on its rerun and #216's on its next push, which touched no web code.
  - **The stall, pinned:** `wv_a_a_web_process_held_up_at_the_close_still_ends` stops a view's web process (SIGSTOP) for 3 s at its close, as a loaded machine can hold it, and continues it (SIGCONT; at once on a panic first; a failed thread start continues it before failing). The process must still be there when it is continued, and the teardown's waits pass. With the process wait put back to 2 s it fails `its web process ended: not within 2 s` — CI's line; at `PATIENCE` it passes.
  - The rules scenario waits for the row's count of three blocked before its one second for anything more to show; the scripts scenario waits for the title it expects before its half second for a script that would retitle the page.
  - **Not changed**, none of it seen failing: a test server's 5 s read timeout per connection, and `a_stuck_child_ends`' 5 s over its 500 ms kill deadline (F-timing's row keeps them).
- **Seen on the way:** ED-route's full Linux run failed `tree::tests::ts4::a_cells_run_whose_tree_never_settles_ends_at_its_watchdog` once ("it stalled on the scan"); alone it passed 5/5 on that tree and 5/5 on main. F-timing's row records it.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| F-timing-web | ✅ done 2026-12-01 | The macOS WebKit scenarios (WV-A) wait at `PATIENCE` for what WebKit must do by itself (they waited 2, 5, 10 s); there WV-L1's 2 s is printed, not a bound (WV-B keeps it). Two sightings (#209's and #216's macOS CI, `its web process ended: not within 2 s`). A SIGSTOP'd web process at the close pins it: RED at 2 s with CI's line, GREEN at `PATIENCE`; the module 5/5 (21 tests) with `SOPEN_REQUIRE_WEBKIT=1`. Its PR is the one this ledger rides in | coder |

## R1 (part 19) — a new file from the command line, 2026-12-01

One PR, the third of the editor units in the order a review of the editor the owner asked for set on 2026-11-30 ("일반적인 코드 에디터로 사용할수 있는지"). It carries part 18 of this ledger: F-timing-web's PR is #217 · da21a4993d05 · preview-2026-11-30-2349-da21a4993d05, installed on both hosts (`sopen 0.1.0 (preview da21a4993d05)`); its macOS and Ubuntu CI passed on the first run.

- **ED-new** (this ledger's PR): E47 cut to a local path that does not exist (12 §11, §16).
  - `sopen <path>` (and `--tui`) where nothing is at the path — not even a link — its folder is one, the name is text by its extension or sniff, and xtools would edit an empty file of that name, opens xtools's editor on an empty buffer with `<name> is new — created at its first Save`. Any other path that names nothing is the error it was, word for word: a pipe or hook run, `--app` / `--hex`, a missing folder, a trailing `/`, a dangling link, a non-text name, a state naming its own `open=` / `edit=`, a `host:path` over SFTP, a local path forwarded to a target.
  - The buffer has a new file's session, so typing is journaled from the first edit and a killed run's text comes back at the next start.
  - Its first Save stages the copy and moves it into place with the no-replace rename (`RENAME_EXCL` / `RENAME_NOREPLACE`, else a hard link): mode 0666 minus the umask, no backup. A file that appeared meanwhile is E22's conflict (`<name> appeared on disk since the editor opened: nothing was written over it`), never written over; Overwrite backs that file up first. Esc untyped leaves no file and no journal, exit 0.
  - While the file is not there, §9.4's look says nothing; any file that appears — an empty one dated the epoch too — is said, or read when the buffer is clean. The switch to another machine waits for the first Save.
  - Review round 1 (two engines): an empty epoch-dated file was taken as still absent; two spec sentences missed a `HOST:path` forwarded to HOST itself (HOST's own new file); a state naming its own entry had begun to open the folder. Fixed, each pinned; a test now proves typing is kept by the ordinary frames alone.
  - Measured: 549 product lines added (121 comments), 487 net; 942 of tests.
- **Carried:** F-timing's WV-B remainder now names `web/gtk/tests.rs:504` and `:1199, :1208` (review note of #217).
- **Seen on the way:** ED-new's full Linux run failed `s7::el2_the_git_panels_keys_wait_for_the_read` once ("one read, still on its way"; alone 5/5 on that tree) and `media::save_tests::discard_keeps_a_cut_off_saves_record_without_its_edits` once (its second sighting); F-timing's row records both.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| ED-new | ✅ done 2026-12-01 | E47 cut to a local path: `sopen new.txt` opens xtools's editor on an empty buffer with a new file's session (journal from the first edit); the first Save creates the file with the no-replace rename, a file that appeared meanwhile is E22's conflict, never written over; Esc untyped leaves nothing, exit 0; every other missing path is the error it was. Its PR is the one this ledger rides in | coder |

## R1 (part 20) — pictures in kitty, 2026-12-01

One PR, put first by the owner's correction of 2026-12-01 ("kitty 터미널에서 왜 이미지 표시안됨? tui 모드에서 그래픽 모드 지원해달라고 했잖아"): message 23's terminal pictures had never been built — the TUI drew every Picture region as a hand-off box and no screen declared one. It carries part 19 of this ledger: ED-new's PR is #219 · 17c7da656b0b · preview-2026-12-01-0317-17c7da656b0b, installed on both hosts; on the installed build `sopen --tui --here notes.txt` opened the editor with `notes.txt is new — created at its first Save`, and typing, Save and Esc gave exit 0 and the file. Between them the owner's message 29 was answered by specs only: #220 · 2192c3580859 (13, 14, 15, 12 §4.1, the drive order).

- **TP-kitty** (this ledger's PR): a cut of 10 §17's X6-preview, X6-image, X7-pick and X7-draw.
  - The start's one round trip asks kitty's graphics query and the cell size in pixels; `SOPEN_PICTURES` / `pictures` (kitty or none) overrides; F1's help names what is in force.
  - A Picture region carries its pixels; in the terminal the image window declares one for an image's preview (inside its frame in cells) and for its view 1 (status row and `crop and pixelize: F12 in the window` in cells).
  - kitty's protocol in-band (works over ssh): sent once per picture and size — a picture smaller than its region magnified by its whole factor with nearest neighbour, as the window magnifies it, on a canvas of the region's shape with even margins (centred to a screen pixel) — zlib, `q=2` on every chunk; placed when new or moved; taken off under a dialog or the help and put back without a re-send; freed when gone; deleted before a whole reprint and before the terminal is restored. Any other terminal keeps the hand-off box and gets no image transmission after the start's query (unless `SOPEN_PICTURES=kitty` says otherwise).
  - Receipts in kitty 0.51.1 on this Mac: kitty answered the query OK and the cell size; `--dump-commands` parsed every command; placements at the preview's and the view's cells; the transmitted payloads decode to the right picture; exit deletes before the main screen comes back. Not taken: a screenshot of kitty's own screen (this session cannot record the screen).
  - Review round 1 (two engines): a preview side of 4 cells or less panicked (`clamp(1, 0)`) — fixed and pinned at five tiny grids; a file read again with other pixels could reuse the old image; the cell size now follows the window size on resize; `q=2` on every chunk. Round 2: sending a small picture at its own size off-centred it by up to half a source pixel magnified and let kitty smooth it — now the whole-factor nearest canvas above; the view's transmit is 205 KB (223 KB before round 1).
- **Seen on the way:** `tree::tests::ts4::a_cells_run_whose_tree_never_settles_ends_at_its_watchdog` again in the full Linux run (its second sighting; alone 5/5); `web::mac::tests::wv_a_ats_and_plain_http` once on macOS (`NSURLErrorDomain -1005`; alone 5/5). F-timing's row records both.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| TP-kitty | ✅ done 2026-12-01 | Pictures in kitty in the TUI: the graphics query and cell size at start (`SOPEN_PICTURES` / `pictures` override), an image's preview and its view 1 as Picture regions drawn in-band with kitty's protocol, sent once, placed when moved, off under cells, deleted on leaving; the hand-off box elsewhere. iTerm2, sixel, half blocks and video are X7-draw's and X7-video's rest. Its PR is the one this ledger rides in | coder |

## R1 (part 21) — pictures in every terminal, full screen and zoom, two flakes fixed, 2026-12-01 to 12-02

Brought in by the origin workstream's SS-docs PR (`../origin/loop.done.md` R1 part 2): the drive went on to SS-units, whose PRs wrote no part here. It carries part 20 of this ledger: TP-kitty's PR is #221 · 16bb4ef82fae · preview-2026-12-01-0704-16bb4ef82fae, and its re-read test's fix (it waits for the folder's listing before its first key, and for the new file's pixels) #222 · e7fdd3b6d33b · preview-2026-12-01-0919-e7fdd3b6d33b. #223 · 26646c3 (2026-12-02) carried specs only: 16, the research for VW-orient and the player, and this ledger's drive order.

- **X7-draw2** (#224 · fcd4ad5, 2026-12-01; published in preview-2026-12-01-1656-55ea3157f1e5, #226's merge): an image's preview side and its view 1 drawn in every terminal — iTerm2's inline images, sixel, and half blocks as the floor (tmux, a terminal that answers none of the queries) — the rest of X7-pick (the screen aside) and of X7-draw (kitty by temp file aside); `SOPEN_PICTURES` / `pictures` take `kitty`, `iterm2`, `sixel`, `blocks` or `none`. Review round 1: an answer counts only when valid, each field at its place; README and docs/tui.md say the pick as the code does; printed cells remove a sixel picture, measured on XTerm 390. 10 §17's X7-draw2 row is its record.
- **F-media-discard** (#225 · 2862537, 2026-12-02; published in the same preview): Discard while a journal write was in progress handed the edits' removal to a thread nobody waited for, so sopen could exit first and the next open offered back discarded edits. The media and image windows keep that thread's handle and every opener waits for it, as for a Save left running; the window still goes at once. Reproduced with a delayed journal write; the flaky `discard_keeps_a_cut_off_saves_record_without_its_edits` waits as the opener does. Its sightings, moved from F-timing's row: "Local put_back=true: the edits stayed" (`save_tests.rs:2031`) on #212's macOS CI (2026-11-30; #212 touches no media code, rerun green), in ED-new's full Linux run (2026-12-01; no media code either), and in the v0.1.0 release's Ubuntu gate (2026-12-01, the row's "fourth time"; rerun green).
- **F-ts4** (#226 · 55ea315 · preview-2026-12-01-1656-55ea3157f1e5, 2026-12-02): `a_cells_run_whose_tree_never_settles_ends_at_its_watchdog` gave its 1.5 s watchdog the listing, F10, the connect and the tree's build as well as the scan, so a loaded run could end before the scan began. It now drives the browser until the tree is scanning, then starts the watchdog. RED by holding the home read or the connect 2 s; 20/20 under 18× `yes`. Its sightings, moved from F-timing's row: "it stalled on the scan" (`tree/tests.rs:2256`) in ED-route's full Linux run (2026-11-30; alone 5/5 on that tree and on main), TP-kitty's (2026-12-01, alone 5/5) and X7-draw2's (2026-12-01, alone 5/5) — three ships held up, so it became its own unit with a ship-blocker exemption.
- **VW-zoom** (#227 · 65ef6f4 · preview-2026-12-01-2114-65ef6f4ebe88, 2026-12-02): scope item 10 (messages 33, 35, 39). `F` full screen in the image and video windows and the browser's view, through one function that takes a display (macOS simple full screen, Linux borderless); contain by default, `0` contain ↔ fill, drag and wheel/pinch zoom and pan, `+` / `-`, `A` 100 %; video zoom and pan through the image's map, video loops by default (`Shift+L`); ← / → go to the folder's previous / next image; `SOPEN_FULLSCREEN_LOG` the receipt hook of the real call. Review rounds 1 and 2; then the vz tests wait for full screen and the crop before their next key (#227's macOS check had sent Esc to a viewer not yet full screen). 08 written by the PR.
- **Seen on the way:** the flake sightings of 2026-12-01 to 12-03 (x4state's quick edit, m1's double click, raise, cp949, a git runner bound, s7's el2 again, s8's es3 on #231's Preview, the WebKit held-up close a third time); F-timing's row records them.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| X7-draw2 | ✅ done 2026-12-01 | Pictures in every terminal in the TUI: iTerm2 inline images, sixel, half blocks beside kitty; the rest of X7-pick (but the screen) and X7-draw (but kitty by temp file); every value of `SOPEN_PICTURES`. #224 | coder |
| F-media-discard | ✅ done 2026-12-02 | sopen waits for a discarded journal's end before it exits (media and image windows); the race behind four sightings of the discard test. #225 | coder |
| F-ts4 | ✅ done 2026-12-02 | The tree's stalled-scan watchdog test starts its clock at the scan; three ships it had blocked. #226 | coder |
| VW-zoom | ✅ done 2026-12-02 | Scope item 10: `F` full screen, contain / fill, zoom and pan for images and video, ← / → through a folder's images, video loop; 08 written. #227 | coder |

## R1 (part 22) — view keys in order, a turn for images and videos, 2026-12-03 to 12-06

The drive went on from SS-units (`../origin/loop.done.md` R1 part 2) to VW-orient. Two PRs merged
on the way wrote no part here; this part carries them.

- **F-view-key-order** (#233 · e84d149 · preview-2026-12-04-0453-e84d1490a760, 2026-12-04): a view
  chosen with a key (`2` hex, `1` text, …) while the keyboard was still the viewer's landed before
  the viewer's own pass, so the same input's later keys reached the new view. `ViewKeys::take_ordered`
  now holds the choice and `views_after` carries it out after the viewer's pass; F8's list, the help
  and a question keep the keyboard and drop it. Found as the flake `vz1`, which was this product bug.
- **VW-orient, image half** (#234 · ec75fd9 · preview-2026-12-04-1006-ec75fd937954, 2026-12-04):
  scope item 11 for images. `R` / `L` turn a quarter as an edit (Undo, the journal's `turn N`,
  Restore). Save: JPEG and TIFF write the orientation tag only — patched, inserted, or an IFD0 added —
  with an MPF file's entries mended, bounded to its APP2, and every picture read back, else refused;
  PNG, WebP, GIF and BMP turn the pixels. A file turned back to its own angle is clean; a Save whose
  outcome is unknown keeps it unclean.
- **VW-orient, video half** (#235, 2026-12-06; its merge and preview are recorded by the next part): `R` / `L` in the media window, the turn a
  media edit (Undo, the journal's `turn q`, Restore, the close prompt, the status row's angle), shown
  through `-display_rotation` on every ffmpeg run. Save: MP4/MOV/M4V patch the video track's `tkhd`
  matrix in a copy checked against the file as opened (36 bytes, packets identical, local and
  remote); MKV/WebM a stream copy with Matroska's roll, refused naming what a copy would drop;
  AVI/TS and a turn with other edits re-encode with a note. Every video Save reads its file back
  before it is sent and after it lands. A mirrored video refuses the turn. Export crops in the
  turned frame; a drawn rectangle turns with the picture.
  - Receipts (real binary, read back with ffprobe and ffmpeg): MP4 and MOV change 5 bytes, all inside the matrix, rotation −90, packets identical; a file already at 90° turned with `L` reads −180; MKV and WebM carry a roll of −90 with the same streams, chapters and attachment; AVI is re-encoded with its note; the same results on a Linux host over ssh; a 1 GB MP4 in 4.0 s locally; Chromium, Chrome and WebKit show MP4 and MOV turned, and Chromium and Chrome also apply the Matroska roll.
  - Review round 1 (two engines, five reviews): the drawn rectangle was cleared by a turn, and a Save
    from the close prompt that made a note brought the prompt back with the crop-only text — both
    fixed with tests; one finding (the read-back refusing a cropped Save) was refuted: Save's render
    never crops (`media.rs` `edit_spec(…, None)` at each Save call).
  - CI (Ubuntu 26.04, ffmpeg 8.0.1) refused the MKV roll test's Save: ffmpeg 8 shifts a stream copy of a
    file that starts before 0 (AAC priming, −21 ms) to start at 0, chapters too, so the loss check named both
    chapters; ffmpeg 9 does not shift. `-copyts` keeps every packet's pts, dts, size and data the source's on
    both (checked in an `ubuntu:26.04` container); the roll tests now compare every packet.
- **Seen on the way:** x2host's `a_running_git_action_would_be_lost` and x4state's two `enters_while_…_comes_back_run_nothing` under a loaded Mac gate (2026-12-04, x4state's second sighting; alone 5/5); `cut::edit_tests::every_audio_track_is_kept_each_at_its_rate` (a CodecDelay of 528116928224306 samples, `edit_tests.rs:84`; not confirmed: its byte scan for `0x56 0xAA` can match a random Matroska UID — a test bug, F-codecdelay-scan); media's `a_lost_reply_keeps_the_link_and_the_next_save_finds_it_landed` once in a full Linux run (`save_tests.rs:449`, alone 5/5); s5's `d8_esc_during_a_deep_scan_closes_at_once_and_lists_nothing_more` 1.083 s past its wall-clock bound (alone 0.61 s). F-timing's row records them.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| F-view-key-order | ✅ done 2026-12-04 | A view chosen with a key lands after the viewer's own pass; F8's list, the help and a question drop it. #233 | coder |
| VW-orient | ✅ done 2026-12-06 | Scope item 11: `R` / `L` turn a quarter in the image and media windows, as an edit; Save by the tag (JPEG, TIFF), the pixels (PNG, WebP, GIF, BMP), the `tkhd` matrix (MP4, MOV), Matroska's roll (MKV, WebM), else a re-encode with a note; read back after every Save. #234, #235 | coder |

## R1 (part 23) — the screen, a video in the terminal, the player spec, 2026-12-06

- **X7-screen** (#236, preview 11204097eb2c on both hosts): the screen in force — `SOPEN_SCREEN`, else
  the config's `screen`, else remote where `SSH_CONNECTION` or `SSH_TTY` is set, else local — read once
  at start and named in F1's help in the terminal (`screen: remote (SSH_CONNECTION)`). Nothing is said at
  start: review round 1 (two engines) rejected a start line through the backend's said line, which
  covers the whole status row and outranks the modal line; a video's own status row says it (X7-video).
  - Receipt (the installed build, `SOPEN_STATE=help=1` + `SOPEN_CELLS`): macOS `screen: local (no
    SSH_CONNECTION, SSH_TTY)`; the Linux laptop over ssh `screen: remote (SSH_CONNECTION)`; both
    `(SOPEN_SCREEN)` when set.
- **X7-video** (#237, preview 150f85b368f8 on both hosts): a video's view in a terminal in cells —
  frame `Video Edit`, the frame a `Video` region, transport, `crop and cut: F12 in the window`, the status
  row; every protocol at the frame's rate (kitty places before it frees, iTerm2/sixel draw over);
  decode at the region's pixels; a local screen plays; a remote one shows the first frame, Space says
  `F12 plays it in the window`, no audio opened; the switch to and from the window re-decodes at once
  with the sound going on (`Player::restart_video`). 10 §8 and §17 as built.
  - Review: gpt6 APPROVE; opus REJECT round 0 (the window kept the terminal's small decode for 300 ms
    and restarted the player) → fixed, fix-check APPROVE; its notes (a shared size, the timing after a
    switch, a spec sentence) done.
  - CI try 1 failed on both runners: the first frame after a switch is as late as the new decoder's
    start (0.31 s macOS, 0.49 s Ubuntu); the test now pins the time it starts from and waits for the
    catch-up. Reproduced locally only with a `SOPEN_FFMPEG` wrapper that starts ffmpeg 0.6 s late.
  - Receipt (the installed build, kitty forced, `SOPEN_CELLS`): macOS local 62 distinct frames sent,
    played to its end; macOS remote and the Linux laptop over ssh (a silent track) 1 frame, `screen:
    remote (…) · F12 plays it in the window`, no playback started.
- **PL-SPEC**: `../17-player.md` — displays (`N`, `Shift+N`, `Shift+F`), the player features the
  ffmpeg programs allow with their keys, the engine's limits measured on three ffmpeg builds (no ASS
  styling, tone mapping or bitmap subtitles on Homebrew's 9.1), six units.
  - Review round 1 (two engines, both REJECT): §2 had said ASS styling and tone mapping need libmpv —
    an ffmpeg built with libass and zimg does both as a program, only Homebrew's lacks them; the speed
    keys `{ }` cannot match as keys in both backends (typed text now, with `[ ] \ < > #`); `T` and a
    dropped file do nothing on Wayland in winit 0.30.13 (said per platform); span had no environment to
    measure on two displays (the owner's look after merge, A2).
  - Fix-check: one APPROVE; the other found bitmap subtitles wrongly excluded — the first count searched
    the codec names, the decoders are dvdsub/pgssub/dvbsub/xsub and every build has them and `overlay`,
    so `J` burns bitmap tracks in — and PL-span's merge receipt needing a span on one display (PL-span
    merges on A1 alone, the owner's look after). Second fix-check APPROVE; its measurement notes for
    bitmap tracks (a cue in progress at a seek, a late first cue, a turned picture, the CPU of a 4K
    PGS track) are PL-tracks-subs' first measurements in 17 §5.
- **Seen on the way:** `s7::el2_the_git_panels_keys_wait_for_the_read` (3rd sighting, Linux full run on
  X7-video's c8063a3; the same suite green an hour before).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| PL-SPEC | ✅ done 2026-12-06 | Scope item 12 (message 34 and the engine choice): the player spec, `../17-player.md` — displays, the player features the ffmpeg programs allow, keys against sopen's edit keys, six units | orchestrator |

## R1 (part 24) — a remote image previews through its stream (M40-route), 2026-12-14 to 12-15

Message 40 item 2 (message 17 again), part 1 of 3, shipped as #247 (merge `d1697f7`).

- **Built**: a remote image previews through the streamed image window (the first picture from the bytes
  that have arrived, later pictures as the read goes on); the window's limit 512 MiB, over 64 megapixels
  only the header and `image is W×H; Enter opens it`; Enter hands over the live window, nothing fetched
  twice; the bar leaving stops the read and keeps what was read, a return or Enter reads on from there;
  the cache spares each reader's readahead span (an 18 MB file on a 96-block cache: 352 requests and
  23,052,998 bytes before, each block asked once after). A terminal still reads an image whole, with its
  32 MiB card. 02 §4.3 / §4.4 and 06 §3 / §6 / §7.3 / §8 / §13 say it; 06 §8 lists every route that
  still reads a whole remote file before its first screen, with its reason.
- **Review**: gpt6-reviewer and opus `code-reviewer`, five rounds (0–4). Round 1 (gpt6 REJECT): a resume
  restarted at byte 0. Round 3 (gpt6 REJECT): a loader resumed before the stopped one's last step copied a
  short byte count and, taking every byte, never counted them. Round 4: both APPROVE, no must-fix; their
  two wording notes fixed in the last commit. Each round's new tests failed on the round before; each fix
  has a mutant a test kills; each new timing test passed 30/30 beside a full-suite load run.
- **Gates**: macOS lib 4659 passed, cli 128, 0 failed (round 4); Linux on the merged tree lib 4669
  passed, 0 failed, `gui::image::stream_tests` 0/3 failed more; CI 7/7.
- **Deploy**: preview `preview-2026-12-14-1716-d1697f7b40f6`, `sopen 0.1.0 (preview d1697f7b40f6)` on
  the Mac and the laptop. The preview build's macOS jobs were not taken by a runner three times
  (capacity); the third rerun built.
- **Receipt** (the installed build, a window on the Mac, the laptop's files over SFTP, a fresh cache per
  run; scripted screenshots wait for the complete image): `big.png` 60,596,743 bytes, 6000×4000 — before
  (`4b983be`) the card `over the preview limit: Enter opens it` and no picture, after the picture in the
  preview, complete at 7,724 ms; `mid.png` 16,668,807 bytes, 3000×2200 — complete at 2,055 ms before and
  2,367 ms after. A picture before the whole file has arrived cannot be caught by the screenshot hook; the
  byte-counting stream tests show it.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| M40-route | ✅ done 2026-12-15 | Message 40 item 2 (message 17 again), part 1 of 3: a remote image previews through the streamed window (its thumbnail and partial pictures as it arrives), up to 512 MiB, then the header line; Enter takes that window over live, nothing read twice; 02 §4.2's image row rewritten; 06 lists every route that still reads a whole file before its first screen, with its reason. Tests count the bytes fetched before the first picture (the old ones counted only `read_to`) | coder |

## R1 (part 25) — Esc in a window of its own opens its folder (M40-esc), 2026-12-15

Message 40 item 5, shipped as #248 (merge `4aed357`) and, after two of its tests held the preview up, #249
(merge `dd1a32d`).

- **Built**: in a window of its own (an image, a video, a sound, a still-loading image, `--hex`), Esc's last
  meaning, after everything Esc already did there (a dialog or prompt, the key help, a text field, full
  screen and the span, a running or queued Save, an export, the rectangle, the selection), turns the window
  into the file browser on the folder of the file on screen (after `<` / `>`, an arrow step or a dropped
  file, that file's folder and host), the bar on that file; the title follows, the size stays. An edited
  file asks its close prompt first; Cancel stays. An image window becomes the browser's preview of its file
  with its stream (`Window::become_preview`): nothing read twice, a still-loading one reads on from where it
  stopped, a Save that landed hands over the saved picture, Discard undoes back to the file's picture. A
  remote browser connects on a worker (`<host:/folder>: connecting…`). Videos and sounds are let go and
  previewed afresh. The editor (`sopen <text file>`) still ends on Esc; the binary dialog and the address
  window keep theirs. Help rows, 08 §4a, 06 §8, 04 §2, 01 "Leaving a viewer", AGENTS.md and the user docs
  say it.
- **Review**: gpt6-reviewer and opus `code-reviewer`, three rounds (0–2). Round 0: both REJECT — the close
  prompt's way to the folder skipped the hand-over (a Discarded image read again, measured); a loading
  window handed over kept the run's hooks (a failing `SOPEN_STATE` closed the browser, a state was replayed
  into it, measured); four smaller defects (a resize before the header, a late listing replacing the
  folder, a given window held while the bar never lands, a misleading status); Linux clippy (stable)
  flagged a test's boolean. Round 1: all fixed, each with a test that failed on round 0; both APPROVE; one
  new nit, a listing error left the bar's target for the next folder. Round 2: the target is cleared when
  its folder cannot be listed (a test that failed on round 1); both APPROVE, no must-fix.
- **Gates**: macOS lib 4690 passed, cli 128, 0 failed (round 2); Linux on the merged tree lib 4700 passed,
  0 failed, the walk tests 0/3 failed more; CI 7/7.
- **Deploy**: the merge's Preview run failed twice. Attempt 1: `walk::esc_closing_a_popup_is_the_popups`
  ("the label") on Ubuntu and macOS; attempt 2, the failed jobs rerun:
  `walk::esc_leaving_a_text_field_is_the_fields` (`nothing labelled "16" on screen`) on Ubuntu. Neither
  failed locally (40/40 alone; the image tests six times; the walk module 24 times in 6 processes at once).
  Read: both tests acted on the toolbar right after `ImageWindow::ready()`, which a runner can report on the
  window's first pass, where the toolbar is still being sized (its first row cut by its clip, its second row
  not drawn) — [추정] the image-recover worker's answer read in the same pass (`list_journals`,
  `poll_recovery`, `image.rs:4451-4452`). #249, test-only, as a ship-blocker: the two tests and four more
  that acted on the toolbar after `ready()` alone wait for the control they act on (`until_labelled`, a new
  `until_laid_out`); a stream test's one fixed pass waits for its status line; `until_shown`'s hang names
  what the last pass drew. The opus reviewer forced the first-pass state: both CI panics reproduced without
  the waits, all six tests passed with them. Review round 0, gpt6-reviewer and opus, both APPROVE; gates
  macOS lib 4690 / cli 128, Linux merged tree lib 4700, `gui::image` 0/3 failed more; CI 7/7. Preview
  `preview-2026-12-15-0207-dd1a32d93c2a`, `sopen 0.1.0 (preview dd1a32d93c2a)` on the Mac and the laptop.
- **Receipt** (the installed build, a window on the Mac, the laptop's `big.jpg` 6000×4000 over SFTP,
  `SOPEN_KEYS=Esc`, a fresh cache per run): before (`d1697f7`) the image window stayed ("6000×4000 JPEG ·
  38% contain"); after, the browser on the laptop's folder, the bar on `big.jpg`, the picture in the
  preview, and the image window's own size kept (2800×1834 px, as without Esc). One run of 48 (24 with
  Esc, 24 without) stayed at the loading size, 960×700 pt, one with Esc: that window had never been sized
  to its picture, which is decided before any key plays (row F-stream-size). The red `git panel: not a repository …` status line shows on a plain browser of that
  folder too (03 §2.3).
- **Seen on the way:** s7's el2 (its 5th sighting, the first Linux run on the merged tree `cd302e0`) and
  `remote::sftp::treefs::tests::orphaned_handles_renew_the_connection` (its 1st, round 2's Mac run, alone
  5/5), both in F-timing; `ready()` before the toolbar is laid out, and `open_first` (`SOPEN_STATE open=`)
  surviving a listing error as the bar's target did (round 2's coder) — row F-hooks.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| M40-esc | ✅ done 2026-12-15 | Message 40 item 5: Esc in a viewer opened on one file (`sopen <file>`, local or remote), after what Esc already does there, opens the browser on its folder with the bar on it; 08 and 04 rows | coder |

## R1 (part 26) — a page on B's loopback opens on A from inside a session (M40-url), 2026-12-15 to 12-16

Message 40 item 9, shipped as #251 (merge `97a44fb`).

- **Built**: inside a `sopen <B>` session, `sopen http://127.0.0.1:<port>/` (and `localhost`, 127/8, `[::1]`; no
  user or password) opens on A's screen in sopen's address window instead of being refused. One copy of the scope
  rule in origin-proto, used by B's client, B's real sopen and A's handler, which checks again. A new structured
  `address` op; an older A answers with its Field sentence and B says `<label>'s sopen is older than this one:
  update it there to open an address from here`, exit 1. A's child gets the address on a pipe whose write end only
  `sopen B` holds; its tunnel listens on A's `127.0.0.1` at a random dynamic port, bound without `SO_REUSEADDR`,
  and relays each connection by `ssh -S <ctl> <master-only options> -W host:port B` (at most 16, each under a guard
  that ends its ssh 3 s after the child). The pipe's end is the session's end: every relay, guard and socket goes,
  the view is sealed (a block-everything list, navigations refused, reload a no-op) and says so, and the port stays
  bound as a refusing listener (connections reset) until the window closes; at the close the view is sealed first
  and the listener goes last. The window (macOS) is held to the tunnel's origin by a rule list of its own, links out
  refused, its own store with WebKit's server preconnect off, WebTransport and WebRTC switched off and read back;
  title `[from <B>] `, B's address shown, never A's port. WebKitGTK refuses such a page (row M40-url-gtk). 16 §4,
  §6, §6.1, §7 and Tensions, 09 §7, 01 §4a, README, `docs/urls.md`, `--help`, AGENTS.md.
- **Review**: three slices (the protocol; A's side; the window), gpt6-reviewer and opus `code-reviewer` on each,
  rounds 0–4. Round 0: the Linux gate found the relay delivered nothing (std `io::copy`'s splice path; a plain
  read/write loop, measured on the laptop); the window's opus reviewer measured WebTransport leaving a held view (a
  TLS ClientHello and QUIC datagrams to another port of A); a failed relay start could leak processes; B chose A's
  listen port; the query was in the child's argv. Round 1: the session's end was read from the shared master, whose
  `ControlPersist` the 1 s probe kept alive (measured); backpressure could stall the teardown. Round 2: the view
  could load the freed port after the end. Round 3: the seal waited for a drawn frame (a hidden window), and one
  `/sw.js` reached a rebound port after the seal (measured); the dispatcher's ruling: the port stays bound as a
  refusing listener until the window closes (bar 3 is the path to B). The Linux port test spun forever (`bind(0)`
  never gave a port ≥ 49152 there). Round 4: on Linux a refused connection's TIME_WAIT kept the closed port
  unbindable for about 60 s (refused connections now reset); the hold descriptor copied under its lock; the
  window's close order. Every reviewer APPROVES the final rounds; the protocol reviewer fuzzed the scope rule
  (400k inputs, no escape), the tunnel's ran connect storms (4,000 connects, nothing kept).
- **Gates** (round 4, `1d90ccc`): macOS lib 4708 passed / 0 failed, cli 133, origin-proto 24, sopen-remote 10 + 31,
  WebKit 94, private-sshd 19; Linux on the merged tree lib 4711 / 0, cli 139 / 0, `origin::` 0/3 failed more;
  CI 7/7 (try 3). Deploy: the merge's Preview run got no runner once (rerun); preview
  `preview-2026-12-15-1812-97a44fb3d987`, `sopen 0.1.0 (preview 97a44fb3d987)` on the Mac and the laptop.
- **Receipt** (the installed build; from the Mac `sopen ssh <laptop> sopen http://127.0.0.1:18437/`, an empty
  config, a throwaway page server on the laptop's loopback): before, `this sopen opens only this machine's files
  (on <A>)`, exit 2; after, `opened http://127.0.0.1:18437/ on <A>`, exit 0; the child's shot titled `[from
  <laptop>] xtools — http://127.0.0.1:18437/`, the laptop's page rendered on the Mac with its script run, the bar
  `scripts ON · 1 outside requests blocked` (an image on another port); the page server saw one GET from sopen;
  afterwards no `-W` ssh, no child and no listener left on the Mac.
- **Seen on the way:** s8's es3 and git's stop-lane test again (F-timing); `https` through the tunnel not run
  (F-url-https); the plain address window's likely preconnect (F-addr-preconnect); the bar's plural for one
  (F-blocked-plural).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| M40-url | ✅ done 2026-12-16 | Message 40 item 9: inside a `sopen <B>` session, `sopen <address>` opens on A's screen the address as B reaches it, through a tunnel over the session; 16 §4 and §7 rewritten (B can make A show an address B reaches, in sopen's address window only) | coder |

## R1 (part 27) — a page of another machine opens from a session held on Linux (M40-url-gtk), 2026-12-16 to 12-23

Message 40 item 9 on a Linux A, shipped as #253 (merge `043ead1`).

- **Built**: inside a `sopen <B>` session a Linux A opens B's loopback page in sopen's address window, as macOS did
  since #251; before, it refused (`not measured on this engine yet`, exit 1). The view is held to the tunnel's origin
  three ways: macOS's held rule list as its content filter, a dead proxy whose only exception is `127.0.0.1:<port>`,
  and the navigation policy for every frame. WebTransport is switched off and read back, WebRTC read back off. At the
  session's end and at the window's close the GTK thread seals the view, and the close waits for its word before the
  tunnel's port goes. `held()` refuses, exit 1, on a display that is not local, a missing switch, and a proxy resolver
  that is missing or answers wrongly. 16 §6.1 and §7 and 09 §2.3 and §7 say per engine and version what is asserted.
- **Review**: rounds 0–3, gpt6-reviewer and opus `code-reviewer`. Round 0 (opus) measured the close going on unsealed
  after 2 s, the page reaching its port 28 times in the next 1.2 s: the close now waits. Round 1 (gpt6): the documents
  credited 2.52.6 with outcomes read on 2.54.3, and no test held that the service worker controlled the page. Round 2
  approved. Round 3 (opus, on three premises round 1's reviewer could not certify): the premises hold; a window closed
  while GTK was starting never returned when the start then failed. Fixed (`await_seal`), two tests red before it.
- **Gates**: round 2 (`34a1afa`): macOS lib 4708 passed / 0 failed, cli 133; the Linux laptop lib 4725 / 0, cli 139, both
  clippys, `gui::web::gtk` 49 / 0 on WebKitGTK 2.52.6 under a private headless compositor. Round 3 (`6e3aa4f`): the
  WebKitGTK 2.54.3 container, clippy clean, `gui::web::gtk` 51 passed and 1 failed (row F-gtk-restricted-port, on main
  too); CI 7/7 on the third try
  (macOS runners not acquired twice). Deploy: Preview's own macOS gate failed once on
  `m40_url_the_windows_close_leaves_the_port_to_nothing` (row F-mac-close-race: #251's race, not this unit's), then ran twice short of
  runners; `preview-2026-12-22-1538-043ead1d809d`, installed on the Mac; the laptop is offline.
- **Receipt**: before, on the installed `0c8cccc4543e` (the laptop as A, the Mac as B): exit 1, `the page view is not
  contained here`. After, the published
  `043ead1d809d` between two containers on a network of their own (A: Debian trixie arm64, X11, WebKitGTK 2.54.3; A cannot reach
  B's loopback itself): `opened http://127.0.0.1:18437/ on <A>`, exit 0; the shot titled `[from boxb] xtools — …`, B's page drawn with
  its script run and the image on another port not loaded; one GET at B's server; nothing left on A. The same from the Mac, whose
  held list moved to the shared module: as before. Owed: the laptop's own, Wayland and WebKitGTK 2.52.6 (row F-gtk-laptop).
- **Also here**: CI's own run on main pushes is gone (F-ci-macos): Preview's gate is the one run on main (it saves main's CI caches). 04 §2 names each
  viewer's F-key slots as `chrome.rs` has them (VM-D0).

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| M40-url-gtk | ✅ done 2026-12-22 | Message 40 item 9 on a Linux A: WebKitGTK's containment built and measured as macOS's was, 16 §6.1 and §7 rewritten for both engines; the installed receipt on the laptop is row F-gtk-laptop | coder |
| F-ci-macos | ✅ done 2026-12-22 | A merge to main ran `ci.yml` twice on macOS; CI's push trigger for main dropped, Preview's gate is the one run | orchestrator |
| VM-D0 | ✅ done 2026-12-22 | 08 §13: 04 §2's viewer slots written as the shipped code has them (K-R1 already was) | orchestrator |

## R1 (part 28) — the line between the panels is dragged with the mouse (M40-split), 2026-12-22 to 12-23

Message 40 item 8, first half, shipped as #254 (merge `2d0c068`), with the archive contract (`../18-archives.md`), part 27 and
F-ci-macos' workflow change.

- **Built**: `browser/split.rs` owns where the line stands: a share of the columns for the panels' two sides and one for the
  editor's column, none until dragged. The press and the release are read in the shell's input hook before the pass, so no row, bar or
  keyboard follows them; the left pane's scroll bar keeps its rows of the shared border. Least widths: 27 columns a side, 12 the
  editor's column. A resize keeps the share, the switch to another machine carries it, an older sopen ignores it. In a terminal the
  same through SGR reports, beside a hand-off box too. 10 §4, 12 §6.1, 02, 04, 01.
- **Review**: gpt6-reviewer by reading, opus by running it. opus found that a dialog or a menu opened under the button left the drag going, that
  tmux sends no release when the button goes up over another pane (the line then followed the wheel), and one test green without the
  line it claimed; all fixed with tests. gpt6's cost finding was measured and dropped (99,200 bytes a pass, no growth, the time below
  the noise); its last one, that a window resize should end a drag, was refused: the line follows the pointer until the release.
- **Gates**: macOS lib 4723 passed / 0 failed and cli 133 before the review round, its modules after it; CI on the PR green on macOS and Ubuntu.
  The Linux container (Debian 13, as root): clippy clean, and every failure fails on main there too (row F-cut-ffmpeg7 came from
  that); `gui::hex`' `a_cached_copy_changed_during_an_upload_is_refused_by_the_next_save` once under load, then 3 of 3 alone (F-timing).
- **Seen on the way**: #254 was merged with two of its seven checks, the macOS clients, still waiting for a runner: the drive's merge
  script gave up waiting after 75 minutes and took that for green. Preview's gate ran them before the publish; the script now waits.
- **Deploy**: with #255 (the macOS builds on GitHub's Intel runner) and #256, `preview-2026-12-23-1515-bd6787abc74b`, installed on the Mac; the laptop is
  offline. `b6c199f`'s own preview was never published: its macOS gate met F-mac-close-race again.
- **Receipt**: the installed build with a scripted drag of the window's middle (`SOPEN_KEYS='Home,drag:-160/0'`, `200/0`, `-500/0`). Before
  (`043ead1d809d`): the panels' pixels the same in all four shots. After: the line 20 columns to the left, 25 to the right, and at 27 columns, the
  lists laid out anew in each.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| M40-split | ✅ done 2026-12-23 | Message 40 item 8, first half: the line between the two panels, and the editor's column line, dragged to resize them, kept for the run — the window and a terminal that reports the mouse; 02/10/12/04 rows | coder |

## R1 (part 29) — nothing of a closed page reaches the freed port on macOS (F-mac-close-race), and an edited video keeps its last frame (F-cut-ffmpeg7), 2026-12-23

Two defects found on the way to M40-split's ship, shipped together as #256 (merge `bd6787a`).

- **F-mac-close-race.** Preview's macOS gate for `043ead1` saw one GET of a closed page at the port after the tunnel had let it go. Cause: the seal
  is a message to WebKit's own processes, and a busy one first carries out what it was already asked. Red without load, by stopping one of
  them at the close and continuing it once the port was taken again: 2–8 requests in 5 of 5 runs each for the network and the web
  process. **Built**: the held view's close ends WebKit's processes (SIGKILL, each pid only while its executable is a WebKit helper's), and
  the port goes once they are gone; 16 §6.1. Green 20 of 20 each; the processes are gone 2–7 ms later.
- **Review.** gpt6 by reading: a pid's name checked before the signal, a partial list no proof, no unbounded wait for what WebKit does not name. opus by
  running it: 60 closes of every kind, 0 requests; no helper of another view or another app touched; five mutations of the change red. Its one
  objection, a helper WebKit is still starting outlives the port, was met in the documents: such a one has nothing of the page's yet, and waiting for it would cost 5 s at every quick close.
- **F-cut-ffmpeg7.** With ffmpeg 7.1.6 an edited export played without its last frame, and a render in passes lost one at a boundary: the output had no
  rate, so the last packet had no duration. `-r <rate>` on the output, final and lossless. 10 of 96 tests red before, 96 of 96 green after,
  on 7.1.6 (built from the signed source) and on 9.1.
- **Gates**: CI on the PR green on macOS and Ubuntu, 7 of 7 (its first macOS run showed three tests that took the window's wake for
  granted with the session's end: fixed); the whole macOS lib locally 4732 passed / 7 failed under load, none in the changed files, all green alone (F-timing); cli 133
- **Deploy and receipt**: `preview-2026-12-23-1515-bd6787abc74b`, installed on the Mac. A page that polls ten times a second, opened from a session to a private
  sshd: shown, session exit 0, the child's log `WebKit's processes ended: [three pids]` and `are gone`, no WebKit helper and nothing of sopen's left.
  The last frame's receipt is the tests' on ffmpeg 7.1.6: the Mac has 9.1.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| F-mac-close-race | ✅ done 2026-12-23 | A product race: on macOS one of a held page's requests could reach the tunnel's port after the window had closed and the port was free (#251's, in every preview from 97a44fb) | coder |
| F-cut-ffmpeg7 | ✅ done 2026-12-23 | With ffmpeg 7.1.6 an edited video's export lost its last frame when played, and a render in passes one frame at a pass boundary | coder |

## R1 (part 30) — every scroll bar moves with the mouse (M40-bars), and a discarded image edit leaves nothing behind (F-discard-journal), 2026-12-24

Shipped together as #257 (merge `1d63cbc`).

- **M40-bars built**: one input, `src/gui/scroll_bar.rs`, for every bar the kit draws but the key help's: the lists, the tree, the git panel's lists, the dialogs, the
  editor, the text and hex viewers and their previews, in a window and in a terminal alike. It takes a bar's press and release before egui sees them, so only the rows move.
  The thumb is dragged from where it was pressed; the arrows move a row; the track a page in lists, that place in viewers. A stream's place is fetched where the thumb rests
  100 ms or is let go. A terminal's release that never comes is given before its next report, for every drag. Red first: 14 tests of the lists, 11 of the viewers and
  the lost release.
- **Review.** gpt6 by reading, twice: nothing accepted. opus by driving every bar in a real browser, twice, against main's cells: first three must-fix (a window grown and put back left the
  list's bar row off screen, with no mouse; a remote text preview whose last line runs past 4 MiB showed blank rows, and its thumb moved nothing), then one that the fixes had
  made (a thumb pulled past the end of a remote text over 16 MiB lost the end once the page was here). Each has a test, red first. At the end 304 screens
  without the mouse equal main's in cells and rects, 0 requests and 0 repaints in 500 passes after a drag, one git page for a drag to the end.
- **F-discard-journal.** Found from an intermittent red of Preview's Ubuntu gate, proven with a delay in the journal's writer: failed 5 of 5 with 2 s, 0 of 6 without. The preview's
  pass now takes the writer's answer, and `Keeper::remove` starts the schedule over at once, the journal ending when the write is in: `discarding` is gone. An edit asked to be kept
  while that write is out is kept when the window goes without a question. opus, 4,000 random orders on each commit: a discarded edit left on disk 0 times (main 194),
  a kept edit lost in a living window 0 (main 370), a Save's record 0 lost.
- **Gates**: CI on the PR 7 of 7 at its first attempt. The whole macOS lib locally at `52c0476`, one fix before the last: 4780 passed / 3 failed at a load of 100 and more
  (`x7_video_back_in_the_window_its_own_decode_size_at_once`, `a_handed_over_preview_indexes_the_rest_without_reading_a_byte_twice`,
  `the_forwards_owner_ends_it_on_an_early_return`), the three 3 of 3 alone (F-timing); cli 133/0; the last fix's modules alone, 45 and 12 tests green.
- **Deploy**: `preview` of `1d63cbc2b353`, installed on the Mac; the laptop is offline.
- **Receipt**, the installed build. In a real terminal (tmux, raw mouse reports), 301 files: before (`bd6787abc74b`) a drag of the left list's thumb changes nothing; after, the
  list goes to note153 and to its end, the other list stays. In a window (`SOPEN_KEYS='Home,drag:8/0,drag:0/150'`, whose second drag starts on the left list's bar): note224 on top, the
  other list where it was. The viewers' bars were not driven on the installed build: their receipt is the tests' and the review's.
- **Correction to part 29**: of the seven local failures it calls "all green alone", the two `x7_video_*` were not run alone then.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| M40-bars | ✅ done 2026-12-24 | Message 40 item 8, second half: every scroll bar moved with the mouse by one shared input (eight take none today: the list, the tree, the graph, details, the log, Backups, the planner, the editor); the text viewer's text follows the thumb; a preview's bar | coder |
| F-discard-journal | ✅ done 2026-12-24 | A product defect, found from Preview's Ubuntu gate for `bd6787a` (`discard_at_escs_prompt_previews_the_file_as_read`, never ready in 60 s) and proven with a delay in the journal's writer: Esc on an edited image and Discard while its journal is still being written leave the discarded edits on disk while the preview is up, offered again after a crash; and an edit made after Enter on that preview while the old write is out is never kept. `ImageWindow`'s preview pass returns before the writer's answer is taken; `discarding` is never cleared. M40-esc's, in every preview since | coder |

## R1 (part 31) — a lost connection comes back by itself: the link and the lists (NET-core), 2026-12-24

The first of M40-net's three units (message 40 item 1), shipped as #258 (merge `3804e5a`). Contract: `../19-reconnect.md`, changed where the build showed it wrong or silent.

- **Built**: a remote browser keeps a `Link` (`src/remote/link.rs`), a thread that every 2 s looks at this machine's side alone: the ssh master's socket, the addresses, whether it slept, whether a request got no answer. Only
  when one of them says so it looks at the host, and where that fails starts a new master: at once, then after 1, 2, 4, 8 and every 15 s, every minute after five, none by itself after an hour; it never asks. The lists
  (`src/gui/browser/link.rs`) come back with their bar, selection and top row. One start at a time for every sopen on a path, by a lock file that the start itself holds. `LinkLost` tells a lost link from a
  server's refusal; the guesses (`stat /`) are gone. Red first, on scripted worlds and on a private sshd behind a proxy.
- **Review.** gpt6 by reading, three parts: nothing accepted. opus on a private sshd for two hours, twice: a start that outlived its sopen left two masters and an ssh for good (quit and open again during a
  try); a server that refuses one session more (`MaxSessions`) had two runs stop each other's masters without end; the retry of a first connect could ask a person twice. Each fixed, its test red first.
  Nothing of a copy, move, delete, rename, Save or commit cut in the middle was sent twice; an idle link: 0 ssh runs in 6.5 minutes, CPU as main's.
- **Gates**: CI on the PR 7 of 7 (its fourth attempt: the runners); locally at the hand-back `--test cli` 137/0, the whole macOS lib 4801 passed / 7 failed on time limits at a load of 200 and more, the seven alone 7/7
  (F-timing); after the last fix the touched modules, 87 and 30 green.
- **Deploy**: `preview` of `3804e5abc36c`, installed on the Mac; the laptop is offline.
- **Receipt**, the installed build in a real terminal on a folder of a private sshd. Before (`bd6787abc74b`): cut for 33 s, 20 s after the return no master is there and a file made meanwhile is not listed, nothing is said.
  After, cut for 33 s and for 68 s: `boxb: no connection, trying again` while down, one master and the new file listed after the return, no key pressed, two logins in all, no process left. In the review's
  timings: 1.8 s after a cut of 8 s, 8.8 s after 40 s, 1.5 s after a minute of silence.
- **Not in it**: the preview, an open viewer, the git panel (NET-view), the tree and a page (NET-tree). Known and left: a link with a round trip of 2 s and more may be called down; a first connect while others try waits its turn.

## R1 (part 32) — the preview, an open viewer and the git panel come back after a lost connection (NET-view), a terminal run whose terminal is gone ends (F-hangup-spin), the cli tests leave no ssh (F-cli-ssh-leak), 2026-12-25

The second of M40-net's three units, shipped as #259 (merge `486e4d4`). Contract: `../19-reconnect.md` §3.

- **Built**: a stream follows its host's link (`Source::follow`, `src/stream/source.rs`): it connects to nothing while the host is away, and once, by itself, when it is back; a session that seems to live and gives no answer in 5 s
  is given up. The same file goes on where it was, another is said to have changed. A preview made of a lost link is made again; a video or a sound goes on from its place, a paused frame and the waveform are asked for
  again; the git panel drops what the old session still owed (a log stream between two pages, a detection, a search) and reads once. A server that refuses one session more is no lost link.
- **F-hangup-spin**: crossterm 0.29 reads a hung-up input for ever where the terminal goes between sopen's look at it and the read; a thread watches the held input and puts a silent one in its place, so the run ends its
  normal way and a Save under way is waited for. 400 closes in the review, none stuck; the build before was stuck once in 100.
- **Beside it**: Down after End in a text whose end is not here yet stays at the file's end; what clippy 1.101 asks for (it came out while the PR was in CI).
- **Review.** gpt6 by reading: one of five accepted, late (the first `follow` dropped a healthy new session on a slow link; found by the coder as well, and first ruled harmless by the dispatcher). opus for hours on a private sshd: the viewers,
  previews, Saves and exports held (back in 1.6–9.4 s after cuts of 8 s and 60 s and a silent minute; one login and two sessions a loss; nothing sent twice; 0 requests in 5 idle minutes); four must-fix, all in the git panel, a test and a
  wording, each with a test red first. CI then found a race of the media window: a late failure of the old session's frame took the playback's reason, and the video stayed stopped; its order is forced in a test now.
- **Gates**: CI on the PR 7 of 7 on its third head (the first met clippy 1.101, the second the race); locally `--test cli` 139/0, the touched modules 1316 passed with one on a 20 s limit at a load of 300, green alone (F-timing), the media window's tests of the link 20 runs of 20 green.
- **Deploy**: `preview` of `486e4d48a3c9`, installed on the Mac; the laptop is offline.
- **Receipt**, the installed build in a real terminal over a private sshd that is cut. A text viewer whose end was asked for while down: before (`3804e5abc36c`) its row still says `ssh could not connect …` 20 s after the return, until a key;
  after, the row is clean by itself. A history of 6,000 commits, cut and back, then 150 × PageDown: before `1469 commits · record 1470: cut short, the stream ended inside it`; after `2500 commits · 500 more`. No process left.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| F-hangup-spin | ✅ done 2026-12-25 | A TUI whose terminal goes away in the moment between its look at the input and crossterm's `poll` never ends: crossterm 0.29's reader takes a hung-up tty's empty reads for ever, at a whole core, and SIGTERM is not heard. Seen once (4 h 40 min), 85 closes of a pty did not hit it again. An end that a clock enforces once the stop is asked for | coder, with NET-view |
| F-cli-ssh-leak | ✅ done 2026-12-25 | Tests only: each whole run of `--test cli` left a pair of ssh processes (a second master started on a control path the first still held) | coder |
