---
title: sopen — undo history, a tree that keeps every step
type: spec
tags: [sopen, spec, xtools, editor, undo]
---

# 13 — Undo history: a tree that keeps every step

Status: planned (2026-12-01). Nothing here is built. It replaces 12 §7.3 (E17) for xtools's text
editor, unit by unit: each unit of §10 names the rows of 12 (and 07) it rewrites when it lands, and
until then those rows stand. The hex editor's undo (07 §11) is unchanged.

Source: owner message 29, item 1 (`xtools/ssot.md`, verbatim). Prior art: `research/undo-tree.md`
(Vim/Neovim, undotree, vim-mundo, Emacs undo-tree, vundo, Helix, Kakoune, vis, Zed, VS Code, Sublime,
JetBrains Local History; permalinks pinned 2026-12-01).

## 1. The contract

- **Nothing typed is ever lost from the history.** Every step the editor makes, from the moment the
  file is opened, stays reachable for as long as the history exists — no count limit, no byte limit,
  no step dropped by a Save, a Reload or a change on disk. Only the owner deletes history (§8).
- **The history is a tree.** The root is the file as first opened. A step is a node. Undoing to a
  node and then editing makes a new branch: the steps that were undone stay, as another branch.
- **Ctrl+Z all the way back, Redo all the way forward.** From any node, Undo repeated reaches the root;
  Redo repeated from the root, with no choice made, retraces exactly the path Undo came up (§4.1).
  After ten hours of editing, Ctrl+Z held reaches the file as opened, and Redo held returns to the
  last state.
- **At a branch point sopen asks** — on Undo and on Redo — without stopping a held key from going on
  and without taking a key that types (§4.2).
- **Leaves are numbered** in the order they were made: L1 is the first line of work, L2 the first
  branch made by undoing into L1's path and editing, and so on. The tree view (§5) shows them all and
  goes to any node.
- **The history outlives the editor** (§6): closing, a crash, a kill and the next day's open of the
  same file bring it back, as long as the file is read in the encoding and BOM the history was made in
  and is one of its states or is said to have changed outside.

Readings of message 29 (reversible; the owner may change them):
- "분기점에 도달하면 유저에게 물어줘" is read as: the Undo that lands on a branch point stops there and
  shows the question on the status row; the next Ctrl+Z goes on toward the root (the parent is always
  one node, so a modal would only slow "Ctrl+Z back to the start"). Ctrl+K then a digit, ← / →, or
  Z (the tree), or the window's buttons, answer it; every other key does what it always does. Redo at
  a branch point asks which branch, with a default.
- "10시간" sets the scale for the memory and persistence tests (§7), not a limit.
- "트리구조로 어떻게든 보여주고" is a tree view in cells and in the window (§5), one row model for both.
- "완벽하게 항상 모두 기록" keeps everything, the private parts too: §6's last bullet says what that
  means on disk.

## 2. Words

- **Node**: one undo step (Turbo C++ Group Undo's grouping, 12 §7.3: a typing run, a Backspace run,
  a paste, a block operation, a replace-all…), or the root.
- **Current**: the node the text is at now.
- **Branch point**: a node with two or more children.
- **Leaf**: a node with no children. Its number `L<n>` is given when the leaf's branch is started.
- **Redo child**: of each node, the child Redo goes to — the one last left by Undo, else the newest.
- **Saved**: a node the file on disk equalled after a Save landed; numbered `S<n>` in save order.
- **Original k**: the file's bytes as read the k-th time in this history (k = 1 at its first F4); a
  re-read or a change found outside adds k + 1 (§3, §6).
- **Session**: one editor open on the file, from F4 to its close; a history holds many (§6).

## 3. The model

- An arena of nodes in creation order (the node id is the chronological order, as vis's `seq`,
  Kakoune's history id, Helix's index). Each node: parent, children (creation order), redo child,
  wall-clock time, its changes (the existing `Change{at, removed, inserted}` pieces — a two-way span
  swap, as vis), the caret and range before and after (E41), leaf number, save number.
- **Pieces never die.** Removed text stays in an original or an add buffer, so a node costs piece
  references, never copied text (12 §7.1).
