---
title: sopen — history rewrite, edit at a commit, take out to live changes, conflicts
type: spec
tags: [sopen, spec, git, history, conflicts, llmux]
---

# 15 — History rewrite in place: edit at a commit, take out to live changes, and the conflicts

Status: planned (2026-12-01). Nothing here is built. It adds two history edits to 03 §7.8 and a
conflict step that a model can help with, and it changes one: `drop` gains a preflight and runs in
memory where it can (§5), so HR-chain rewrites 03 §7.8.1's `drop` row and the `--autostash` paragraph
under its table when it lands. 03 §7.8's other edits (reword, author, squash, fixup, move, edit,
split, fold, the planner) are unchanged and remain the by-hand route.

Source: owner message 29, items 4, 4.1, 4.2 (`xtools/ssot.md`, verbatim). Research:
`research/history-rewrite.md` (measured on git 2.56.1; jj, git-branchless, git-revise, Sapling,
GitButler, lazygit, git-absorb, Mergiraf, VS Code / JetBrains / Cursor AI merge, papers).

Readings of message 29 (reversible; the owner may change them):
- "이건 알아서 처리하도록해줘" is read as: the machine settles every conflict it can settle without
  losing anyone's change; where only losing one side settles it, a model proposes and the owner picks
  (per conflict, or every valid proposal at once); nothing moves until the owner's Enter.
- "기계적으로 처리할 수 없으면 … llmux를 통해서 모델에게" is read as: a model for content conflicts
  only, never committing, after a consent per repository (§6).

## 1. What the owner gets

- **Drop a middle commit**: already there — F8 on a commit (03 §7.8.1 `drop`); the planner (Cmd+E) for
  several. This spec adds the conflict step (§5) to it.
- **Edit a file as it was at a middle commit** (4.1): in a commit's file row menu, **Edit this file
  here…** opens the file as of that commit in xtools's editor; Save folds the change into that commit
  and rebuilds every commit above it, without stopping a rebase and without touching the working tree
  until the end.
- **Take a commit's changes out into live changes** (4.2): on a commit row or its file rows, **Take out
  to live changes…** with a file list — all, some or one. All: the commit goes. Some: the commit stays
  with the rest. The files on disk do not change; the taken changes become uncommitted changes to edit,
  commit or discard (03 §7.6).
- **Conflicts the machine can settle are settled; the rest are asked, per commit, before anything
  moves** — with "ask the model" through llmux for content conflicts (§6).

## 2. The engine: a rewrite in memory, checked before it lands

- For the changed commit X′ and each commit D above it (`rev-list --reverse --topo-order X..HEAD`):
  `git merge-tree --write-tree -z [-X<policy>] --merge-base=<D^> <P> <D>` then `commit-tree <tree> -p
  <P> [-S]` with D's author, author date and message bytes; the committer is the configured one and
  its date now, as 03 §7.8.2 has every rewritten commit get a new committer date. P starts at X′. An
  old→new map is kept.
