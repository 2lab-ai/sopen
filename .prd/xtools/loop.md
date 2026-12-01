# xtools — loop (open items only)

Status: round 1 (code), opened 2026-11-25; round 0 (research and specs) is closed. Target:
[`ssot.md`](ssot.md). Contracts: [`../08-viewer.md`](../08-viewer.md) (view modes and encodings),
[`../09-web-view.md`](../09-web-view.md) (web pages), [`../10-tui.md`](../10-tui.md) (TUI first, the
GUI the same cells), [`../12-editor.md`](../12-editor.md) (the built-in editor),
[`../13-undo-history.md`](../13-undo-history.md) (the undo tree),
[`../14-source-control.md`](../14-source-control.md) (VS Code's source control),
[`../15-history-rewrite.md`](../15-history-rewrite.md) (edit at a commit, take out to live changes). Design decisions go there, not here; each unit's row in those documents' work
unit tables says what it owns and what it waits for.

## Round 0 — research

Closed: VR-M, VR-W, XR-T, XR-E and X-SPEC — [`loop.done.md`](loop.done.md) R0 parts 1–3 and R1 part 3.

## Round 1 — code

Open units, in each document's order. Closed units are in [`loop.done.md`](loop.done.md) R1.

**Drive order** (2026-12-01; reversible): after ED-new (closed, #219), first the oldest ask still
unmet on the installed build — message 23's pictures in the terminal ("kitty 터미널에서 왜 이미지
표시안됨? … 그래픽 모드 지원해달라고 했잖아", 2026-12-01): **TP-kitty**, a cut of 10 §17's X6-preview,
X6-image, X7-pick and X7-draw that draws an image's preview and its Enter view in kitty (its row is
written by its PR in 10 §17), then the rest of X7-draw (iTerm2, sixel, half blocks) and X7-video. Then
message 29's four asks, each core first — VE-look → UH-tree → UH-ask → HR-chain → HR-uncommit →
SC-matrix → SC-view → SC-diff → SC-hunks → UH-view → UH-keep → HR-edit → HR-model → SC-gutter →
SC-merge → SC-remote → SC-more → ED-units (VW-syntax, ED-find-wrap, ED-comment, ED-bracket) →
HR-mergiraf → the rest of X-units. SC-matrix comes before every other SC unit (14 §9). WIP stays 1
(the owner's plan of 2026-11-30).

| ID | Status | What | Who |
|---|---|---|---|
| VE-look | 🔴 open | 12 §4.1: the viewer's text area on the skin's `view_paper` (black), single frame, ` VIEW ` badge and status field; the editor on Turbo blue, its frame as today, ` EDIT ` / ` EDIT* ` badge after `[■]` and status field, a bright yellow caret in the window; a text preview on the viewer's paper. It rewrites the 12 rows its §16 row names (owner message 29, item 2) | coder |
| UH-units | 🔴 open | 13 §10's units, in the drive order: UH-tree (the arena, redo child, moves through the common ancestor, no step limit; 12's re-read reset kept), UH-ask (the branch-point question through Ctrl+K, earlier / later by node, time, save, branch point, Redo to this branch's leaf; Edit ▸ History), UH-view (the tree view in cells and the window; `D` by a `.diff` until SC-diff), UH-keep (the history folder with `original-<k>` and the log, a re-read as a node, attach on open, the recovery row by the last CURRENT, two sessions, forget; memory measured). Each rewrites the 12 rows its 13 §10 row names (owner message 29, item 1) | coder |
| HR-units | 🔴 open | 15 §8's units, in the drive order: HR-chain (the in-memory rebuild, preflight, landing transaction, checks, tiers; drop's preflight), HR-uncommit (Take out to live changes…, its file list and dependents), HR-edit (Edit this file here… in the file row menu, its history keyed by commit; after UH-keep), HR-model (llmux: consent, request with timeout and Esc, validation, the proposals view), HR-mergiraf (optional structured merge). Each rewrites the 03 rows its 15 §8 row names (owner message 29, item 4) | coder |
| SC-units | 🔴 open | 14 §10's units, in the drive order: SC-matrix (first: the index of the git and merge-conflict manifests and the core workbench list), SC-view, SC-diff, SC-hunks, SC-gutter (it takes 12's ED-git, EG-1 and the border's status letter), SC-merge, SC-remote, SC-more. Each rewrites the 03, 04 and 12 rows its 14 §10 row names (owner message 29, item 3) | coder |
| VM-D0 | 🔴 open | 08 §13: 04 §2 and K-R1 brought to the shipped code | orchestrator |
| WV-rest | 🔴 open | 09 §12's WV-C2 and WV-F, in its order (X-W1, WV-0, WV-E1, WV-C, WV-A, WV-B and WV-E2 are closed) | coder |
| X-units | 🔴 open | 10 §17's units after X1–X5, which are closed (X4 with X4-state2, #190; X5 with 12's ED-layout, ED-stream, ED-recover and ED-progress, #196, #198, #200, #203; X6-regions, #211): X6-image, X6-image2, X6-media, X6-timeline, X6-media2, X6-preview; X7-pick, X7-draw, X7-video; XF. X4 has merged whole, so X6, X7 and XF are cut again from their code first (10 §17) | coder |
| ED-units | 🔴 open | 12 §16's units after ED-buf, ED-enc, ED-ops, ED-save, ED-screen, ED-dialogs, ED-layout, ED-stream, ED-recover, ED-progress, ED-sel, ED-route and ED-new (closed), in the order a review of the editor the owner asked for set on 2026-11-30 ("일반적인 코드 에디터로 사용할수 있는지"): VW-syntax (E18: TOML, TypeScript, TSX, Dockerfile), ED-find-wrap (E45), ED-comment (E43 and §4's delete to line end), ED-bracket (E44) (ED-git is SC-gutter's, 14 §4.4). Each unit's PR writes its own rows of 12 | coder |

## Follow-ups found on the way (not units yet)

| ID | Status | What | Who |
|---|---|---|---|
| F-mp3vbr | 🔴 open | A 22 kHz VBR mp3 cut comes out misaligned; found while fixing ffmpeg 9.1 (#101), recorded, not fixed | coder |
| F-numpad | 🔴 open | The Ctrl+numpad digit alias reads the physical key first (`src/gui/mod.rs`, `fkey_events`) | coder |
| F-keynames | 🔴 open | Key names outside help still mix forms: "Cmd/Ctrl+R" literals, "⌘/Ctrl" hovers, README line 95; 01, 02 and 03 write `Cmd/Ctrl+Z` | coder |
| F-ci-macos | 🔴 open | A merge to main runs `ci.yml` twice on macOS: CI's own push run and Preview's `gate` (`preview.yml` calls `ci.yml`). Dropping CI's push trigger for main, so that Preview's gate is the one run, would halve the macOS checks per merge while runners are short | orchestrator |
| F-timing | 🔴 open | Wall-clock bounds that fail under a loaded run and pass alone: bound the work, not the wall clock, as #101–#103 did. Its four halves (F-timing-git, F-timing-views, F-timing-term, F-timing-edit) and the tree family's fix (F-timing-tree) made the tests that failed wait on what they test; what they fixed, with every earlier sighting, is in [`loop.done.md`](loop.done.md) R1 part 13. The WebKit tests' short waits were F-timing-web's, closed in part 18; their remainder, none of it seen failing: a test server's 5 s read timeout per connection (`web/mac/tests.rs` `Http::start`) and `a_stuck_child_ends`' 5 s over its 500 ms kill deadline; on Linux, WV-B's `wv_b_teardown_leaves_no_web_process` still bounds its view's processes' end at 2 s (`web/gtk/tests.rs:2034, :2047`), a stuck sandbox probe's end is bounded at 2 s of elapsed time (`:504`), the link-out test waits 3 s for its connections and asserts their count (`:1199, :1208`), with 5–15 s waits elsewhere in that file. Still open. **Seen, not fixed:** `gui::browser::tree::tests::ts4::a_cells_run_whose_tree_never_settles_ends_at_its_watchdog` ("it stalled on the scan", `tree/tests.rs:2256`; once in ED-route's full Linux run, 2026-11-30; alone 5/5 on that tree and 5/5 on main); `git::runner::stop_lane_tests::under_the_latch_the_stop_sessions_ssh_starts_in_a_session_of_its_own` (`bounded_output` gave None at the product's own 10 s `CONTROL_LIMIT`, `git/runner.rs:122, :1131`; F-timing-views' loaded full run, 2026-11-29; alone 3/3); `gui::term::tests::ts1_with_f1s_help_open_the_terminal_shows_the_windows_cells` at its tmux comparison (2026-11-26, #148's Ubuntu CI and once in X3-questions' Mac run; no half reworked it, and #199's tmux server of each call's own may be its cure, not shown); `gui::media::save_tests::discard_keeps_a_cut_off_saves_record_without_its_edits` ("Local put_back=true: the edits stayed", `save_tests.rs:2031`; #212's macOS CI after main merged in, 2026-11-30; #212 touches no media code, and the rerun passed; again in ED-new's full Linux run, 2026-12-01, which touches no media code); `gui::browser::tests::s7::el2_the_git_panels_keys_wait_for_the_read` ("one read, still on its way", `s7.rs:3381`: its `Odd::Slow` read can land within the test's idle frames on a loaded run; once in ED-new's full Linux run, 2026-12-01; alone 5/5 on that tree); a `git version` ended by SIGKILL was F-git-kill's (closed, #210), not a clock's. **The git half's remainder**, none of it seen failing: G-R3's `sleep 30` stand-ins (`git/tests/runner.rs:740`, `s3.rs:550`; each marks its own end, so they are sound); short `wait_for` limits in `git/tests/runner.rs` (:868, :914, :972, :1673, :1798, :1838, :1842, :1854, :1930, :2046, :2048, :2062, :2089, :2099) and elapsed bounds there (:714, :872, :905, :920, :1791, :2011); x4state's `Gate` stand-in waits for its gate with no cap (`x4state.rs:500`); the ignored live receipt `live_g_r3_esc_stops_a_remote_fetch` (`s3.rs:1934`) keeps its 10, 30 and 6 s clocks. **The term and CLI half's remainder**, none of it seen failing: `tests/cli.rs`'s raise-window bounds (`:1196-1333`), the stems waits (`:3069-3253`), `sopen_within_20s` (`:905-915`) and a 1.5 s sleep (`:3513`); `term/tests.rs:2892-2903` (a 60 s wait with a 30 s bound, #172) and `:3479` (a stand-in terminal's 5 s); the tunnel tests' 20 s and 15 s (`forward.rs:3002, :3030, :3114`). **The editor's half:** no remainder recorded. **Unpinned:** no test covers `testutil::default_signals`, or the branch that keeps an inherited ignored signal ignored (`gui/binary/interrupt.rs:80-84`, `forward.rs:1683-1686`). Stand-ins are written through `testutil::write_stub` (#199; `testutil::run_fresh` is deleted), and s5's D-2 is now `d2_each_folder_is_listed_once_and_the_first_frame_waits_for_no_deep_scan` | coder |
| F-cell-select | 🔴 open | Text drawn in cells (the list since #119, the dialogs since XW-dialogs) cannot be selected or copied; main's egui labels could (`selectable_labels`), e.g. a report's failure reason or the clash question's path. A cell selection with Cmd/Ctrl+C, the same in the window and the terminal (where the terminal's own selection works only with mouse reporting off) | coder |
| F-list-perf | 🔴 open | The list in cells costs 0.71 ms a frame in release against main's 0.23 ms (2,000 entries, 1000×700 at 2×; #119): one galley per glyph. One galley per run of one-cell glyphs measured 0.47 ms; it needs 10 §4's "its glyph at its own cell, never through egui's text layout" amended, `cells.rs` paint and its tests, and the kit's `glyphs`/`placed` | coder |
| F-handoff-cover | 🔴 open | A hand-off box partly under a cell dialog or the help is narrowed to the uncovered strip (`│F12 sh…│`, XW-help's receipt); show it whole or not at all. X3-preview (#151) removed the one place it showed in every preview, the egui frame's one-cell ring of strips around a text or hex preview; the narrowing itself is `term.rs`'s, unchanged | coder |
| F-tty-spin | 🔴 open | A hang-up in the middle of a split escape sequence, or during the first entry's keyboard query, can still spin inside crossterm 0.29's mio reader (XW-term's review); crossterm's `use-dev-tty` feature returns on an empty read | coder |
| F-edsave-rest | 🔴 open | ED-save fix-check notes: when the swap-back cannot be recorded the record is cleared (keep it, as for `Kept` with nothing moved, so the next Save moves the other version to its visible name); `move_new`'s link-then-unlink fallback has no test | coder |
| F-content-chrome | 🔴 open | 10's Tensions: the printer treats a text file's `…` and box lines not between letters as chrome and substitutes them in an ambiguous-wide terminal (T38: content must not change); mark viewer cells as content | coder |
| F-text-covered | 🔴 open | `text.rs`'s own `covered()` does not see the list's dialogs, which are drawn after the panels (`text.rs:6379-6400` at #151; X3-preview's coder, the same before it); F8's list and the help are the dialogs it sees. Whether a wide glyph half under a list dialog's edge shows has not been checked | coder |
| F-ed-rest | 🔴 open | ED-screen's deferred review items: §8's keep-the-tail-of-states (an edit truncates every kept state after it; colours stay right); text that Enter moves off the edited line shows plain until the worker answers; per-key clones of the piece list (O(pieces)); `Typed` keeps a second copy of the add buffer, against E17's "the original plus the session's typing, and nothing more"; scroll-bar dragging and clicks on menu names | coder |
| F-ed-frame | 🔴 open | ED-dialogs' window-only limits (several keys within one frame): keys typed after a dialog closes in the same frame are dropped; an open box reads ← → and Tab out of order within one frame; E7's once-per-session undo hint is spent by an undo refused during a Save | coder |
| F-kit-focus | 🔴 open | `ops::dialog::show` drops a focus requested in its first frame (egui's sizing pass ignores it). ED-dialogs works around it in `dialogs.rs` by giving the box its size before the first show; the kit's other dialogs (the hex close prompt among them) share it — fix in `dialog.rs` | coder |
| F-wv-rest | 🔴 open | The web views' residuals: the address window shows no login line for a 401 whose body the engine shows (`Event` carries no status; `mac.rs`), Cmd/Ctrl+R goes to the page while it has the keyboard on macOS (R is not in `route()`'s always-sopen keys), WebKitGTK's error codes are not yet sorted into §7's failure lines; `Scope`/`origin`, the filter-folder helpers and `RULES` are duplicated between `mac.rs` and `gtk.rs`; CI never runs the Linux engine tests (`SOPEN_REQUIRE_WEBKIT=1` needs a compositor; 09's Tensions); the address window's Linux end-to-end receipt (the window on WebKitGTK under a private compositor, a plain address and a loopback tunnel) waits for the Linux host | coder |
| F-kit-tab | 🔴 open | Older than X4-kit (its fix-check): buttons and the first check box still take egui's keyboard click when a Tab reaches them in the same pass — [Space, Tab] on the name-exists dialog's "the same for the rest" also clicks Skip; [Tab, Space] from the Copy dialog's field types a blank and clicks Copy. X4-dialogs' message field with buttons will do the same | coder |
| F-x2-rest | 🔴 open | X2-switch's residuals: the git question tested only by click in a window driver; a destination changed to this machine during a wait could fire the in-process switch when the job ends; Esc on a waited-for copy lets the switch go; a resize during the wait and `term::open`'s finishing of the made browsers are not driven on a real terminal; a link that drops without Ctrl+C gets the 255 line (nothing HOST says tells a window that was up from one never reached) | coder |
| F-recover-deleted | 🔴 open | After ED-recover (#200): a deleted file's text journal is offered only while its entry is still listed (F4 on a stale listing reaches the row, and Restore works); after a re-list there is no entry to press F4 on, and no window has a route to a journal whose file is gone (the hex, image and media windows list journals only when they open the file). 12 §9.5 records it as a known limit; a route of its own (for example the folder listing a gone file's journal) is the owner's to decide | orchestrator |
| F-git-submodule-file | 🔴 open | Found in F-menu-file's review: `FileRow` carries no mode (`git_panel/details.rs:103-114`), so a gitlink's (a submodule's) row is offered File at this revision and Version before, and Shift+F3 there fails with `git cat-file blob`'s error on the status row. The details' read must carry the mode (`--raw`, 160000) and every place that builds a `FileRow` set it | coder |
| F-wide-sites | 🟡 parked | F-wide-rest's rest (its round 2): `cells::fit_start(`, `fit_left(` and `put_right(`, at 49 sites outside `cells.rs`, still cut content by grid cells in an ambiguous-wide terminal — the file list's name, extension and size, the tree, the details pane, the Backups columns, the planner pane, the in-progress banner, the log view, the menu's subject, the text, hex and editor titles and status rows, the page and address windows' rows, the binary dialog and Save As's names and paths, the editor column's status. A sweep with the `*_in` helpers and a guard (clippy's disallowed methods or a source scan). Parked (owner 2026-11-30: parked until X6's first release) | coder |
| F-shots | 🔴 open | After F-font: README's window screenshots (`screenshots/browse-git-graph.png`, `git-cherry-pick.png`, `hex-24gb.png`, `text-giant-line.png`, …) still show the VGA text; retake them in JetBrains Mono with the same staged folders | coder |
| F-font-frac | 🔴 open | After F-font: `fonts::hangul_tweak` lifts the pinned Hangul face for 1 and 2 pixels per point only (the laptop's and the Mac's); at a fractional scale (1.25, 1.5) the foot's point of clearance is not measured | coder |
| F-ime-click | 🔴 open | After F-ime-rest: a click in the text while composing keeps the composition, which lands at the new caret when the input method commits it; VS Code commits at the old caret. A click into the column or into a field still drops the syllable, and egui's text field asks for focus on every interaction with it (`text_edit/builder.rs:880-881`), so even a click inside the focused field interrupts. Under the platform model a click while 하 is composing in an egui field (F2's inline rename) doubles it: the field keeps 하 as text when the input method goes off, and the input method's next commit adds 한 (`하한글 .rs`); egui's field, not the editor's text. winit 0.30 clears only its own marked text on egui-winit's off/on (`view.rs:880-896`) and never calls `discardMarkedText`, so sopen cannot commit at the old caret without doubling the syllable. Not seen in a real window yet | coder |
| F-ime-enter | 🔴 open | Not sopen's, measured on winit 0.30.13's code only: Enter right after a syllable is eaten. `doCommandBySelector` returns while the state is Committed (`view.rs:426`, before `forward_key_to_app` at `:430`), and `keyDown` then counts the key as the input method's (`view.rs:479-490`), so sopen gets `[Preedit(""), Commit("하")]` and a lone Enter release, the same as a Return that only confirms. A fix is winit's; not seen in a real window yet | orchestrator |
| F-ime-sweep | 🔴 open | F-ime-rest's sweep did not drive these fields through the platform model: the name-clash dialog, the planner's own fields (`planner.rs:1766-1780`), the commit message (`Control::Message`, the same widget and focus path as Reword's, which passes), the viewers' Go to (`text.rs:5723`, `hex.rs:4813`; digits), the hex window's keep path (`hex.rs:4219`), and Save As in the hex, image and media windows | coder |

## Build facts

- Gate, per WU and before every merge: `just check` with `SOPEN_REQUIRE_FFMPEG=1
  SOPEN_REQUIRE_SFTP_SERVER=1` (AGENTS.md), plus the Linux gate's two clippy runs (browser loop,
  2026-11-24).
- Size on 2026-11-24 (`wc -l`): `src/gui` 136,614 lines of 245,970 in `src`, tests included.
- Timing tests (v16, v22, s2's parked streams, s6's k_d1) are load-sensitive. On 2026-11-24 three of
  them needed test-only fixes (#101, #102, #103): ffmpeg 9.1 renders a short clip before its first
  progress report, and a dropped stream gives its slot back on a thread of its own. Keep at most
  three compiling units on one machine.
- Start no gate with `&` in a shell. A runner started in the background of a non-interactive shell
  inherits SIGINT ignored, and sopen keeps an inherited ignored signal ignored, so the sopen under a
  test never sees its Ctrl-C (2026-11-29: five `tests/cli.rs` tests failed together that way).
  `tests/cli.rs`, and `forward.rs`'s tests through their stand-in HOST (`Host::run`, the forward's
  script run as sshd runs it), now give what they start the default handling back
  (`testutil::default_signals`); other suites may not.
- Every file lock goes through `cache::Locked` (`try_take`, `take`), which unlocks when it drops: a
  lock let go only by closing its descriptor stays held, until its exec, by any child forked
  meanwhile. `clippy.toml` disallows `File::lock`, `File::try_lock`, their shared forms and
  `libc::flock` everywhere else (F-timing-edit).
- macOS arm64 hosted runners are short. On 2026-11-24 and 2026-11-25 Preview's macOS build jobs
  were cancelled after 15 minutes of waiting, with GitHub's annotation "The job was not acquired by
  Runner of type hosted even after multiple attempts" and the notice "Due to capacity constraints,
  jobs targeting macOS arm64 runners may experience longer queue times". A rerun of just the failed
  jobs passed each time. Every merge to main starts two macOS checks (CI's push run and Preview's
  gate) plus two macOS builds, about 26 minutes each for the checks; merge, let the Preview
  finish, then push the next PRs.
- After merging main into a branch, run the branch's module gate again before the push, not only a
  build: on 2026-11-26 #149 drew the hex close prompt in cells, and three of X2-host's tests broke
  with no conflict in the merge.
- A head that does not contain today's main is not mergeable, however green its checks: on 2026-11-28 X4-lists' head merged
  cleanly with main yet did not build (`GitView::run` took a ctx, and X4-find's tests called it without). The merge script
  refuses such a head; merge main in, run the gate, push.
- Every merge to main runs CI's own push run, and a rerun of an older main run cancels the newer one (CI's concurrency is per
  ref): rerun only the latest.
- unicode-width is pinned to `=0.2.2` (#104's review fix): ratatui-core 0.1.2's `cell_width` adds 1
  per halfwidth sound mark, which 0.2.3 already counts. Lift the pin with a ratatui-core that drops
  its compensation.
