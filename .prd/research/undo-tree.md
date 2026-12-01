---
title: sopen — undo tree, prior art for xtools's editor
type: research
tags: [sopen, xtools, editor, undo, research]
---

Status: research note (2026-12-01), input to 13 (12 §7.3's rewrite; owner message 29, item 1). sopen
lines cited here are as of main da21a49.

# Undo tree — prior art

Read-only survey, repos pinned at their HEAD on 2026-12-01 (permalinks below). **[unverified]** = not
checked; **[inference]** = inferred.

## Findings

1. No surveyed editor meets every part of message 29 (never lose a step, a 10-hour round trip, a tree
   with numbered leaves, asking at forks, a full tree view).
   - Vim/Neovim and Emacs undo-tree are closest (real tree, chronological traversal, persistence) but
     both drop history (Vim `undolevels` 1000, undo-tree byte limits) and refuse saved history when the
     file's hash differs.
   - Helix, Kakoune, vis keep an unbounded tree in memory; no persistence.
   - VS Code, Zed, Xi/Floem, Sublime are linear: a new edit discards the redo future.
   - JetBrains Local History is a linear timeline of snapshots, not an undo tree.
2. vis is the structural precedent: a piece-table editor whose undo tree stores span swaps
   (`Revision{change, next, prev, earlier, later, time, seq}`), with tree links and chronological links.
3. No editor found blocks Ctrl+Z with a question at a fork. Emacs undo-tree prints `Undo branch point!`
   and has `undo-tree-switch-branch` (prompt `Branch (0-%d, on %d): `, affects the next redo);
   vundo-popup shows the tree passively for 3 s during plain undo. (Search not exhaustive.)
4. No editor found persists undo while running or pages it out: Vim writes the undo file on file
   write; undo-tree on write and buffer kill; Sublime in its session.
5. A piece table makes "never drop history" cheap: removed text stays in the immutable original and the
   append-only add buffer, so a history log holding originals, add chunks and node records rebuilds any
   node without the file on disk — an external change can become a new node instead of invalidating
   history (Vim and undo-tree must refuse).
6. Today's sopen spec conflicts with message 29 in four places:
   - E17 / §7.3 "at most 100,000 steps … the oldest go" (`12-editor.md:513`, `:1088`; `buffer.rs:36`);
   - §7.3 "a re-read starts over … clear the stack" (`:520-521`), §9.5 "the old original's file is gone
     with the rename" (`:876-881`);
   - §9.5 the journal removed when the editor closes with nothing unsaved (`:941-942`);
   - §7.3 "one stack of edits" (`:508`).

## Comparison

| System | Model | Redo at a fork | Chronological | Tree view | Persistence | Bound | Invalidation |
|---|---|---|---|---|---|---|---|
| Vim | headers `uh_next/prev`, `uh_alt_next/prev`, seq, time, save_nr; whole lines | first alternative (newest, or last reached by `g-`/`:earlier`/`:undo N`) | `g-` `g+` `:earlier`/`:later` count/s/m/h/d/f | none; `:undolist` leaves | `undofile` on write; SHA-256 of lines | `undolevels` 1000 | hash mismatch → ignored; reload: whole buffer one step if ≤ `undoreload` lines, else cleared |
| Neovim | as Vim | as Vim | as Vim | 0.12 `:Undotree` (packadd), lanes, runs >3 folded, buffer follows cursor | as Vim, XDG undodir | 1000 | as Vim |
| undotree.vim / vim-mundo | views over `undotree()` | Vim's | J/K earlier/later; by write | vertical graph, one row per node; Enter jumps; diff; mundo `/` search, P replay | Vim's | — | — |
| Emacs undo-tree | node: previous, next (children), changesets, timestamp, branch index | `(nth branch next)`; new edit = child 0 | none found | `C-x u` vertical ASCII visualizer: ↑↓ undo/redo, ←→ branch, C-↑/↓ branch points, t, d, s | on write + kill, sha1; default on | 80/120/360 MB, oldest leaf first; `nil` "Emacs may crash" | sha1 mismatch → refuse |
| vundo | tree built from linear `buffer-undo-list` | `f` newest child | `l`/`r` saved nodes | horizontal ASCII/Unicode (`○ ● ─ │ ├ └`), q rolls back by default; popup mode 3 s | none | core limits | core |
| Helix | `Vec<Revision>` parent, last_child, Instant | `last_child` (set on commit and on undo → exact round trip) | Alt-u/U, `:earlier`/`:later` steps or time | none | none (PRs #5608, #9154 closed) | unbounded (doc says so) | reload diff appended |
| Kakoune | `Vector<HistoryNode>` parent, redo_child | redo_child (not set on plain undo) | `<c-k>`/`<c-j>` by id (since 2023.07.29; alt-u/U are now selection undo) | none; `%val{history}` | none | unbounded | reload diffed, `NoUndo` erases |
| vis | piece-table span swaps, tree + earlier/later links | `next` (newest or last traversed; no child list) | `g-` `g+` `:earlier`/`:later` | none | none | unbounded, 1 MiB blocks (mmap) | saving over mmapped original copies it to an unlinked temp |
| Zed | undo/redo stacks over CRDT | linear (`redo_stack.clear()`) | — | none (issue #17455 open) | none (#15097 open) | — | — |
| VS Code | per-resource past/future | linear (`pushElement` drops future) | Local History timeline (saves) | Timeline | closed-file undo in memory 20 MB, SHA-1 match; Local History 50 entries | — | SHA-1 differs → dropped |
| Sublime | linear [unverified] | — | `soft_undo` | none | in session (Build 4107) | ~2 MB/file (maintainer) | not restored if changed on disk (4213) |
| JetBrains Local History | linear revisions incl. outside changes | — | by time, labels | revisions + diff, "Revert Selected and Later Changes" | IDE system dir | 5 working days | cleared on new IDE version |

## Key evidence (pinned)

- Vim: branches/`:undolist` [undo.txt L130-161](https://github.com/vim/vim/blob/a38b52ee4e25bc70a1721fc9a47a6221784caf08/runtime/doc/undo.txt#L130-L161); "u and CTRL-R will not get you to all possible text states" [L242-243](https://github.com/vim/vim/blob/a38b52ee4e25bc70a1721fc9a47a6221784caf08/runtime/doc/undo.txt#L242-L243); new change after undo [undo.c L521-577](https://github.com/vim/vim/blob/a38b52ee4e25bc70a1721fc9a47a6221784caf08/src/undo.c#L521-L577); used branch made first [L2705-2735](https://github.com/vim/vim/blob/a38b52ee4e25bc70a1721fc9a47a6221784caf08/src/undo.c#L2705-L2735); trimming [L532-556](https://github.com/vim/vim/blob/a38b52ee4e25bc70a1721fc9a47a6221784caf08/src/undo.c#L532-L556); hash refusal [L2067-2081](https://github.com/vim/vim/blob/a38b52ee4e25bc70a1721fc9a47a6221784caf08/src/undo.c#L2067-L2081); reload [fileio.c L4744-4750, L4814-4822](https://github.com/vim/vim/blob/a38b52ee4e25bc70a1721fc9a47a6221784caf08/src/fileio.c#L4744-L4750).
- Neovim `:Undotree` rows/folding/follow [undotree.lua L194-263, L402-411](https://github.com/neovim/neovim/blob/697e9d1a401ed20521e21adbf98a5ab9ebc7c200/runtime/pack/dist/opt/nvim.undotree/lua/undotree.lua#L194-L232).
- undotree.vim markers `>num<` `{num}` `[num]` `s`/`S` [L57-98](https://github.com/mbbill/undotree/blob/6fa6b57cda8459e1e4b2ca34df702f55242f4e4d/autoload/undotree.vim#L57-L98); clear needs "YES" [L486-502](https://github.com/mbbill/undotree/blob/6fa6b57cda8459e1e4b2ca34df702f55242f4e4d/autoload/undotree.vim#L486-L502).
- Emacs undo-tree (GNU ELPA mirror v0.8.2): redo = most recent branch [L475-509](https://github.com/emacs-straight/undo-tree/blob/d8f72bbe7d3c3a2808986febd3bb1a46d4da7f51/undo-tree.el#L475-L509); branch-point notice [L2720-2737](https://github.com/emacs-straight/undo-tree/blob/d8f72bbe7d3c3a2808986febd3bb1a46d4da7f51/undo-tree.el#L2720-L2737); switch-branch prompt [L2941-2975](https://github.com/emacs-straight/undo-tree/blob/d8f72bbe7d3c3a2808986febd3bb1a46d4da7f51/undo-tree.el#L2941-L2975); limits [L779-795](https://github.com/emacs-straight/undo-tree/blob/d8f72bbe7d3c3a2808986febd3bb1a46d4da7f51/undo-tree.el#L779-L795); persistence [L3275, L3351, L3396-3398](https://github.com/emacs-straight/undo-tree/blob/d8f72bbe7d3c3a2808986febd3bb1a46d4da7f51/undo-tree.el#L3275).
- vundo glyphs and rollback default [L203-250](https://github.com/casouri/vundo/blob/21f12a71e415dce8959f8891398f7292807be79a/vundo.el#L203-L250); popup [vundo-popup.el L28-48](https://github.com/casouri/vundo/blob/21f12a71e415dce8959f8891398f7292807be79a/vundo-popup.el#L28-L32).
- Helix history design and unbounded note [history.rs L13-65](https://github.com/helix-editor/helix/blob/ffcec2edeb996a0169ca50e5d3e707cf1a1fb4b4/helix-core/src/history.rs#L13-L48); undo sets last_child [L137-156](https://github.com/helix-editor/helix/blob/ffcec2edeb996a0169ca50e5d3e707cf1a1fb4b4/helix-core/src/history.rs#L137-L156); LCA jumps [L213-225](https://github.com/helix-editor/helix/blob/ffcec2edeb996a0169ca50e5d3e707cf1a1fb4b4/helix-core/src/history.rs#L213-L225).
- Kakoune node/move_to [buffer.cc L291-404](https://github.com/mawww/kakoune/blob/45992271e91a4ba7b1b1826953259327c782ff6c/src/buffer.cc#L291-L305); key change [changelog L91-94](https://github.com/mawww/kakoune/blob/45992271e91a4ba7b1b1826953259327c782ff6c/doc/pages/changelog.asciidoc#L91-L94).
- vis span/change/revision [text.c L29-99, L259-287, L487-596](https://github.com/martanne/vis/blob/4f482fe5052d3b6b05480bd4ada19b2773e8a90b/text.c#L29-L59); mmap original on save [text-io.c L355-380](https://github.com/martanne/vis/blob/4f482fe5052d3b6b05480bd4ada19b2773e8a90b/text-io.c#L355-L380).
- Zed linear [text.rs L257-280](https://github.com/zed-industries/zed/blob/9a1128236c49bf49e3e866be655f129838ab6e7c/crates/text/src/text.rs#L257-L280); VS Code linear [undoRedoService.ts L284-293](https://github.com/microsoft/vscode/blob/1ce61b62ce5a4cc06017a39480be76abc08bcbb2/src/vs/platform/undoRedo/common/undoRedoService.ts#L284-L293).

## Recommendations for sopen

**(a) Model.** sopen's `Change{at, removed, inserted}` (`buffer.rs:296-364`) is already a two-way span
swap. Replace `undo: VecDeque` / `redo: Vec` with an arena of nodes: `parent`, `children` (creation
order), `redo_child` (set on commit, on undo, along every jump), `created` (wall clock), group, before/
after caret, `changes`, `leaf_no`, `save_no`. Invariants: a node is sealed once current leaves it or it
gains a child (Group Undo extends only the current childless leaf); pieces never die; a re-read keeps
original k and adds k+1 as one node (`removed = current pieces`, `inserted = Original(k+1)`); every jump
walks through the lowest common ancestor.

**(b) Forks.** Ctrl+Z → parent, sets `parent.redo_child = self`, so undo-to-start then redo-to-end is an
exact round trip. Arriving at a fork shows a bar (non-blocking): the next Ctrl+Z keeps undoing; a digit
jumps to that branch's leaf; Tab opens the tree there. Redo at a fork: the same bar, default =
`redo_child`, ←/→ or a digit picks another. Chronological commands (earlier/later by step, by time, by
save; to the previous/next fork) never ask.

**(c) Tree view in 80 columns.** One row per maximal linear run, indented by fork depth, CP437 glyphs;
Enter/→ expands a run into steps; ↑↓ move with live preview; Enter commits, Esc rolls back; `L` leaf
list; `S`/`s` saved states; `D` diff against now; `/` search. One row model for both backends.

```
 History — editor.rs   4 branches · 1,912 steps · 09:02–19:14        F1 help
 ● start      09:02  the file as read
 ├─ #1–#340        340 steps  09:02–10:31
 │  ├─ L1  #341–#902     562 steps  10:31–13:58  saved #2
 │  └─ #1203–#1260        58 steps  15:10–15:22
 │     ├─ L3  #1261–#1300  40 steps  15:22–15:40
 │     └─ L4  #1301–#1912 612 steps  15:41–19:14  ◄ now
 └─ L2  #903–#1202     300 steps  14:01–15:09  saved #3 · changed outside
```

**(d) Persistence.** Extend the E25 journal (already `original` + `add-<n>` chunks, fsynced): an
append-only `history` log (`len · kind · payload · crc32c`: NODE, OPEN, ORIGINAL, SAVE, CURRENT), replay
to the first bad record. Keep it after a clean close, keyed by host and real path. On open: raw-bytes
SHA-256 matches the last SAVE or an older SAVE → attach there; matches nothing → attach and append a
"changed outside sopen" node. Hash raw bytes, not decoded text.

**(e) Memory.** Keep every node header in memory; payloads only for the open leaf, steps near current and
an LRU budget; evicted payloads are re-read from the log. Never evict without a durable copy (ENOSPC →
keep in memory, "NOT kept on disk" row). Only the user deletes history ("Forget history…", confirmed).

## Tensions

- undo-tree auto-save: commentary says disabled, defcustom default is `t` (code wins).
- Sublime: session undo in Build 4075 per a maintainer vs 4107 in the public changelog.
- Unverified: Sublime strictly linear; JetBrains editor undo limit; VS Code undo not persisted across
  restart (inferred); Lapce on Floem editor-core; no editor blocking at forks (search not exhaustive);
  Vim losing undo since the last write on a crash (inferred).