- **Only a commit that became empty is removed**: one whose new tree equals P's tree while D's own
  tree differed from D^'s is removed and named. A commit that was empty already (D's tree equal to
  D^'s — 03 §7.8.2's message line amends such commits, `--allow-empty`) is kept, as `rebase` keeps it
  [추정: git's default for a commit that starts empty since 2.26].
- **This loop is the preflight**: it runs when the dialog opens and again on every choice, and names
  each conflict (the commit, the file, the type from merge-tree's messages) before anything moves.
  Measured: its trees equal a real `rebase -i` at every level (research E1–E3). The exit status is
  read, not only the conflict list.
- **X′'s tree** is built in a temporary index, `GIT_INDEX_FILE=$(git rev-parse --git-path
  sopen-edit.index)`, removed by a `trap … EXIT` in the same snippet, as 03 §8.2's files snapshot
  removes its own.
- **Landing** (research E6-B): backups first (03 §8.2: `heads/<b>` of every branch that moves —
  `detached` on a detached HEAD — and `worktree`); `read-tree -n -m OLD NEW` (a dry run: a dirty file in
  the way refuses here and nothing moves); one `update-ref -m 'sopen: <what>' --stdin` transaction with
  the old value of HEAD's branch — of HEAD itself when it is detached, as 03 §7.8 rewrites a detached
  HEAD too (`update HEAD <new> <old>`: a detached HEAD is no symbolic ref, so the line moves HEAD
  itself, *measured, git 2.56.1*) — and of every branch whose tip is in the range (the map moves
  each); then `read-tree -m -u OLD NEW` (4.1) or `reset --mixed NEW` (4.2, §4). Undo is 03 §8.3's
  (4.2's form: §4).
- **Checks, as 03 §7.8.2's**: commits of the range a remote-tracking branch already contains are named
  (`already on origin/main: 0c1d2e3, 9f8e7d6 — you will need to push with overwrite`); **only UTF-8 is
  rebuilt** — every commit the loop writes (X′ and each D′) is read as stored (`cat-file commit <c>`)
  and refused when it has an `encoding` header other than UTF-8 or bytes that are not UTF-8, naming
  it: `commit-tree` takes the message's bytes as they are and, under 03 §3.3's
  `i18n.commitEncoding=UTF-8`, writes no `encoding` header [추정], so such a message would be
  relabelled.
- **Refused**, with the reason: a merge commit in the range (as the planner); a range that is not
  ancestors of HEAD (HEAD's branch, or a detached HEAD, which the landing moves); a branch in the range checked out in another worktree; a path with a
  `filter` attribute (LFS, clean/smudge) in the files the rewrite changes; a commit to rebuild that is
  not UTF-8 (above); an operation in progress (03 §8.5); an index holding intent-to-add entries (the
  `worktree` backup's `stash create` refuses them, and 03 §8.2 runs no action whose backup failed:
  `stage or remove <path>'s intent-to-add entry first`).
- **A root X**: 4.1 makes X′ with no parent (`commit-tree T′` without `-p`); 4.2 takes chosen files
  out of it (all of them were added by X). Taking every file out of a root commit is refused — the
  commits above would have no parent — with `F8 drops it (rebase --root, 03 §7.8.1)`.
- **Signing**: `-S` when `commit.gpgSign` (or the branch's) says so — `commit-tree` does not read it.
- **Not copied**: notes, and the `post-rewrite` hook is not run (said in the confirmation).
- **Remote repositories**: the loop runs as one shell snippet on the host where git runs (03 §3.2).
- **Tiers by git version** (03 §2.4's detection), checked where git runs:
  - ≥ 2.43: everything here.
  - 2.40–2.42: the loop without `-X`: a content conflict has the model, by hand, or (4.2) keep the
    file in X; "my change wins" / "D wins" are not offered.
  - < 2.40: **Edit this file here…** and **Take out to live changes…** are refused with the reason
    (`needs git 2.40 on <host> (merge-tree --merge-base); it has <v> — 03's split and fold do this by
    hand`); drop keeps today's on-disk rebase without a preflight. No on-disk imitation of either is
    offered: holding the taken-out changes across a stopped rebase is the case the research did not
    verify below 2.56.1.
- **A landing cut short**: when the ref transaction has landed and the work-tree step (`read-tree -m -u`
  or `reset --mixed`) then fails, the status row says `history rewritten; the work tree was not
  updated: <git's line> — Undo puts both back` and the backups (taken first) make 03 §8.3's Undo restore
  the refs and the work tree; nothing is retried by itself.

## 3. Edit this file here… (4.1)

- **Where**: the file row menu of a commit's details (03 §6.3's menu), when the commit is HEAD or an
  ancestor of HEAD on the current branch (or the detached HEAD). **F4 keeps 12 §6.2's meaning** — the
  working file — on that row and in the viewer of a file at a revision. That viewer has no menu
  (`src/gui/browser/keys.rs` binds F10 in the list, the git panel, the tree and the editor only,
  `:589-590`, `:638-639`, `:674-675`, `:699`), so the action is reached from the file row.
- **Opens** `cat-file blob X:<path>` (the stored bytes) in xtools's editor, titled
  `<name> @ <short X>` with the badge `EDIT @X` (12 §4.1's badge, its own colour), the frame saying
  `saving folds into <short X> "<subject>"`.
- **Its history** — and with it its unsaved state, 12 §9.5's journal once 13's UH-keep has moved that
  into the history (13 §6) — is keyed by (repository, commit, path), not by the file's place:
  `<cache>/.history/<host>/<sha256 of top level, commit and path>.<encoding>[-bom]/`, 13 §6's folder in
  every other respect (its `path` file names the three). The bytes sit in the window's revision space (`<cache>/.revisions/<window>/<n>/<name>`,
  removed when the window closes, 03 §6.2–§6.3), whose folder the next window sweeps after a crash
  (`src/cache.rs:733-735`), and 12 §9.5 finds a journal only by F4 on the same path; neither could
  find these edits again.
  - After a crash, a kill or a closed window with the edit unsaved (its last CURRENT not a saved
    node, 13 §6), that commit's file row says `unsaved edit at <short X> — Restore · Discard`, the two
    its menu's first items (Enter keeps opening the row's diff, 03 §6.2). Restore opens the editor at
    X with the edits; Discard asks first, its prompt on Cancel (12 §9.6's focus rule), and drops the
    unsaved state as current, the nodes kept (13 §6).
  - A rewrite that lands marks the edit's node saved (13's SAVE) and renames the folder to X′'s key,
    so Edit this file here… on X′ goes on from it; nothing is removed (13 §8: only Forget history
    removes one).
- **Save** does not write a file in the work tree. It opens the **rewrite dialog**:

```
┌ Fold into a1b2c3d "parse: accept CRLF" ───────────────────────────────┐
│ src/parse.rs  +3 −1 at a1b2c3d                                        │
│ 4 commits above are rebuilt:                                          │
│  e4f5a6b tests: CRLF cases        clean                               │
│  0c1d2e3 parse: trim             ! src/parse.rs:42 changes your lines │
│      [pick one ▾]  each loses a change: Enter waits for your pick     │
│      ▾ My edit wins · 0c1d2e3 wins · Ask the model · Stop there (by hand)
│  9f8e7d6 docs                     clean                               │
│  77aa88b bump                     clean                               │
│ Already on origin/main: 0c1d2e3, 9f8e7d6 — push with overwrite after  │
│ Branches moved: main (77aa88b → …), side (e4f5a6b → …)                │
│ Backup: refs/sopen-backup/<stamp>/heads/main, …/heads/side, worktree  │
│ Commands: <exact list, 03 §8.1>                                       │
│                                  [Enter] Rewrite   [Esc] Back to edit │
└───────────────────────────────────────────────────────────────────────┘
```

- On Enter: the blob (`hash-object -w --no-filters`), X′'s tree in §2's temporary index (`read-tree
  X`, `update-index --cacheinfo`, `write-tree`), X′ = `commit-tree T′ -p X^` (none at a root) with X's
  author, author date and message; then §2's loop and landing. The editor then shows the file at X′
  (`@<short X′>`), clean.
- Esc returns to the editor with the edit kept, in its history (above).
- Several files of X: each Save is one rewrite; a later Save uses the X′ of the last one.

## 4. Take out to live changes… (4.2)

- **Where**: a commit row (all its files checked) and a commit's file row (that file checked).
- **The file list**: `diff-tree -r -z --name-status --no-renames X^1 X` (both names of a rename, as
  `split`). Space toggles; A all; N none.

```
┌ Take out to live changes · d406272 "X: a3,b5,new" ────────────────────┐
│ Space toggles · A all · N none                                        │
│ [x] M a.txt    +1 −1   ! 952f1e6 D1 changes the same lines (a.txt:3)  │
│ [ ] M b.txt    +1 −1                                                  │
│ [x] A new.txt  +3      ! 5613014 D4 edits this file (modify/delete)   │
│                                                                       │
│ d406272 stays with b.txt. 4 commits above are rebuilt.                │
│ Your files on disk do not change; live changes become a.txt, new.txt. │
│ Commits that build on what you take out:                              │
│  952f1e6 D1  a.txt:3   [Take it out too ▾]  → D1 becomes empty, removed
│  5613014 D4  new.txt   [Take it out too ▾]  → D4 becomes empty, removed
│     ▾ Take it out too · Keep this file in d406272 · Ask the model ·   │
│       Stop there (by hand)                                            │
│ Branches moved: main, side · Backup: heads/main, heads/side, worktree │
│                                   [Enter] Take out   [Esc] Cancel     │
└───────────────────────────────────────────────────────────────────────┘
```

- **X′**: in §2's temporary index, `read-tree X`, then for each chosen path its version from `X^`
  (`update-index --cacheinfo`) or `--force-remove` where X added it. All files chosen: X′ = X^ and X
  goes (refused at a root, §2).
- **Move semantics**: the work tree's bytes are kept exactly; only history changes; landing ends in
  `reset --mixed NEW`, so the taken changes are unstaged beside any change that was already there
  (research E4b, E5), and the files X added are **untracked**, as `split` leaves them (03 §7.8.1); an
  added file that `.gitignore` matches is untracked *and ignored*, so the dialog and the result line
  name it (`check-ignore` on X's added files), as 03 §7.8.1's split records the same trap.
  Not `-N` (research E4's intent-to-add): with such an entry in the index `stash create` refuses
  (`error: Entry 'new.txt' not uptodate. Cannot merge.`, *measured, git 2.56.1*), so every action of
  03 that writes a `worktree` backup — Discard, Reset hard, `fold`, an `--autostash` run, and this
  edit's own Undo — would be refused until the file was staged. Changes that were **staged** before
  become unstaged: the dialog says so, and offers "stash them first" (03 §7.6's `stash`).
- **Commits that build on what is taken out** conflict at their step; each has a choice, and **Take it
  out too is pre-filled**: every choice here loses nothing, because the work tree holds the old tip
  (research E4), so §5's rule of no pre-filled pick does not apply:
  - **Take it out too** (pre-filled): its dependent part leaves history as well (content: `-Xours`;
    other types: the new parent's version of that path); its hunks join the live changes; emptied →
    removed and named. Mechanical.
  - **Keep this file in X**: unchecks that file.
  - **Ask the model** (§6): a proposal for D without X's change, accepted per hunk.
  - **Stop there (by hand)**: the on-disk route (03 §7.8.2's planner) stopping at D.
- After it lands: edit, commit or Discard the live changes in the uncommitted row (03 §7.6, its own
  backups) — the owner's "편집하거나 … 버릴수도".
- **Undo** never touches the work tree: the group records the landing's mode (`moved_by` mixed, 03
  §8.2), so Undo is 03 §8.3's undo of a mixed `reset` — `reset --mixed OLD`, the files left as they
  are — and then the index as it was, read from the `worktree` backup's second parent, which keeps
  the index (03 §8.2): `read-tree <worktree>^2`. With nothing staged before, the mixed reset is all.
  *Measured, git 2.56.1*, on a fixture of E4's shape with one staged and one unstaged change: HEAD,
  the index's tree, the status and every file's bytes equal before and after. Edits made to the live
  changes after the landing stay, unstaged.
  - Not 03 §8.3's `worktree` row: it resets the work tree hard first (03 §8.3, "The order of a
    restore"), and with the mixed move after it the taken files were left at NEW's content and the
    added file deleted (*measured, git 2.56.1*); after a `-N` landing its own `stash create` was
    refused besides. HR-uncommit adds this index form to 03 §8.3 as a row of its own.

## 5. Conflicts in a rewrite (drop, 4.1, 4.2, and the planner's preflight)

| At commit D | Mechanical? | Choices offered |
|---|---|---|
| none | yes | — |
| content overlap | only by losing one side | ≥2.43: **My change wins** (`-Xours`) · **D wins** (`-Xtheirs`); any version: **Ask the model** · **Stop there (by hand)** |
| modify/delete, rename/delete, binary, mode, file/folder | no | keep one side per path · Stop there (by hand) — never sent to a model |

- **A choice that loses work is never pre-filled**, and Enter (Rewrite, Drop) is refused until each
  such conflict has a pick: `pick one for 0c1d2e3 at src/parse.rs:42 — Enter waits`. My change wins,
  D wins and keeping one side of a non-content conflict each lose a change. A choice that loses
  nothing — 4.2's Take it out too, a clean step — may be pre-filled.
- **Drop** (03 §7.8.1, F8) gains the same preflight: the confirmation lists the commits above that
  conflict and their choices; with none, it runs in memory as §2 instead of an on-disk rebase. In
  memory it needs no `--autostash`: it lands by `read-tree -m -u`, as 4.1 does, which keeps every
  unrelated change and refuses a dirty file in the way before anything moves. A drop that stops by
  hand, and a drop below 2.40, keep today's rebase.
- **Structured merge, optional**: when `mergiraf` is on the PATH where git runs, the loop passes it as a
  merge driver for the command only (`-c core.attributesFile=<a temporary file> -c
  merge.mergiraf.driver=…`), and the dialog counts the conflicts left after it. The temporary file
  holds the owner's own `core.attributesFile` lines first, then sopen's — `-c` replaces the setting,
  so the owner's global attributes would otherwise drop out for that command [추정]. Never bundled
  (GPL-3.0-only); off by a setting.
- The markers sopen shows are zdiff3; what it gives the model is diff3; markers are parsed by their
  exact labels (the commit ids merge-tree writes).

## 6. Ask the model (llmux)

- **Connection**: an HTTP client for `http://` only, to llmux's Anthropic endpoint `POST /v1/messages`
  (llmux `src/proxy/server.rs`; default `http://localhost:3456`, keyless from loopback), from the
  machine running sopen — also when git runs on a remote. Settings: `llmux.url` (default
  `http://localhost:3456`), `llmux.model` (default `opus` [추정 choice]), `llmux.timeout` (default
  60 s). The key, when one is needed, comes from `SOPEN_LLMUX_KEY` first, then `llmux.key` in the
  config (empty = none), so it need not sit in a file. No TLS stack is added; a remote llmux is
  reached through an ssh tunnel the owner sets up.
- **Consent**: the first Ask the model in a repository says what leaves the machine (the commit
  messages, the conflicting hunks with ~3 lines of context, the file names) and where to; the answer is
  remembered per repository (14 §2's per-repository state; Options can forget it).
- **What is sent, per conflicted commit**: D's message (its intent); what the rewrite does (4.1: the
  owner's edit as a diff; 4.2: "these changes leave history"; drop: "this commit is removed"); per
  conflict in each file: base, ours, theirs (diff3) with 3 lines around; files over 1 MiB are not sent
  (that conflict stays for a person). Non-content conflicts are never sent.
- **A request is bounded**: past `llmux.timeout` it is given up (`llmux did not answer in 60 s — resolve
  by hand or ask again`), and Esc stops it at once (`stopped — no proposal applied`); the other choices
  stay either way.
- **What comes back**: JSON — per conflict its replacement text, a short reason per file. sopen
  validates: one replacement per conflict, no marker lines, the spliced file has no conflict left;
  otherwise the proposal is shown as refused, with why.
- **The proposals view** (per conflicted commit, per conflict):

```
┌ Rewrite · conflicts at step 1/4 · 952f1e6 D1 "edits X line a3" ───────┐
│ a.txt · conflict 1 of 1                                               │
│  base   (D1^)        a3-X                                             │
│  ours   (new parent) a3-X-EDIT                                        │
│  theirs (D1)         a3-X-D1                                          │
│  proposal · llmux opus ────────────────────────────────────────────── │
│  a3-X-EDIT-D1                                                         │
│  why: D1 appended -D1 to the line X introduced; your edit …           │
│  [1] ours [2] theirs [3] both [4] proposal [5] by hand  (picked: —)   │
│ new.txt · modify/delete · not sent to the model: [keep D1's] [delete] │
│ [Accept every valid proposal]                                         │
│          [Apply picks → run the preflight again]   [Esc] back         │
└───────────────────────────────────────────────────────────────────────┘
```

  - A pick turns that conflict into a resolved blob in the loop's tree; the loop continues from that
    commit; nothing is written to refs until the whole rewrite is confirmed (§2's landing, with
    backups). Each pick can be changed until then. **The model never commits**; a proposal is never
    taken without a pick.
  - **Accept every valid proposal** picks the proposal for every conflict whose proposal passed the
    checks above, in one press, before the landing confirmation; conflicts without one keep waiting
    for a pick.
  - "by hand" opens the conflicted file (diff3 markers) in xtools's editor; its Save is the pick.
- **Failure**: llmux not running → `llmux is not reachable at <url> — start it, or resolve by hand`;
  the other choices stay.

## 7. Acceptance

- HR-1 The loop's trees equal a real `rebase -i` for: a non-overlapping edit at X (also across a
  rename above), drop X, drop X with `-Xours` (research E1–E3) — fixtures in `src/git/tests`, real git.
  A commit above X that was empty already is kept; one that becomes empty is removed and named. The
  rebuilt commits keep their author and author date; their committer date is the run's.
- HR-2 4.1 end to end: edit at X, Save, Rewrite → the branch's commits are X′ and the rebuilt ones,
  `side` moved, the work tree has the edit, an unrelated dirty file kept; a dirty file in the way →
  refused, nothing moved (E6). The same on a detached HEAD (HEAD moved, backup `detached`) and at a
  root X.
- HR-3 4.2 all files and some files: work-tree checksums equal before and after; status shows the taken
  changes, X's added files untracked; emptied dependents removed and named (E4, E5). After it, a
  Discard of a tracked file writes its `worktree` backup and runs. Every file of a root X → refused.
- HR-4 Each conflict choice of §5 on a fixture, one per type: content, modify/delete, rename/delete,
  binary, mode, file/folder. Enter refused while a choice that loses work has no pick; Take it out
  too pre-filled and Enter accepted.
- HR-5 Undo (03 §8.3) returns refs and work tree. [HR-chain] the primitive: a rewrite landed by §2's
  transaction on a fixture (a drop with its preflight) → Undo → every moved ref and the work tree as
  before. [HR-edit] after HR-2 → the same. [HR-uncommit] after HR-3 (§4's undo): with a staged and an
  unstaged change before the landing → HEAD, the index's tree, the status and every file's bytes equal
  to before; an edit made to a live change after the landing → still there, unstaged; Undo → Redo →
  Undo leaves the same (03 §8.3's promise; the undo's own group records the mixed move with the index
  form).
- HR-6 Model: a fake llmux (a local test server) returning a valid proposal, an invalid one (markers
  left), nothing (down), and no answer (the timeout line; Esc before it → the stop line) — each shown as
  §6 says; no request is made before consent; a non-content conflict is never in a request body;
  `SOPEN_LLMUX_KEY` set → its value in `x-api-key`, over the config's. Accept every valid proposal
  picks the valid ones only.
- HR-7 Tiers: with the detected version forced to 2.42 and to 2.39, the choices offered and the refusal
  line match §2.
- HR-8 Receipts: the TUI dialogs captured in cells; the window's in a screenshot.
- HR-9 A landing cut short (the work-tree step made to fail after the ref transaction): the status line
  of §2, and Undo restores refs and work tree. For a work-tree-updating landing (4.1's Edit this file
  here…, drop's in-memory run) the group's `worktree` item is chosen by default in 03 §8.3's restore,
  as `fold`'s, so its `reset --hard HEAD` runs before the refs move back; a Take out landing (4.2)
  keeps §4's mixed route even after a failed landing — `reset --mixed OLD` and the index from the
  `worktree` backup, never the hard reset, which would leave the taken files at NEW and delete an
  added one (§4).
- HR-10 Edit at X, kill sopen, open a new window → the commit's file row says `unsaved edit at <short
  X> — Restore · Discard`; Restore → the editor at X with the edits; Discard → the row gone, the
  nodes still in the history's tree. A rewrite that lands → the folder under X′'s key, its node
  saved.
- HR-11 Checks: a commit of the range with an ISO-8859-1 `encoding` header → refused, named; commits
  already on `origin/main` → the warning line.

## 8. Work units (sizes [추정])

| ID | Scope | Rewrites when it lands | Depends |
|---|---|---|---|
| HR-chain | §2: the loop, the map, removal of commits that became empty, the landing transaction (a detached HEAD too), backups, the checks, tiers, refusals, a root X; drop's preflight and in-memory run; HR-1, HR-5's primitive row, HR-7, HR-9, HR-11 | 03 §7.8.1's `drop` row and the `--autostash` paragraph under its table; 03 §7.8's intro line on 15 | — |
| HR-uncommit | §4: the dialog and its file list, X′, dependents' choices (no model yet), landing with `reset --mixed`, its undo (the mixed reset, then the index from the `worktree` backup); HR-3, HR-4, HR-5's HR-uncommit row | 03 §7.1's history-edits row and §7.8.1's table (the new id); 03 §8.2's `worktree` row (written before Take out) and §8.3's table (the index form); AGENTS.md's list of history edits | HR-chain |
| HR-edit | §3: Edit this file here… in the file row menu, the editor at a revision with its history keyed by (repository, commit, path), Save → the dialog, X′ from the blob, the folder moved to X′'s key; HR-2, HR-5's HR-edit row, HR-10 | 03 §6.3's file-row menu (the new item) | HR-chain, VE-look (the badge), 13's UH-keep (the history folder) |
| HR-model | §5's model choice and §6: the HTTP client, settings, the key, consent, the timeout and Esc, request/validation, the proposals view, Accept every valid proposal, by hand in the editor; HR-6 | — | HR-uncommit, HR-edit |
| HR-mergiraf | §5's optional structured merge, the owner's attributes kept | — | HR-chain |
