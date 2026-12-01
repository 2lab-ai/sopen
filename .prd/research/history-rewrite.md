---
title: sopen — editing and taking out middle commits, and their conflicts
type: research
tags: [sopen, git, history, conflicts, research]
---

Status: research note (2026-12-01) for owner message 29, item 4; input to 15-history-rewrite.md.

# Middle-commit edit and uncommit, and the conflicts after them

Measured on git 2.56.1 in throwaway repos (the fixture builder and the loops are not kept in the
repo); prior art read at pinned commits.

## Answer

- Both asks can be done **without stopping a rebase and without touching the working tree until the
  end**: replay the commits above the changed one in memory, one
  `git merge-tree --write-tree -z [-X<policy>] --merge-base=<D^> <P> <D>` plus one `commit-tree` per
  commit. The loop is both the preflight and the execution, and names the first conflict's commit and
  file before anything moves. Its trees equal a real `rebase -i` at every level (E1, E1b, E2, E3).
  The same merge call runs in merge-tree (`builtin/merge-tree.c:468`), replay (`replay.c:312`) and the
  sequencer (`sequencer.c:783`), git v2.56.1.
- **4.1 (edit a file as of commit X)**: mechanical when the edit overlaps no later commit's change.
  Overlap has only one-side-loses mechanical answers (`-Xours`: my edit wins, D loses its hunk;
  `-Xtheirs`: D wins, the edit survives only in X′) (E11) → model proposal through llmux, or the user.
  Non-content conflicts (modify/delete, rename, binary, mode) → the user only.
