---
title: sopen — source control, VS Code's Git view in sopen
type: spec
tags: [sopen, spec, git, scm, staging]
---

# 14 — Source control: everything VS Code's Git view does

Status: planned (2026-12-01). Nothing here is built. It extends 03 (the git panel) and 12 §10 (git
from the editor). Each unit of §10 names the rows of 03, 04 and 12 it rewrites when it lands; until
then those rows stand.

Source: owner message 29, item 3 (`xtools/ssot.md`, verbatim): "vscode에서 git 폴더에서 변경점과
staged로 옮기고 해당 staged된 내역만 커밋할수 있고 … vscode에서 할수 있는 모든 기능이 다 들어가야함".
Index: VS Code 1.148.0's built-in git extension, commit `661626d0e72f97806550790a98fb87116c9db825`
(`extensions/git/package.json`, 183 commands, 105 settings), its merge-conflict extension (10
commands) and the core workbench's SCM, quick-diff and merge-editor actions the research lists —
`research/vscode-scm.md`. The parity target is VS Code's **behaviour** (what git runs, what the owner
can do), not its look; nothing is copied from its source.

## 1. The contract

- **A Source Control view**: the files that changed, in the groups VS Code shows — **Merge Changes**
  (conflicts), **Staged Changes**, **Changes**, and **Untracked** when separated — with a commit
  message box on top and the commit button. It is the git panel's uncommitted row given its own view:
  the git panel's title reads `Graph · Changes`, and a click or the panel menu's View item switches
  (in the editor's column too). The key is SC-view's to choose from 03 §9's free keys — Ctrl/⌘+G and
  Ctrl/⌘+Shift+G are taken (pin, and the panel over both sides / `editor.wide`, 03 §9.2, 12 E40).
- **Staging by file, by hunk and by line**: Space on a file stages or unstages it (as today); in the
  file's diff, a hunk or the selected lines stage, unstage or revert (§4). Commit commits the staged
  changes only, as `git commit` does.
- **Every VS Code git command has a sopen place** (§9's matrix): a key, a menu item, or a stated
  reason it does not apply to sopen (UI-only VS Code features such as "Close Repository") — the git
  extension's commands, the merge-conflict extension's and the core workbench's pieces alike.

## 2. The view

```
┌[SCM]─Graph──────────────────────────────── main ↑2 ↓1 ┐
│ Message (F7 commits on main)                          │
│ ┌───────────────────────────────────────────────────┐ │
│ │ parse: accept CRLF█                               │ │
│ └───────────────────────────────────────────────────┘ │
│ [ Commit ▾ ]                                          │
│ ▾ Merge Changes 1                                     │
│   ! src/conflict.rs                                   │
│ ▾ Staged Changes 2                                    │
│   M src/parse.rs                         +12 −3       │
│   A src/crlf.rs                          +40          │
│ ▾ Changes 3                                           │
│   M README.md                            +2 −1        │
│   D old.txt                                           │
│   U notes.md                                          │
└───────────────────────────────────────────────────────┘
```

- **Title**: the branch, ahead/behind its upstream (`↑2 ↓1`; Sync on Enter, §5.3), or `publish` when it
  has none.
- **Message box**: multi-line.
  - **F7 commits.** It is the box's one F-key, as F9 is the viewer's field's (04 §3 rule 4, which
    SC-view amends for it): it types nothing, it arrives in a legacy terminal — where Ctrl+Enter
    arrives as Enter, a new line [추정: xterm's legacy encoding sends Ctrl+Enter as CR] — and it is
    Commit already on the uncommitted row (03 §9.1, slot 7) and in the editor's Git tab (12 §6.3). No
    digit alias makes it: no Cmd/Ctrl+digit acts while a field has the keyboard (04 §3 rule 4). Ctrl/⌘+Enter
    commits too where it arrives as itself (the window, the kitty protocol); Commit ▾ always does.
  - ↑/↓ at its first/last position walk the message history (the last 50 messages committed in this
    repository); Alt+↑/↓ walk it from anywhere in the box (VS Code's forced form).
  - **Esc leaves the box and keeps the draft**: Esc is the innermost back-out key (03 §9.2), and a
    draft is work. One draft per repository is kept with the history in sopen's state, so it is
    there at the next open; the menu's **Clear message** empties the box.
  - A subject over 50 and a body line over 72 are marked (the owner's choice of lengths in Options);
    the commit template (`commit.template`) fills an empty box.
- **Commit ▾**: Commit (staged) · Commit (amend) · Commit all (stage all, then commit) · Commit & Push ·
  Commit & Sync (SC-remote adds it with Sync) · Commit empty · Clear message · and the options Signed
  off (`--signoff`), No verify (`--no-verify`), GPG sign (`-S`, default from git's config). Nothing
  staged: Commit offers to stage all first (VS Code's smart commit prompt; Options can make it always
  or never).
- **Groups**: each header has Stage all / Unstage all / Discard all (with its backup, 03 §8.2) and Open
  changes (the multi-file diff, §4.3). Untracked separate or mixed is an option.
- **File rows**: the status letter (M A D R C T U, `!` conflict), the path, `+n −m`; Space stage/unstage;
  Enter its diff (§4); F4 the file in the editor; F8 discard (backed up); menu: Open file, Open file at
  HEAD, Stage, Unstage, Discard, Add to .gitignore, Copy path, Reveal in the list.
- **During a merge, rebase or cherry-pick**: the button reads **Continue**; Abort is beside it (03
  §8.5's banner keys stay).
- **What is kept per repository**, in sopen's state folder (`SOPEN_STATE_DIR`'s place, AGENTS.md):
  the message history, the draft, and 15 §6's llmux consent. 03 §10.2's "sopen saves nothing for the
  panel" changes with SC-view.

## 3. Commands without a group

- **Undo last commit**: `reset --soft HEAD~` (root: `update-ref -d HEAD` and unstage), the old message
  back in the box; a merge commit asks first; backup `heads/<b>` (03 §8.2).
- **Stash staged** (`stash push -S`, git ≥ 2.35) and **Drop all stashes** (`stash clear`, after a
  confirmation and a backup of each entry) join 03 §7.5's stash actions.
- **Initialize repository** (`git init -b <default>`) where the folder is not a work tree; **Clone…**
  (`git clone --progress <url> <dir>`) from the list's menu.
- **Unsafe repository**: when detection reports "dubious ownership" (03 §2.1), the panel offers
  `config --global --add safe.directory <path>` after a confirmation.
- **Worktrees** (03 has none): list, create (`worktree add [-b <b>] <path> <commit-ish>`), open (the
  list goes there), remove (`worktree remove`). A dirty worktree is removed with `--force` only after a
  confirmation and once its backups are written — 03 §8.2's `worktree` (its tracked changes, `stash
  create` run in it) and `files` (its untracked and ignored files) — so the Backups list holds what
  the removal deleted. **Move changes to another worktree** (VS Code's Migrate Worktree Changes): in
  the source `stash push -u -m 'sopen: move to <dst>'`, in the destination `stash apply`; a conflict or
  an overlap puts the source back (`stash pop` there) and leaves the destination as it was; the stash
  entry is dropped only after both sides are as said; backups as 03 §8.2's `stash`.
- **Blame**: in the editor, Options ▸ Blame shows the current line's `author, date · subject` in the
  status row and, toggled, beside every line (`blame --incremental`); Enter on it opens the commit in the
  git panel.
- **File history** (VS Code's timeline): on a file, its commits (`log --follow -- <p>`), each opening
  its diff; select two to compare — 03 §4.6's path filter, given a menu entry on the file.

## 4. Diffs you can act on

### 4.1 The diff view

- A file's diff (Enter on a changed file, in this view or in 03's details) opens in a **diff view**, not
  as a read-only `.diff` text: unified, hunk headers as rows, the gutter showing old/new line numbers,
  added lines green and removed red on the skin's palette; Tab switches to side by side when the width
  allows (≥ 120 columns or the window).
- Which sides: Changes = index ↔ work tree; Staged = HEAD ↔ index; a commit's file = parent ↔ commit.

### 4.2 Hunk and line actions (VS Code's Stage Block / Stage Selection / Revert / Unstage Selected Ranges)

| Key (in the diff view) | Changes side | Staged side |
|---|---|---|
| `s` on a hunk | stage the hunk | — |
| `u` on a hunk | — | unstage the hunk |
| `r` on a hunk | revert the hunk in the work tree (confirmed, backed up as 03 §8.2's `files`) | — |
| Shift+↑/↓ then `s` / `u` / `r` | the selected lines only | the selected lines only |

- **How (VS Code's BLOB-STAGE, byte-exact)**: the new index text is built in memory from the index
  blob and the chosen lines of `git diff --no-color --no-ext-diff --no-textconv`, which shows the work
  tree in the index's form (*measured, git 2.56.1*: with `core.autocrlf=true` a CRLF work-tree file's
  diff lines end in LF, as its index blob does). Then `git hash-object -w --no-filters --stdin` — not
  `--path <p>`, which VS Code passes (`research/vscode-scm.md`, BLOB-STAGE) and which runs the path's
  clean conversion over text already in the index's form [추정: harmless for `eol`, not for a clean
  filter or a `working-tree-encoding`] — and `git update-index --cacheinfo <mode>,<sha>,<p>` (`--add`
  for a new file). No `git apply` of a hand-made patch.
- **Revert** is computed on the work-tree file's own bytes, against the index's text as the work tree
  would hold it (`cat-file --filters :<p>`: CRLF in that fixture, *measured, git 2.56.1*; its git
  floor [추정: 2.11] is SC-hunks' to check against 03 §2.4's 2.20), so a CRLF file stays CRLF; the
  file is backed up first (03 §8.2's `files`).
  - **In an open editor, Revert is one edit of the buffer** — one undo node — and is left unsaved:
    a Save starts only from a key meant as Save (12 §5.3), and the editor's other unsaved edits are
    never saved with it.
- Line endings, encodings and a file without a final newline are kept as bytes (12 §7.2's rules).
- A path with a `filter` attribute (`check-attr filter`: LFS, clean / smudge), a binary file, a
  submodule and a conflicted file offer only whole-file actions: the index of a filtered path holds
  the filter's output, not the lines the owner sees.

### 4.3 Open changes (several files)

The multi-file diff of a group or of a commit: one scrolling view, a header per file with its own
Stage / Unstage / Discard, the hunk keys of §4.2 inside.

### 4.4 The editor's gutter (VS Code's quick diff)

- xtools's editor marks changed lines in its gutter against the index (added `▌` green, modified `▌`
  yellow, deleted `▁` red under the line). Not blue: the editor's text area is blue (12 §4.1).
  Options ▸ Changes against: the index (default) or HEAD — VS Code's quick diff base switch.
- Search ▸ Next change / Previous change go between them, and Git ▸ Peek change (or a click on a mark)
  opens that hunk under the line with **Stage** and **Revert** (§4.2's actions; Revert one edit of
  the buffer, unsaved). Their keys are SC-gutter's to choose against 12 §5: VS Code's Alt+F5 /
  Alt+F3 do not all arrive in a terminal (Alt+F3 arrives as nothing, 12 §5.2).
- The editor's Git menu (12 §10) is switched on: Stage this file, Unstage, Commit…, Diff against the
  index, Show in Git, Stage selected lines, Revert selected lines, Blame.
  - **Stage selected lines** stages lines of the file as saved: the index never takes bytes the file
    does not hold. With unsaved edits the status row says so — `staged from editor.rs as saved; 3
    unsaved lines are not in it — save first to stage them`.
  - **Revert selected lines** is one edit of the buffer, unsaved, as Revert above.

## 5. Conflicts and merging

### 5.1 In the editor

- A conflicted file opens with each conflict marked, and above each a row **Accept current · Accept
  incoming · Accept both · Compare** (VS Code's merge-conflict CodeLens); Next/Previous conflict keys.
  In the editor each Accept — Accept all current / incoming in the menu too — is one edit of the
  buffer (an undo node), left unsaved. Saving a file with no markers left offers Mark resolved
  (`add`).
- From the Merge Changes group, Accept all current / incoming write the file without the editor:
  each first writes a `files` backup of the file as it is, as 03 §8.5's Take ours and Take theirs do.

### 5.2 The 3-way merge view

- From the Merge Changes group: base (stage :1), ours (:2) and theirs (:3) side by side over the result;
  per conflict Accept ours / theirs / both (ours first or theirs first) / Reset to base; for every
  conflict at once Accept all ours / all theirs / all both (VS Code's Accept All Combination); Reset
  result (the result back to git's merge of the three); Next unresolved; Tab shows or hides the base.
  **Complete merge** writes the result and stages it, after a `files` backup of the file as it was.
  "Ask the model" for a conflict is 15 §6's, offered here once HR-model has landed.

### 5.3 Remotes, as VS Code does them

- **Sync**: pull (merge, or rebase by option) then push, after a confirmation (option). **Publish
  branch**: push with `--set-upstream` to the one remote, or a choice. **Pull from…**, **Push to…**: a
  remote and a branch. **Force push** stays 03 §8.4's leased overwrite. **Push (follow tags)**
  (`--follow-tags`) and **Push tags** (`push --tags`) are SC-remote's: 03 §10.2 left them out.
- **Autofetch**: off by default; on, `fetch --progress --all --no-prune --no-prune-tags` every 180 s
  (option), quiet — both flags, so `fetch.prune` and `pruneTags` in the config never prune behind the
  owner's back, as 03 §7.7's Fetch passes them. **Fetch prune**: 03's prune option, with 03 §8.2's
  backup of what it prunes.

## 6. Settings (Options ▸ Git; the ones that change behaviour)

Smart commit (ask / always / never) · message lengths (50 / 72) · post-commit (none / push / sync) ·
untracked (mixed / separate / hidden) · autofetch (off / interval) · confirm sync · rebase when sync ·
always sign off · allow no-verify · branch protection (globs: Commit asks to commit to a new branch) ·
blame on/off · changes against (index / HEAD). Kept in sopen's config, per machine; the message
history, drafts and consent are per repository (§2).

## 7. Not in scope (VS Code UI with no meaning in sopen)

Close / reopen repository, open worktree in a new window, reveal in Explorer/Finder, Copilot commit
messages and co-author trailers, GitHub publishing (VS Code's `github` extension), VS Code's own editor
housekeeping commands. Each is listed in §9 with this reason.

## 8. Acceptance

- SC-1 Stage a hunk and two lines of another hunk of one file; Commit; the commit holds exactly those
  lines, the work tree keeps the rest (real git fixture, `git show` and `git diff` compared).
- SC-2 Unstage selected lines; revert a hunk (backup made; Undo puts it back). With the file open in
  the editor and another unsaved edit in it: Revert → one undo node, the buffer unsaved, the file on
  disk unchanged.
- SC-3 CRLF file, no final newline, CP949 file: §4.2 keeps their bytes. With `core.autocrlf=true` (an
  LF index, a CRLF work tree): a hunk staged, unstaged and reverted → the index blob LF, the work tree
  CRLF. A path with a `filter` attribute → whole-file actions only.
- SC-4 Commit ▾ variants each run their argv (fixture per variant); Undo last commit puts the message back.
- SC-5 Message history ↑/↓ and Alt+↑/↓; template fill; 50/72 marks. Esc → out of the box, the draft
  kept, there again after the window is reopened; Clear message → empty. F7 in the box under legacy
  encoding (`ESC [18~`) → a commit; Ctrl+7 there (Ctrl+/ under legacy, 12 §5.2) → no commit.
- SC-6 The editor's gutter marks match `git diff` for a fixture, the modified mark yellow; the peek
  stages a hunk; Stage selected lines with unsaved edits → only the saved lines in the index, and the
  line.
- SC-7 A conflict: Accept both in the editor (one undo node, unsaved); Accept all current from the
  group → a `files` backup first, Undo puts the file back; the 3-way view's Complete merge stages the
  result after its backup.
- SC-8 Sync and Publish on a fixture with a bare remote; autofetch off by default, and on it runs
  `--no-prune --no-prune-tags` with `fetch.prune=true` set (no ref pruned).
- SC-9 §9's matrix: every id of the git and merge-conflict manifests at the pinned commit, and every
  item of the research's core-workbench list, has a row with a sopen place or a reason (a script over
  the manifests and the list), and every place it names is built by a unit or shipped.
- SC-10 Receipts in cells and in the window for §2, §4.1, §4.4, §5.1, §5.2.
- SC-11 Remove a dirty worktree with `--force` → its `worktree` and `files` backups in the Backups list
  first, holding its tracked changes and untracked files.

## 9. Parity matrix (summary; the per-id table is SC-matrix's, the first SC unit)

SC-matrix decides, for each item of its index, the sopen place or the reason it does not apply, before
any other SC unit starts; a behaviour it finds missing here goes into a unit below (or a new one), and
the units after it are cut again from its table if it moves anything. Its index has three parts, all
in `research/vscode-scm.md`:
1. the git extension's manifest at the pinned commit — 183 ids;
2. the merge-conflict extension's manifest — 10 ids;
3. the core workbench's pieces the research lists ("Core workbench pieces the docs rely on": the SCM
   input, the action button, the status bar, the SCM view, quick diff, the diff-editor gutter, the
   3-way merge editor, the graph view, the timeline). The research says that list is not exhaustive;
   SC-matrix takes it as it is and says so.

The summary below is the starting point, not the decision.

| VS Code area (ids) | sopen today | This spec |
|---|---|---|
| 01 repository lifecycle (15) | refresh, log (03) | init, clone, safe.directory; UI-only rows out of scope |
| 02 resource groups (12) | stage all / unstage all, reset, clean (03 §7.6) | the groups' own Stage/Unstage/Discard all; Open changes (multi-diff) |
| 03 per-file (17) | stage, unstage, discard, diff (read-only), file at HEAD, F4 | Add to .gitignore, Copy path; the diff view |
| 04 partial staging (5) | **none** (03 §10.2 left it out) | §4.2 hunk and line stage/unstage/revert |
| 05 gutter quick diff (3) | none | §4.4 |
| 06 commit variants (21) | commit (staged), amend, no-verify | Commit all, signoff, empty, & Push, & Sync, Undo last commit, smart commit |
| 07 commit message (3) | message dialog | history, draft, template, lengths |
| 08 branches (18) | all (03 §7.1–§7.3) | — |
| 09 remotes (18) | fetch, prune, pull (merge/rebase/ff), push (+lease), remotes | Sync, Publish, Pull from…, Push to…, autofetch |
| 10 stash (19) | push (+untracked), apply, pop, drop, branch | Stash staged, Drop all, view as multi-diff |
| 11 tags (10) | create, delete, push, delete remote, move | Push (follow tags), Push tags (03 §10.2's row reopened, SC-remote) |
| 12 merge / rebase / cherry-pick (9) | all, with the banner | — |
| 13 conflicts / merge editor (4 + merge-conflict's 10) | ours / theirs / resolved / redo per file | §5.1 per conflict in the editor; §5.2 3-way view |
| 14 worktrees (13) | none | §3 |
| 15 graph (6) | sopen's graph is Git Graph's | — |
| 16 blame (2) | none | §3 |
| 17 timeline (6) | path filter (03 §4.6) | File history entry |
| 18 editor housekeeping (2) | — | out of scope (§7) |
| core workbench (research's list) | — | the rows below |

Core-workbench items this summary places now (SC-matrix confirms or moves each):
- the SCM input's Cmd/Ctrl+Enter, Up / Down history, Alt+Up / Down forced history, Esc → §2 (F7
  beside Ctrl/⌘+Enter; Esc keeps the draft, Clear message is the menu's — a reasoned difference);
- the action button's Commit / Continue / Publish / Sync and its dropdown → §2's button and Commit ▾;
- the status bar's branch, sync counts and blame item → §2's title and §3's blame;
- the SCM view's List / Tree and Collapse / Expand All → a reason: the groups list full paths, as 03
  §10.2 keeps a commit's files a list;
- quick diff's two bases ("Switch Quick Diff Base") and its peek's Stage / Revert → §4.4;
- the diff-editor gutter's Revert Block / Revert Selection → §4.2's `r`;
- the 3-way merge editor's per-conflict actions, Accept All Combination, Reset Result, its layouts
  and "show base", Complete Merge → §5.2;
- the graph view's Incoming / Outgoing nodes, reference picker and Load More → SC-matrix decides
  (03's graph has its own paging and filters, 03 §4.5–§4.6);
- the timeline's uncommitted entries → §3's file history.

## 10. Work units (sizes [추정])

| ID | Scope | Rewrites when it lands | Depends |
|---|---|---|---|
| SC-matrix | §9: the per-item table over the three parts of its index (each id or item a sopen place or a reason) and the script that checks every manifest id has a row and every core item of the research's list has one; anything missing assigned to a unit; SC-9 | — (14 §9's summary becomes its table) | — |
| SC-view | §2 without Sync: the view, groups, message box (F7, history, draft, Esc, Clear, template, lengths), Commit ▾ (staged, amend, all, & Push, empty, signed off, no verify, GPG), smart commit, Undo last commit, Continue/Abort, the per-repository state; SC-4, SC-5 | 03 §1's "nothing about the panel is saved"; 03 §7.6's closing note (the uncommitted row as the place VS Code's view would be); 03 §10.2's code-review row's reason; 04 §3 rule 4 (the box's F7, beside F9) | SC-matrix |
| SC-diff | §4.1, §4.3: the diff view (unified, side by side), multi-file diff | 03 §6.2 (a diff opens in the diff view, not as text); 12 §10's "Enter on a file row for its diff" | SC-view |
| SC-hunks | §4.2: hunk and line stage/unstage/revert (BLOB-STAGE with `--no-filters`), filter paths refused; SC-1–SC-3 | 03 §10.2's hunks row; 03 §7.6's `stage` row (hunks and lines) | SC-diff |
| SC-gutter | §4.4: the editor's change marks, the base switch, peek, the Git menu on — it takes 12's ED-git (E27), EG-1 and the border's status letter; SC-6 | 12 §2's "an inline diff gutter"; 12 §4's Git menu line; 12 §10's Git menu and status-letter rows; E27; EG-1; 12 §16's ED-git row; `.prd/xtools/loop.md`'s ED-units row | SC-hunks |
| SC-merge | §5.1, §5.2 with their backups; "Ask the model" there once HR-model (15) has landed; SC-7 | 12 §2's "a merge editor"; 03 §8.5's conflicted-files bullet (Accept all and the merge view beside Take ours / theirs) | SC-diff; 15's HR-model for "Ask the model" |
| SC-remote | §5.3 (autofetch with `--no-prune --no-prune-tags`, follow tags, push tags), §6's remote settings, Commit & Sync and post-commit sync; SC-8 | 03 §10.2's push row (`--tags`, `--follow-tags`) | SC-view |
| SC-more | §3: stash staged / drop all, init, clone, safe.directory, worktrees with their backups and move changes, blame, file history; SC-11 | 12 §2's "blame"; 03 §2.3's Refused and NotARepo lines (the offers) | SC-view |