- **A node is sealed** once current leaves it or it gains a child: Group Undo extends only the
  current node while it is a leaf (12 §7.3's run ends on Undo, Redo and Save already).
- **A re-read is a node, not a reset — from UH-keep on.** Reload, Ctrl/⌘+R, E30's re-read of a clean
  editor (12 §9.4) and a Restore keep every earlier original and add original k + 1: the node's
  removed pieces are the whole current text, its inserted piece the whole new original. The status row
  says `read again — Ctrl+Z goes back to before it`, not `undo history cleared`.
  - **Until UH-keep lands, 12 §7.3's reset stands** (UH-tree keeps it): today's buffer holds one
    original (`Buffer.original`, `src/edit/buffer.rs:347`), serves and accepts the pieces of no other
    k (`run` and `holds`, `buffer.rs:535`, `:554`), and refuses them on a restore (`buffer.rs:422`);
    12 §9.5's generation names one k. A document holding pieces of two originals must first be
    writable — UH-keep's `original-<k>` files and ORIGINAL records (§6) — or a crash after an undo
    across a re-read loses it.
  - A re-read keeps the encoding: it is fixed while editing (12 §7.2), and `Buffer::reread` takes an
    original of the same encoding (`buffer.rs:469`). Across sessions §6's attach rule checks it.
- **A Save is not a node.** It marks the current node saved (`S<n>`), as today's stack is marked
  saved (12 §9.3). Undoing past a Save makes the document unsaved; reaching any saved node whose bytes
  the file still has makes it saved.
- **Every move between two nodes** walks through their lowest common ancestor: undo up, redo down,
  setting the redo child of each node on the way down (Helix `jump_to`, Kakoune `move_to`).

## 4. Keys and branch points

### 4.1 Undo and Redo

- **Undo** (Ctrl/⌘+Z, Alt+Backspace, Edit ▸ Undo; 12 §5.1): current → its parent; the parent's redo child
  becomes the node left. At the root: `nothing to undo — this is the file as first opened`.
- **Redo** (Ctrl/⌘+Shift+Z, Shift+Alt+Backspace, Edit ▸ Redo; 12 §5.1): current → its redo child. At a leaf:
  `nothing to redo — L<n> is the newest on this branch` and, when other leaves exist, `Ctrl+K Z or
  F10 E H shows L1–L<m>`.
- Because Undo writes the redo child on its way up, Undo ×N then Redo ×N is the identity, across any
  number of branch points.
- Under a legacy terminal Ctrl+Shift+Z arrives as Ctrl+Z, an Undo (12 §5.3, E7): Redo is then Edit ▸
  Redo, and Edit ▸ History's **Redo to this branch's leaf** (§4.3) goes all the way in one step.

### 4.2 The branch-point question

When Undo or Redo lands on a branch point, the status row becomes the question (a state of 12 §4's
status row, as `^K` is; it owns no key):

```
 branch · [1] L1 13:58  [2] L2 15:09  ▸[3] L4 · Ctrl+Z goes on · ^K 1-3 picks · ^K Z tree
```

- **Every key that is not an answer does what it always does**: a typed digit types it, Tab and
  Shift+Tab indent (E42), ← → move, Enter breaks the line — the question goes and the key acts. The
  first key of "분기점에서 직접 에디팅" edits, so the new branch starts there.
- **Undo landed here**: the next Ctrl+Z goes on to the parent (the default). A held Ctrl+Z never
  waits: each repeat is an Undo, and the question is replaced by the next one or by the root's line.
- **The answers go through Ctrl+K's arming** (12 §5.4), which already takes the next key with or
  without Ctrl and drops what it does not know:
  - Ctrl+K, then a digit `1`–`9` typed alone: that branch's leaf (the newest state on it). Typed
    alone, because with Ctrl held most digits arrive as F-keys (12 §5.3's hook);
  - Ctrl+K, then ← or →: the default (`▸`) moves;
  - Ctrl+K, then Z: the tree view (§5) on this node.
  - Today a digit, ← → and Z after Ctrl+K disarm and are dropped (`edit::arm::decide`,
    `src/edit/arm.rs:455-458`; `block_op`, `:493-507`), so no block command changes meaning. Not H —
    Ctrl+K H is Hide (`arm.rs:500`) — and not Tab, which after Ctrl+K is Indent (`arm.rs:454`).
- **Redo landed here**: the default is the redo child, marked `▸`; the next Redo takes it; Ctrl+K
  ← / → moves the default; Ctrl+K and a digit redoes into that branch at once.
- With no question showing, Ctrl+K and a digit or an arrow does nothing and says `no branch point
  here`; Ctrl+K Z opens the tree anywhere.
- **The window** shows the same question in its status row, each branch and `tree` a button; a click
  answers as Ctrl+K and its key would.
- At 80 columns the row is cut at its right; the tree has every branch.

### 4.3 Moving by time, by save, by branch point

Edit ▸ History (F10 E H; H is free in the Edit menu, `src/gui/edit/dialogs.rs:387-412`) holds every
command, so a terminal that cannot send a key loses nothing. None of these asks:
- **Earlier / Later** by one node in creation order (Vim `g-`/`g+`): reaches every node, branches
  included, without a choice. Keys: Ctrl+K - / Ctrl+K = (`+` on the same key) [추정 choice: free
  after Ctrl+K today, `arm.rs:493-507`].
- **Earlier / Later by time** (`Go back 10 min…`), **by save** (to the previous / next `S<n>`).
- **To the previous / next branch point** on the current path.
- **Redo to this branch's leaf**: Redo repeated along redo children to the leaf, in one step.
- **History…** (Ctrl+K Z): the tree view (§5).

## 5. The tree view

- **Where**: over the editor, as 12's dialogs are, full height; the text behind follows the bar
  (preview), and Esc puts it back where it was (vundo's default). Enter keeps the state under the bar.
- **Rows**: one row per maximal linear run of nodes, indented by branch depth, CP437 glyphs (the skin's
  box set), 80 columns:

```
 History — editor.rs   4 leaves · 1,912 steps · 09:02–19:14                F1
 ● start         09:02  the file as opened
 ├─ #1–#340        340 steps  09:02–10:31
 │  ├─ L1  #341–#902     562 steps  10:31–13:58  S2
 │  └─ #1203–#1260        58 steps  15:10–15:22
 │     ├─ L3  #1261–#1300  40 steps  15:22–15:40
 │     └─ L4  #1301–#1912 612 steps  15:41–19:14  ◄ now
 └─ L2  #903–#1202     300 steps  14:01–15:09  S3 · read again
```

- **Keys**: ↑/↓ the bar (the text previews it); → or Enter on a run opens it into one row per step
  (`#1262  typed "fn main"  15:22`); ← closes it; Home / End the root / the newest node; `L` a list of
  leaves only (L, last step, steps, time, saved), as Vim's `:undolist`; `S` / Shift+S the next /
  previous saved node; `D` the diff of the bar's node against the current text (below); `/` finds a
  step whose text holds a string; Enter keeps; Esc goes back.
- **`D`'s diff**: 08 has no diff view (a diff opens as text, 03 §6.2). Once 14's SC-diff lands, `D`
  opens its diff view (14 §4.1). Until then `D` writes the diff of the two texts to a `.diff` in the
  window's revision space and opens it read-only in the text viewer, highlighted as a diff — 03 §6.2's
  route for a git diff [추정: the diff made by this machine's `git diff --no-index` over two temporary
  files, or by sopen's own; UH-view decides].
- **Deep trees**: past 8 levels of indent the view re-roots at the bar with a breadcrumb
  (`start › #340 › #1260`).
- **Window**: the same rows, drawn in egui with the same glyphs; a click is the bar; a double click
  is Enter.

## 6. Persistence (UH-keep)

- **Where**: a folder of its own under the cache, beside the journals:
  `<cache>/.history/<host>/<sha256 of the real path>.<encoding>[-bom]/` — owner-only, created
  exclusively, never through a link (07 §3's rules), keyed by the host (`cache::host_key`, as 12 §9.5's
  journals), the file's real path (hashed, and written in full in the folder's `path` file, which the
  attach checks), and the encoding and BOM it is read in. The hashed name keeps every history its own
  folder: none sits inside another's, whatever the files are called.
  A file read in two encodings has two histories, each attached when the file is read in its own. It is **kept after a clean close**, which removes 12 §9.5's journal today, until the
  owner forgets it (§8).
- **What it holds**:
  - `original-<k>`: each original's bytes, written once, fsynced and named once — **never renamed
    over**. (12 §9.5 renames `original.tmp` over `original` at a re-read, so the old original's file
    is gone; here every one stays.)
  - `add-<s>-<n>`: session `s`'s add buffer in immutable chunks, as 12 §9.5's `add-<n>`.
  - `log`: append-only records `len · kind · payload · crc32c` —
    ORIGINAL (k, its file's name, length, SHA-256, encoding, BOM),
    NODE (id, parent, session, time, group, carets and ranges, changes as piece references: an
    original's k or a chunk's `(s, n)`, offset, length),
    SAVE (node, S-number, SHA-256, size, mtime),
    CURRENT (session, node, saved or not).
  - `save-<s>`: session `s`'s save intent (07 §3.1), as the journal's `save` today.
  - `session-<s>.lock`: 07 §3's lock (`cache::Locked`), held while session `s` lives, which tells a
    live session from a dead one (07 §3's Recovery). And `log.lock`, a second lock of the same kind,
    held for one append only.
- **One copy of each original.** With UH-keep the text journal of 12 §9.5 lives in this folder: its
  `original` and `add-<n>` are the history's `original-<k>` and `add-<s>-<n>`, its generations are
  the log's CURRENT records, and no text journal folder of its own is made. So an original is on disk
  once, whatever the sessions, and the cost is 12 §9.5's — the file's size — once per original kept.
- **Durable before named.** An ORIGINAL is appended only once its file and the folder are fsynced; a
  NODE only once every chunk it names is; a CURRENT only after its node's NODE. Appends run at 12
  §9.5's cadence (at most 250 ms after a change, at focus loss, at close, before a Save), each under
  `log.lock`: the appender takes it, reads what other sessions appended since its last read, appends
  its own records, fsyncs and lets it go. Node ids are given there, in log order, so two sessions'
  nodes never share an id.
- **A torn tail costs nothing after it.** A crash during an append leaves a last record whose length
  or CRC fails. Replay stops there, and the next appender, under `log.lock`, cuts the log back to its
  last whole record before it writes, so no later record ever sits behind a torn one. A bad record
  that is not the last is no torn tail: the log is not used (below).
- **Two editors on one file** (two windows: 12 §9.2, ES-7) are two sessions of one history. Each
  reads the log at its F4, appends under `log.lock`, and sees the other's nodes as branches once it
  reads them (at its next append, and when the tree view opens). Their texts are not merged; each has
  its own current, and each Save is still checked against the file (12 §9.2). A kill of one leaves
  the other's records whole, and its own up to its last append.
- **Memory**: an original leaves memory once its file is durable and is read back — mapped — from
  its file when a node or the text on screen needs it; an add chunk likewise.
- **On open (attach)**, after F4's read:
  - **Encoding and BOM first**: the folder is the one keyed by the read's encoding and BOM, so a read
    in another encoding attaches that encoding's history (or starts one) and leaves the other folder
    as it is; the status row says so when another encoding's history exists —
    `editor.rs also has a history in UTF-16LE (BOM): F4 in that encoding attaches it` — and when that
    history has unsaved edits from a dead session, `editor.rs has unsaved edits from <date> in UTF-16LE
    (BOM): F4 in that encoding restores them`. Only a log that fails its checks (below) is renamed aside
    (`….history-aside-<stamp>`, never removed), with the line saying why.
  - Then the file's raw-bytes SHA-256 against the log's SAVE and ORIGINAL records:
    - **the last CURRENT of every dead session is a saved node** (or the root) that equals the file
      → the history attaches there, silently but for one line: `history: 1,912 steps, 4 leaves —
      Ctrl+K Z`. No recovery row;
    - **a dead session's last CURRENT is not a saved node** (a crash, a kill) → 12 §9.5's recovery
      row, Restore · Later · Discard. Restore makes that node current, its text rebuilt from the
      history alone, never from the file (12 §9.5's rule). Discard makes the saved node that equals
      the file current; **the nodes stay**, a branch the tree reaches. Later attaches at the file's
      node and offers the row again at the next F4;
    - equal to an older SAVE or ORIGINAL (a `git checkout`, a restore) → attaches there; the line
      says which (`at S2, 2026-11-30 14:02`);
    - equal to nothing → attaches, and a node `changed outside sopen` (the new bytes as original
      k + 1) is added as a child of the last saved node, so every older state stays reachable.
  - **A log that fails its checks** — its version, a bad record before its last, an ORIGINAL whose file
    is missing or whose hash fails, a folder not the owner's — is not used: the folder is kept aside as above,
    and the status row says why.
- **Discard** — the close prompt's or the recovery row's — drops the unsaved state as current and
  keeps every node: it appends a CURRENT at the file's saved node. Nothing in the folder is removed.
- Remote files: the folder is local (under the cache, as the journal is), keyed by host and path.
- **What it keeps** (reading of "항상 모두 기록", reversible): every edited file's originals and every
  typed or pasted byte — a secret typed and then deleted too — stay in the cache, owner-only, until
  the owner forgets the history (§8); every re-read and every change found outside keeps another
  whole copy of the file. A rename or a move of the file is not followed: its history stays under the
  old path, and the file under its new name starts a new one.

## 7. Memory and scale

- No step is dropped for memory. Node headers stay in memory; a node's changes may be dropped from
  memory once its NODE record is durable in the log, and read back from the log when Undo, Redo or the
  view needs them. Nothing leaves memory without a durable copy: a log that cannot be written (no
  room) keeps everything in memory and says `NOT kept on disk` (12 §9.5's row).
- **The budget counts originals**: every original but the one the text on screen reads (12 §7.4
  holds that one) counts against the history's memory while it is in memory; §6 lets it go once its
  file is durable.
- **Measured, not guessed**, in two steps:
  - UH-tree, in memory: a synthetic session of 200,000 nodes in many branches (≈ ten hours of typing,
    grouped) keeps Undo and Redo of one step under 1 ms and a jump between any two leaves under
    100 ms (§3's walk through the common ancestor).
  - UH-keep, with the log: the same session plus ten re-reads of a 16 MiB file opens its history
    under 1 s and keeps the editor's resident memory for history — originals counted — under
    64 MiB. The eviction above exists only if this measurement needs it.

## 8. Forgetting

- Edit ▸ History ▸ **Forget history…**: a confirmation names the file, the steps, leaves and
  originals it removes, the room they take on disk, and that the current text stays; then the folder
  is removed and the root becomes the current text. Kept-aside folders of the file and its histories in
  other encodings (§6) are listed
  in the same confirmation, each with a check box.
- Nothing else removes history: not a Save, a Reload, a change on disk, a close, a crash, a Discard,
  nor a size.

## 9. Acceptance (each a test or a receipt)

Model rows are tests on the buffer and its history API, with no screen; screen rows drive the editor's
keys in the browser kit and in cells. The unit that brings each row is in brackets.

- UH-1 [UH-tree] (model) Undo ×N then Redo ×N over a history with 3 branch points returns
  byte-identical text and caret at every step.
- UH-2 [UH-tree] (model) Edit, undo halfway, edit: two leaves L1, L2 exist; moving to L1 and to L2
  gives each one's text.
- UH-3 [UH-ask] (screen) Undo landing on a branch point shows the question; the next Ctrl+Z goes on;
  Ctrl+K 2 goes to L2's leaf; Ctrl+K Z asks for the tree on that node (before UH-view: the status row
  says `the tree view comes with UH-view` and nothing moves); a held Ctrl+Z (key repeat) from
  L4 reaches the root without stopping. With the question up, a typed `2`, Tab, ← and Enter type,
  indent and move as anywhere (E42), and Ctrl+K B, Ctrl+K K and Ctrl+K H mark and hide a block as
  ever.
- UH-4 [UH-tree, UH-ask] (model) Redo at a branch point takes the redo child; choosing another child
  and Redo takes it. (screen) Ctrl+K → then Redo does the same through the question.
- UH-5 [UH-tree, UH-ask] (model) Earlier/Later by node visit every node exactly once in creation
  order. (screen) The Edit ▸ History items reach them; Redo to this branch's leaf from the root of a
  branch reaches its leaf in one step.
- UH-6 [UH-keep] (model) Reload and E30's re-read are nodes: Undo after them gives the text before.
  Undo across a re-read, kill, reopen → Restore gives that text (pieces of two originals, both named).
- UH-7 [UH-keep] (screen) Close clean, reopen: the history is back (`history: … steps`) and no
  recovery row; kill -9 mid-typing, reopen: the row; Restore → the node as it was at the last
  append; Discard → the file's saved node current and the unsaved nodes still in the tree.
- UH-8 [UH-keep] (model) The file changed outside between sessions: reopen adds `changed outside
  sopen`; every earlier leaf is still reachable.
- UH-9 [UH-tree, UH-keep] (model) §7's two measurements (timed tests, `--ignored` in CI, with a
  receipt): UH-tree's 1 ms step and 100 ms jump; UH-keep's 1 s open and 64 MiB, originals counted.
- UH-10 [UH-keep] (model) Forget history removes the folder and nothing else.
- UH-11 [UH-view] (screen) The tree view lists L1–L<n>; TUI and window draw the same rows (a cells
  capture and a screenshot); Enter keeps, Esc goes back.
- UH-12 [UH-keep] (model) Two sessions on one file append alternately: each reads the other's nodes
  at its next append and every id is unique; a kill of one keeps the other's records; a record cut in
  half at the tail (a test hook) is cut back by the next append, and no record after it is lost.
- UH-13 [UH-keep] (model) A history made in UTF-16LE with a BOM, the file then read as UTF-8 → a
  UTF-8 history starts beside it, the UTF-16LE folder untouched, the line names it; F4 again in
  UTF-16LE (BOM) → the first history attaches with every node. A log with a bad CRC before any record
  → kept aside, the line says why.
- UH-14 [UH-view] (screen) `D` before SC-diff → a `.diff` read-only in the text viewer; with SC-diff
  → its diff view.

## 10. Work units (sizes [추정] until measured)

Each unit's PR rewrites the rows of 12 (and 07) it names, as 12 §16 does.

| ID | Scope | Rewrites when it lands | Depends |
|---|---|---|---|
| UH-tree | §3–§4.1 without the re-read node: the arena in `src/edit/buffer.rs` replacing `undo` / `redo` (`buffer.rs:354-355`) and `UNDO_STEPS` (`:36`); redo child; moves through the common ancestor; earlier / later by node as an API; Save marks; no step limit; 12 §7.3's re-read reset kept until UH-keep; UH-1, UH-2, UH-4's and UH-5's model rows, UH-9's first measurement | 12 §7.3's "one stack" and "at most 100,000 steps" rows; E17's bound; EB-5's "100,001 single steps → the first one is gone" | ED-new (closed, #219) |
| UH-ask | §4.2–§4.3: the question in both backends; Ctrl+K and a digit, ← / →, Z, - and = in `edit::arm::decide`; earlier / later by time, by save, by branch point; Redo to this branch's leaf; Edit ▸ History (H); UH-3, UH-4's and UH-5's screen rows | 12 §4's Edit menu line; §5.1's Ctrl+K row; EK-1's Ctrl+K item; E7's Redo hint (it names Edit ▸ History too) | UH-tree |
| UH-view | §5: the tree view in cells and in the window, its preview, leaf list, find; Ctrl+K Z and the window's tree button opening it on the node; `D` by the `.diff` route, then by SC-diff's view; UH-11, UH-14, and UH-3's tree half (Ctrl+K Z at a branch point opens the tree with the bar on that node) | — (new screens) | UH-ask; 14's SC-diff for `D`'s diff view |
| UH-keep | §3's re-read as a node and §6–§8: the history folder (`original-<k>`, `add-<s>-<n>`, the log, `save-<s>`, the session locks and `log.lock`); the text journal moved into it; attach on open with the encoding and BOM check and the folder kept aside; the recovery row by the last CURRENT; Discard keeping the nodes; two sessions; the torn tail; originals mapped; forget; UH-6–UH-8, UH-9's second measurement, UH-10, UH-12, UH-13 | 12 §7.3's re-read row; §9.4's clean re-read line (`undo history cleared — the file was read again`); §9.5's re-read generation (`original.tmp` renamed over `original`), its "journal whose last generation is the file as last saved" row and its "One journal per editing session … removed when the editor closes with nothing unsaved, or on Discard" row; E17's "a re-read clears the stack"; E25; ES-3's re-read rows; ES-4's undo line; ES-5's "Discard deletes the journal"; the Tension on 07 §3 vs §9.5; 07 §3's Where and When it is removed, for kind `text` | UH-ask |