- **4.2 (take X's changes — all files or chosen ones — out into live changes)**: "move semantics":
  keep the working-tree bytes exactly, rewrite only history. Nothing can be lost (the work tree holds
  the old tip; E4 checksums equal). Conflicts appear only in later commits that build on what is taken
  out; each gets a listed, confirmed choice; "take its dependent part out too" is fully mechanical.
- **Not `git replay`**: experimental, prints nothing on conflict (exit 1), moves the checked-out branch
  without updating the index (E8), floor 2.44.

## Measurements (git 2.56.1)

Repo: P0 → X (a.txt a3, b.txt b5, adds new.txt) → D1 (edits X's a3) → D2 (renames r.txt; `side` here)
→ D3 (b9) → D4 (edits new.txt).

| # | Test | Result |
|---|---|---|
| E1 | 4.1 non-overlapping edit at X: chain vs real `rebase -i` edit+amend | trees identical `~0..~5` |
| E1b | edit on r.txt, renamed later by D2 | identical; edit lands in r2.txt |
| E2 | drop X: chain vs `rebase -i` drop | chain: first conflict D1 (contents a.txt), then D4 (modify/delete new.txt); rebase stopped at D1 `UU a.txt` |
| E3 | drop X with `-Xours` | both stop at D4 (modify/delete); D3′ identical |
| E4 | 4.2 uncommit all of X, dependents carried out, CAS `update-ref`, `reset --mixed -N N` | work-tree checksums identical; history P0, D2′, D3′ (D1, D4 emptied, removed); status ` M a`, ` M b`, ` A new` (intent-to-add); a prior local edit kept |
| E4b | 4.2 landing with plain `reset --mixed NEW` (no `-N`), measured while writing 15 §4 | added files untracked (as split leaves them); work-tree bytes equal; Undo = `reset --mixed OLD` + `read-tree <worktree>^2` → HEAD, index tree, status, bytes as before |
| E5 | 4.2 partial: only b.txt | every step clean; X′ keeps a.txt, new.txt |
| E6-A | land 4.1 on a dirty tree: `update-ref` then `reset --keep N` | fails: ref already at N, reset does nothing, a.txt stale |
| E6-B | `read-tree -n -m OLD N` (dry run), one `update-ref --stdin` CAS transaction (main + side), `read-tree -m -u OLD N` | works: edit in a.txt, unrelated dirty b.txt kept, side moved; dirty a.txt → dry run refuses, nothing moves |
| E7 | `reset --keep N` with the edited file dirty | refuses, HEAD unchanged |
| E8 | `git replay --onto D3^ D3..main` with main checked out | main moved, index not updated (`M  b.txt` staged); conflict: exit 1, empty output |
| E9 | merge-tree with `merge.conflictStyle=diff3/zdiff3` | honoured; marker labels are commit ids |
| E10 | merge driver per command (`-c core.attributesFile=… -c merge.<d>.driver=…`) | merge-tree runs it, user config untouched |
| E11 | 4.1 edit to X's a3 that D1 also changes | none: stops at D1; `-Xours`: tip `a3-X-EDIT` (D1's change lost); `-Xtheirs`: tip `a3-X-D1` |

## git floors

merge-tree `--write-tree` 2.38 · `--merge-base` 2.40 (trees as base 2.45) · `-X` 2.43 · `--quiet` 2.50 ·
replay 2.44 · zdiff3 2.35 · ort default 2.34 · `--update-refs` 2.38 · `commit-tree` ignores
`commit.gpgSign` (pass `-S`). sopen's floor is 2.20 → tiers: ≥2.43 everything; 2.40–2.42 chain without
`-X`; <2.40 the planner route (4.1 = `fold`, 4.2 = `edit` + `reset --mixed X^ -- <F>` + amend +
Continue, as `split`).

## Prior art (pinned)

| System | Edit a middle commit | Take changes out to the work tree | Conflicts |
|---|---|---|---|
| jj | `jj diffedit -r X`, `jj squash --into`; descendants auto-rebased | `jj squash --from X --into @ [paths]` (move semantics) | first-class, stored in commits; never stops |
| git-branchless | `git amend` with in-memory restack | — | in-memory; `--merge` falls back to on-disk |
| git-revise | staged changes into a target commit in memory | — | `merge-file -p`, reads rerere cache, opens conflicts in the editor in memory |
| Sapling | `sl amend` restacks; `amend --to` | `sl uncommit [files]` | `sl absorb` leaves ambiguous hunks in the work tree |
| GitButler | drag a file into a commit | Undo a middle commit; Uncommit one file | never stops; conflicted commits stored auto-resolved "ours" + sides; AI resolution |
| lazygit | Shift+A amend old commit (fixup + rebase) | custom patch → "Move patch out into index" (`apply --index --3way --reverse`, amend, continue, re-apply) | on disk |
| git-absorb | fixup! commits for staged hunks by commutation | — | hunks that commute everywhere stay staged |

Structured merge: **Mergiraf** (41 languages incl. Rust, TS, Go, Python, Java, C/C++, JSON, YAML, TOML;
GPL-3.0-only; merge driver or `mergiraf solve`) — optional external tool, never bundled; Spork (Java,
MIT), jDime (Java, LGPL-2.1), IntelliMerge (Java, MIT, inactive). rerere acts only on on-disk merges.

Model resolution: VS Code 1.105 (experimental, Copilot, agentic; accept or adjust then stage);
JetBrains AI "Merge with AI" (result in the centre pane, Apply, Revert lines); Cursor 1.2 ("Resolve in
Chat"); **GitButler** (per conflicted commit: commit message, new parent's title, per file each
conflict's ours/base/theirs with 3 lines of context, sentinel marker labels, files > 1 MiB not sent,
non-content conflicts never sent; model returns JSON per-hunk replacements + reasoning; UI picks per
conflict: ours / theirs / both / by hand / AI suggestion; picks applied together as one undoable step;
FSL-1.1-MIT — reuse the idea, not the text). Papers: MergeBERT 63–68% (FSE 2022), DeepMerge 37% (78% on
≤3 lines), GitGoodBench GPT-4o 21% on git tasks (2025), LLMs fail on large inputs (2026), program
analysis + LLM beats LLM alone (Rover 2026). → a model proposes, a person accepts per hunk; it never
commits and never sees non-content conflicts.

## Recommended sequences

**4.1** (X an ancestor of HEAD; no merges in the range):
1. `cat-file blob X:<p>` into 03 §6.3's cache, opened editable. On save: `hash-object -w --no-filters`;
   temp index (`GIT_INDEX_FILE=$(git rev-parse --git-path sopen-edit.index)`) `read-tree X`,
   `update-index --cacheinfo <mode>,<blob>,<p>`, `write-tree` → T′; `commit-tree T′ -p X^ [-S]` with X's
   author and message → X′.
2. For each D in `rev-list --reverse --topo-order X..HEAD`: `merge-tree --write-tree -z [-X…]
   --merge-base=D^ P D`, `commit-tree <tree> -p P [-S]` with D's author/message; old→new map; an emptied
   commit is removed and named.
3. Land (E6-B): backups (`heads/<b>` for every moved branch, `worktree`); `read-tree -n -m OLD N`; one
   `update-ref -m 'sopen: …' --stdin` CAS transaction for HEAD's branch and every branch in the range;
   `read-tree -m -u OLD N`.

**4.2**:
1. Files: `diff-tree -r -z --name-status --no-renames X^1 X`.
2. X′ for chosen F in a temp index: `read-tree X`; per p in F `update-index --cacheinfo` from `X^:p`
   or `--force-remove` (added by X). All files → X′ = X^, X disappears.
3. Replay above as 4.1.
4. Land: backups (`heads/<b>`, `worktree`); CAS transaction; `reset --mixed -N N` (work tree untouched;
   added files `A`). Prior staged changes become unstaged — say so, or refuse while anything is staged.
5. Dependents (commits that conflict at their step), each with a choice: take its dependent part out
   too (`-Xours` for content; other types keep the new parent's path) — mechanical; keep that file in
   X; ask the model; stop and resolve by hand (planner).
6. After landing: edit, commit or Discard through the uncommitted row (§7.6).

**Model call**: from the machine running sopen (llmux `localhost:3456`, keyless from loopback), even
when git is remote; consent once per repository (content leaves the machine); per call the commit's
message and the intent (4.1 the edit's diff, 4.2 "these changes leave history"); per conflict
ours/base/theirs + ~3 lines; per-file cap 1 MiB; JSON answer (`hunks[i].resolvedContent`, `reasoning`)
validated (one replacement per hunk, no marker lines); diff3 to the model, zdiff3 to people; parse
markers by exact labels.

## Unverified / could break

jj squash content claim (inferred); GitButler undo semantics; JetBrains/Cursor wording via a summariser;
behaviour below 2.56.1 from release notes; `-X` on binary/rename/mode untested (modify/delete only);
<2.43 per-hunk `merge-file --ours` untested; LFS / clean-filtered paths (refuse when `check-attr filter`
is set); the chain copies no notes and runs no `post-rewrite` (`git hook run post-rewrite` 2.36); a
clean rewrite can still break the build; a linked worktree with a moved branch checked out (CAS or
refuse); signing needs explicit `-S`; long ranges over ssh as one remote snippet.

Sources (git v2.56.1 `03b41523c576`, jj `8054d1e4209d`, git-branchless `425e7c52e375`, git-revise
`accaee404333`, Sapling `aa73cf736adc`, GitButler `cd0d7e35a7f0`, lazygit `4fc18b1872d4`, git-absorb
`debdcd28d9db`, Mergiraf `015107470334`, vscode-docs `d4293d9dff92`, llmux `e90c9e44ff6f`). The full
permalink list is not kept here; the spec cites the ones it relies on.
