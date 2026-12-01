---
title: sopen — git panel inventory, the viewer's and editor's look, llmux's API
type: research
tags: [sopen, git, editor, llmux, research]
---

# sopen git panel inventory, viewer/editor look, llmux API (survey 2026-12-01, main da21a49; llmux main e90c9e4)

A read of the code (no tests run), input to 12 §4.1, 13, 14 and 15. Key facts, file:line in sopen
unless llmux; sopen lines are as of main da21a49 and may have moved since.

## Git panel (03 §7.1–§7.8)
- Every 03 §7.1–§7.7 action id is implemented (`src/git/actions.rs` plans; menu `src/gui/browser/git_panel/menu.rs:338-492`; F-slots `git_panel/mod.rs:2170-2206`); tests per id (`git_panel/tests_s3.rs:471,735`; `browser/tests/s3.rs:1594` dialog=<id> for every ActionId).
- History edits all implemented and reachable (`src/git/rebase.rs` Quick/Edit; menu history row `menu.rs:1077-1100`; eligibility `mod.rs:2791-2836`):
  reword F2 · author (menu) · squash/fixup (menu) · move-up/down (menu) · **drop F8 on a commit** (`mod.rs:2857`) · **edit = "Stop here to edit…" (menu)**, banner Amend (Cmd+Shift+M) / Split (Cmd+Shift+P) / Continue / Abort · split (edit stop + `reset --mixed <c>^1`, file by file) · fold (staged changes into a commit, `commit --fixup` + rebase) · planner Cmd+E (verbs P R E S F D, Cmd+↑/↓ move, Cmd+Enter run).
- Conflicts: banner (`git_panel/in_progress.rs:27-135`), ours/theirs/resolved/redo-merge on a conflicted file (`actions.rs:3244,3262`).
- **Nothing finer than a file**: no `apply --cached`, no `add -p`, no hunk code; stage/unstage/discard take whole paths (`actions.rs:3027-3042, 3158, 3165`); 03 §10.2 leaves hunks out (`03-git-panel.md:1228`).
- **Diff view**: Enter/F3 on a file row writes `git diff` to `<name>.diff` in the revision cache and opens it read-only in the text viewer (`git_host.rs:1150, 1207-1213`) — no per-hunk actions.
- **Editor Git menu (ED-git)**: five items exist but `Off` (`src/gui/edit/dialogs.rs:433-439`); status letter drawn but `set_git` only called from a test (`edit.rs:971`, `edit/tests.rs:195`); `src/gui/edit/git.rs` absent.
- Double-click on a local branch label does not check out (03 §9.2 says it does) — clicks are per row (`graph_view.rs:598-605`). [finding, not yet a row]
- git floor 2.20 (`src/git/detect.rs:17`); history edits 2.22 (`rebase.rs:1978-1983`); `--update-refs` 2.38; `restore --staged` 2.23.

## Viewer vs editor (today)
- Viewer = `src/gui/text.rs` TextWindow: frame titled "Text Viewer" (`text.rs:5946, 3908`), double when active, single in a preview (`cells.rs:1024-1028`); its own bar row with path and `N lines · size · syntax · encoding` (`text.rs:5538-5591`); two status rows (`lines a–b of N`, and the browser's hint row `browser.rs:1124`); F-keys 1Help 2Unwrap 3Exit 4Edit 8Encode 9View; wraps by default; no caret.
- Editor = `src/gui/edit.rs` EditView: frame with the file name, `[■]` `1` `[↕]` (`edit.rs:1479-1508`), `* line:col` bottom; menu names in the title row (`edit.rs:1790-1826`); status row `Insert Indent │ syntax │ enc │ ending │ git │ unsaved — kept` (`edit.rs:1703-1784`); F-keys `edit.rs:102-112`; caret: window insert = two scan lines at the cell foot (`cells.rs:568-575`), overwrite = swapped colours; TUI = the terminal cursor (`term.rs:1776-1781`).
- Both draw the same cells on the same blue with the same syntax colours. Look-pinning tests: `edit/tests.rs:132-152`, `browser/tests/s7.rs:135-184`, `term/tests/text.rs:61`, `s7.rs:1586`.

## llmux (local gateway)
- Binds every interface on port 3456 by default (`src/proxy/server.rs:1407-1410`, `src/config/schema.rs:10-11`); base `http://localhost:{port}`.
- Endpoints: Anthropic `POST /v1/messages` (+ count_tokens) for every provider; OpenAI `POST /v1/responses`; `/v1/models`; **no `/v1/chat/completions`**.
- Auth: loopback without a key = tenant `local` (`src/proxy/keys.rs:170-172`); Anthropic paths read `x-api-key`; remote peers need a key.
- Model routing by the body's `model` (claude/opus/sonnet/haiku/fable → Claude; gpt-/sol/terra/luna/astra → codex; grok; gemini) (`src/routing.rs:184-253`).
- Streaming: Anthropic SSE passed through; non-stream aggregated for translated providers.
- Config `$LLMUX_CONFIG`, else `llmux.json` in the user's config folder; `remote.host/port/api_key` for a remote llmux.
- **sopen has no HTTP client crate** (`Cargo.toml:27-120`); tokio without `net`.
