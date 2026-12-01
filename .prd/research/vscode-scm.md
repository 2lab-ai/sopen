---
title: sopen — VS Code's built-in Git and Source Control, command inventory
type: research
tags: [sopen, git, scm, vscode, research, reference]
---

# VS Code built-in Git / Source Control — command inventory for sopen parity

Status: research note (2026-12-01) for owner message 29, item 3; the index 14's SC-matrix uses.

**Pin:**
- **Release:** VS Code **1.148.0**, the GitHub releases-API `latest`, published 2026-11-25.
- **Commit:** **`661626d0e72f97806550790a98fb87116c9db825`**. The tag is lightweight.
- **Manifest:** https://github.com/microsoft/vscode/blob/661626d0e72f97806550790a98fb87116c9db825/extensions/git/package.json. Titles come from `package.nls.json` in the same folder.
- **Behaviour:** read from `extensions/git/src/{commands,git,repository,postCommitCommands,actionButton,statusbar,blame,quickDiffProvider}.ts` at the same commit. `c:NNNN` is the `@command` line in commands.ts.
- **Docs:** vscode-docs **`d4293d9dff92ac20e9efded4bb85fc2b0ed3d81a`**, i.e. `main` on 2026-12-01. The folder was last changed by `5726f743a4` "VS Code release 1.148"; `DateApproved` is 11/25/2026. Page form: `https://github.com/microsoft/vscode-docs/blob/d4293d9dff92ac20e9efded4bb85fc2b0ed3d81a/docs/sourcecontrol/<page>.md`.
  - Read in full: staging-commits, repos-remotes, history, branches-worktrees, merge-conflicts.
  - The overview was read through the rendered site.

**Counts (each checked by script):**
- **183** git-extension commands (unique ids). Every one is a row below.
  - Palette-visible / hidden: 116 / 67. It could be 114, because `openWorktree` and `openWorktreeInNewWindow` each have both a `>1` and a `false` palette entry.
- `commands.ts` has 192 `@command` registrations: 180 manifest ids plus 12 code-only ids. The 3 `git.api.*` ids are registered in api1.ts, so 180 + 3 = 183.
- 20 menu points · 9 submenus · 3 keybindings · **105** settings.
- Sibling built-ins: merge-conflict 10 · github 9 · git-base 1, each checked against its own manifest.
- Core-workbench SCM, merge-editor, quick-diff and graph actions are **not reconciled against an index**. They were found by grep.

**Where codes:**

| Code | Meaning |
|---|---|
| `P` / `P{x}` / `P-` | Command Palette: shown / shown only when x / hidden |
| `VT` | Source Control view "..." menu |
| `VT.bar` | Source Control view title-bar icon |
| `...>X` | submenu X in the "..." of both VT and RR. `AG-stash+` is the "+" submenu on the Stashes group |
| `RR` / `RC` / `RVT` | repository row menu / repository context menu / Repositories view title |
| `AG` / `AR` | Repositories view: artifact-group row / artifact row. `[branches,…]` names the group |
| `GH` / `FO` / `FI` | resource-group header / folder row / file row |
| `GT` / `GC` / `GR` | graph: title bar / commit context menu / ref-badge context menu |
| `ET` / `EC` / `EB` | editor: title bar / context menu / content (floating) button |
| `MD` | multi-diff per-file toolbar |
| `DGh` / `DGs` | diff-editor gutter toolbar: hunk / selection |
| `QD` | quick-diff peek title |
| `TL` | Timeline item context menu |
| `AB` / `AB-dd` | action button / its dropdown |
| `SB` | status bar |

Suffixes:
- `[mscu]`: which group the item appears in — Merge / Staged / Changes / Untracked.
- `.i`: inline icon.
- `(Alt)`: Alt-click variant.
- `(never)`: `when: false`.
- `{x}` / `{w#}`: residual `when` condition. The `w#` footnotes follow the tables.
- `en:e#`: non-default enablement.
- `kb`: keybinding; the Win/Linux key is given first, then the mac key.
- Plain words in the where column are literal: `click`, `blame hover`, `after-commit`.

**Operation macros** (exact argv and code location):

- **ADD**: `git add -A -- <paths>`, or `-u` when update is requested (git.ts:2022).
- **UNSTAGE**: `git reset -q HEAD -- <paths>`. If `git branch` prints nothing: `git rm --cached -r -- <paths>` (git.ts:2410; repository.ts:1370).
- **DISCARD**: a confirmation modal first (commands.ts:2274-2353). Then:
  - tracked files: `git checkout -q -- <paths>`, which restores from the index;
  - untracked or ignored files: moved to the OS Trash when `git.discardUntrackedChangesToTrash` is on. If that fails, a modal offers `git clean -f -q -- <paths>`;
  - submodules: `git submodule update -- <p>`.
  - With `git.discardUntrackedChangesToTrash` off, `git clean -f -q -- <paths>` runs directly (repository.ts:1715-1717).
  - Code: repository.ts:1607-1718.
- **BLOB-STAGE**: computes the new index text in memory, then:
  1. `git hash-object --stdin -w --path <p>`;
  2. `git update-index [--add] --cacheinfo <mode> <sha> <p>`.
  - Code: git.ts:2052-2092; commands.ts:1955, 2079, 2178.
- **COMMIT**:
  - **Gates** (commands.ts:2390-2590):
    - prompt to save dirty files;
    - smart commit (`enableSmartCommit` / `suggestSmartCommit`);
    - offer of an empty commit;
    - NOVERIFY;
    - diagnostics hook;
    - branch protection, which offers Commit to a New Branch / Commit Anyway;
    - the message: input box, quick input, or the `COMMIT_EDITMSG` editor.
  - **All variants**: first `git add -A -- .`, or `-u` when `smartCommitChanges=tracked` or `untrackedChanges≠mixed`. `--all` is never passed (repository.ts:1499).
  - **argv**: `git -c user.useConfigOnly=true commit --quiet --allow-empty-message --file - [--verbose] [--amend] [--signoff] [-S|--no-gpg-sign] [--allow-empty] [--no-verify]`, with the message on stdin (git.ts:2129-2193).
    - Amend with no message adds `--no-edit`.
    - Editor mode with no message omits `--file`; git then opens the VS Code `COMMIT_EDITMSG` tab via `GIT_EDITOR`.
    - `-S` comes from `git.enableCommitSigning`; `--signoff` also comes from `git.alwaysSignOff`.
    - Optional AI `Co-authored-by` trailer.
  - **Commit Staged\***: these pass `all:false`. Every check is a truthiness test (commands.ts:2443, 2472, 2500; repository.ts:1499), so they follow the plain-Commit path, smart commit included.
  - **During a rebase**: `git add`, then `git rebase --continue` with `GIT_EDITOR=true` (repository.ts:1479).
  - **Afterwards**: the post-commit command, push or sync (postCommitCommands.ts:146).
- **NOVERIFY**: refused unless `git.allowNoVerifyCommit`. A confirmation modal if `git.confirmNoVerifyCommit`.
- **CHECKOUT**:
  - `git checkout -q <ref>`;
  - for a remote branch: its existing tracking branch, or `git checkout -q --track <remote>/<b>`;
  - `git.pullBeforeCheckout` first runs `git fetch <remote> <upstream>:<branch>`.
  - The dirty-tree modal appears only on the picker path (commands.ts:2985).
- **BRANCH**: `git checkout -q -b <name> --no-track [<start>]`. The name prompt applies the branchPrefix, regex, whitespace-character and random-name settings (git.ts:2236; commands.ts:3018).
- **DELBRANCH**: `git branch -d <name>`, then `git config --local --unset branch.<name>.vscode-merge-base`. If the branch is "not fully merged": a modal, then `-D`.
- **PULL**: `git pull [--tags] [--unshallow] [--autostash] [-r] [<remote> <branch>]` (git.ts:2538).
  - `--tags` comes from `git.pullTags`, which is on by default.
  - `--autostash` comes from `git.autoStash` and needs git ≥ 2.27. On older git it is emulated with stash push -u / pop --index.
  - With `git.fetchOnPull`, `git fetch --all` runs first.
  - A `git log --cherry` probe warns if the branch looks rebased.
- **PUSH**: `git push [FORCE] [-u] [--follow-tags] [--tags] [<remote>] [<refspec>]` (git.ts:2617). Plain Push uses `<remote> <local>:<upstream>`.
- **FORCE**: requires `git.allowForcePush`.
  - Uses `--force-with-lease`, adding `--force-if-includes` on git ≥ 2.30.
  - Uses plain `--force` when `useForcePushWithLease` is off.
  - A confirmation modal if `git.confirmForcePush` (commands.ts:4076).
- **SYNC**:
  - No upstream: runs the push/publish flow instead.
  - `git.confirmSync` shows a confirmation modal.
  - Then PULL (with `-r` if rebasing); then, if ahead > 0 and the remote is writable, `git push [--follow-tags] <remote> <local>:<upstream>` (repository.ts:2588-2644).
- **STASH**: prompt to save dirty files, optional message, then `git stash push [-u] [-S] [-m <msg>]` (commands.ts:4501; git.ts:2744).
- **WTREMOVE**: `git worktree remove <path>`. On a dirty worktree: a "Force Delete" modal, then `--force` (repository.ts:2303).
- **REFDIFF**: `git diff --raw --numstat --diff-filter=ADMR -z --find-renames=<n>% <a>...<b> --`, shown in a multi-diff editor (git.ts:1902).
- **BLAME**: `git -c i18n.logOutputEncoding=UTF-8 blame --root --incremental [-w] [<ref>] -- <path>` (git.ts:2721).
- **STATUS**: `git status -z [-uno|-uall] [--ignore-submodules] [--find-renames=<n>%]` (git.ts:2846). I did not trace how the refresh model update reaches it.
- **CLONE**: `git clone <url> <dir> --progress [--recursive] [--branch <ref>]` (git.ts:486).

## Command inventory

#### 01. Repository lifecycle and output — 15

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `continueInLocalClone` | Clone Repository Locally and Open on Desktop... | P- en:e1 | remote/web only: CLONE of current remote, then open locally [body skimmed] | c:987 |
| `clone` | Clone | P VT RR | CLONE: `git clone <url> <dir> --progress [--branch <ref>]` | c:1047 |
| `cloneRecursive` | Clone (Recursive) | P | CLONE + `--recursive` | c:1052 |
| `init` | Initialize Repository | P{w1} | `git init [-b <git.defaultBranchName>]` | c:1127 |
| `openRepository` | Open Repository | P | folder picker -> opens it as a repository in the SCM view; no git mutation | c:1230 |
| `reopenClosedRepositories` | Reopen Closed Repositories... | P RVT{closedRepos>0} en:e2 | UI: reopen repos closed in this session | c:1251 |
| `close` | Close Repository | P RC | UI: close repo in SCM view | c:1288 |
| `closeOtherRepositories` | Close Other Repositories | P{repos>1} RC{repos>1} | UI | c:1299 |
| `refresh` | Refresh | P VT.bar | STATUS re-read | c:808 |
| `showOutput` | Show Git Output | P VT RR | UI: Git output channel (every git invocation is logged there) | c:803 |
| `api.getRepositories` | Get Repositories | P- | extension API only (api1.ts:587) | api1.ts |
| `api.getRepositoryState` | Get Repository State | P- | extension API only (api1.ts:592) | api1.ts |
| `api.getRemoteSources` | Get Remote Sources | P- | extension API only (api1.ts:623) | api1.ts |
| `manageUnsafeRepositories` | Manage Unsafe Repositories | P{w10} | `git config --global --add safe.directory <path>` per picked repo | c:5037 |
| `openRepositoriesInParentFolders` | Open Repositories In Parent Folders | P{w11} | UI: open repos found in parent folders | c:5004 |

#### 02. Resource groups (Changes / Staged / Untracked / Merge headers) — 12

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `openAllChanges` | Open All Changes | P | UI: opens every changed working file (not diffs) in background tabs, skips deleted | c:824 |
| `stageAll` | Stage All Changes | P GH[c]{mixed} GH.i[c]{mixed} ...>Changes | ADD over Changes+Untracked paths; `-u` instead of `-A` when untrackedChanges != mixed | c:1598 |
| `stageAllTracked` | Stage All Tracked Changes | P GH[c]{!mixed} GH.i[c]{!mixed} | ADD over tracked Changes paths | c:1645 |
| `stageAllUntracked` | Stage All Untracked Changes | P GH[u] GH.i[u] | ADD over untracked paths | c:1654 |
| `stageAllMerge` | Stage All Merge Changes | P GH[m] GH.i[m] | per deletion-conflict modal (Keep -> ADD, Delete -> `git rm -- <p>`); modal if conflict markers remain; then ADD | c:1663 |
| `unstageAll` | Unstage All Changes | P GH[s] GH.i[s] ...>Changes | UNSTAGE with pathspec `.` | c:2074 |
| `cleanAll` | Discard All Changes | P GH[c]{mixed} GH.i[c]{mixed} ...>Changes | DISCARD over all Changes (modal; tracked-only / all choice when mixed) | c:2245 |
| `cleanAllTracked` | Discard All Tracked Changes | P GH[c]{!mixed} GH.i[c]{!mixed} | DISCARD tracked only (modal) | c:2250 |
| `cleanAllUntracked` | Discard All Untracked Changes | P GH[u] GH.i[u] | DISCARD untracked only (modal) | c:2262 |
| `viewChanges` | Open Changes | P GH.i[c] | UI: multi-file diff of Changes group | c:5083 |
| `viewStagedChanges` | Open Staged Changes | P GH.i[s] | UI: multi-file diff of Staged Changes group | c:5088 |
| `viewUntrackedChanges` | Open Untracked Changes | P{w12} GH.i[u] | UI: multi-file diff of Untracked Changes group | c:5093 |

#### 03. Per-file actions — 17

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `compareWithWorkspace` | Compare with Workspace | P FI[sc]{worktreeFile} | UI: diff a linked-worktree file vs same path in primary worktree | c:1465 |
| `openChange` | Open Changes | P FI.i[mscu]{inlineOpen&!diffOnClick} FI[scu] ET{w19} | UI: diff editor (Changes: index<->working; Staged: HEAD<->index; merge: 3-way if git.mergeEditor) | c:1433 |
| `openFile` | Open File | P{w2} FI[mscu] ET{w16} ET{w17} ET{w18} | UI: open working file | c:1314 |
| `openFile2` | Open File | P- FI.i[mscu]{inlineOpen&diffOnClick} | UI: same as openFile, inline icon variant | c:1392 |
| `openHEADFile` | Open File (HEAD) | P{w2} FI[scu] | UI: open HEAD blob read-only (git: FS -> `git show --textconv HEAD:<p>`) | c:1397 |
| `stage` | Stage Changes | P FO[mcu] FO.i[mcu] FI[mcu] FI.i[mcu] ET{w21} ET{w23} | ADD (merge group: deletion-conflict modal, modal if markers remain) | c:1536 |
| `stageFile` | Stage Changes | P- MD[cu] | ADD (multi-diff editor file header) | c:1826 |
| `unstage` | Unstage Changes | P FO[s] FO.i[s] FI[s] FI.i[s] ET{w22} ET{w24} | UNSTAGE | c:2048 |
| `unstageFile` | Unstage Changes | P- MD[s] | UNSTAGE (multi-diff editor file header) | c:2140 |
| `clean` | Discard Changes | P FO[cu] FO.i[cu] FI[c] FI.i[c] FI[u]{!freshRepo} FI.i[u]{!freshRepo} | DISCARD (modal) | c:2208 |
| `rename` | Rename | P{w5} | input box -> `git mv <from> <to>` | c:1474 |
| `delete` | Delete | P{w3} | `git rm -- <p>`; refused unless file is committed and clean | c:1501 |
| `ignore` | Add to .gitignore | P{w5} FO[cu] FI[cu] | no git: appends path(s) to <root>/.gitignore via editor edit + save | c:4448 |
| `revealInExplorer` | Reveal in Explorer View | P- FI[msc] | UI | c:4473 |
| `revealFileInOS.linux` | Open Containing Folder | P- FI[msc]{linux-local} | UI | c:4486 |
| `revealFileInOS.mac` | Reveal in Finder | P- FI[msc]{mac-local} | UI | c:4487 |
| `revealFileInOS.windows` | Reveal in File Explorer | P- FI[msc]{win-local} | UI | c:4488 |

#### 04. Partial staging (diff editor, selection, hunk) — 5

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `stageSelectedRanges` | Stage Selected Ranges | P{w3} ET{w23} EC{w25} kb ctrl+k ctrl+alt+s / mac cmd+k cmd+alt+s | BLOB-STAGE: new index = index + working hunks intersecting selection | c:1792 |
| `diff.stageHunk` | Stage Block | P{w13} DGh{w13} | BLOB-STAGE of one hunk (invoked without context: hunk at cursor; info message if none) | c:1718 |
| `diff.stageSelection` | Stage Selection | P{w13} DGs{w13} | BLOB-STAGE of selected lines | c:1727 |
| `revertSelectedRanges` | Revert Selected Ranges | P{w3} ET{w23} EC{w25} kb ctrl+k ctrl+r / mac cmd+k cmd+r | no git: rewrites buffer to drop selected unstaged hunks (vs index), saves | c:1989 |
| `unstageSelectedRanges` | Unstage Selected Ranges | P{w4} ET{w24} EC{w26} kb ctrl+k ctrl+n / mac cmd+k cmd+n | BLOB-STAGE: new index = index with selected staged hunks inverted back toward HEAD | c:2079 |

#### 05. Gutter quick-diff peek — 3

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `stageChange` | Stage Change | P- QD{w30} | BLOB-STAGE of the peeked hunk | c:1700 |
| `revertChange` | Revert Change | P- QD{w30} | no git: buffer edit dropping the peeked hunk, saves | c:1971 |
| `unstageChange` | Unstage Change | P- QD(never) | BLOB-STAGE inverse; its scm/change/title entry has when=false (never shown), palette hidden | c:2164 |

#### 06. Commit variants and undo — 21

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `commit` | Commit | P VT.bar ...>Commit AB kb Cmd/Ctrl+Enter in input (core scm.acceptInput) | COMMIT (smart-commit rules apply) + post-commit command | c:2630 |
| `commitAmend` | Commit (Amend) | P ...>Commit AB-dd | COMMIT `--amend` (empty input -> `--no-edit`) | c:2635 |
| `commitSigned` | Commit (Signed Off) | P ...>Commit | COMMIT `--signoff` | c:2640 |
| `commitStaged` | Commit Staged | P ...>Commit | COMMIT, same path as `commit` (see COMMIT note on all:false) | c:2645 |
| `commitEmpty` | Commit Empty | P | COMMIT `--allow-empty` (modal if git.confirmEmptyCommits) | c:2743 |
| `commitStagedSigned` | Commit Staged (Signed Off) | P ...>Commit | COMMIT `--signoff`, same path as `commitSigned` | c:2650 |
| `commitStagedAmend` | Commit Staged (Amend) | P ...>Commit | COMMIT `--amend`, same path as `commitAmend` | c:2655 |
| `commitAll` | Commit All | P ...>Commit | COMMIT all=true | c:2660 |
| `commitAllSigned` | Commit All (Signed Off) | P ...>Commit | COMMIT all=true `--signoff` | c:2665 |
| `commitAllAmend` | Commit All (Amend) | P ...>Commit | COMMIT all=true `--amend` | c:2670 |
| `commitNoVerify` | Commit (No Verify) | P{allowNoVerify} ...>Commit{allowNoVerify} | COMMIT `--no-verify` (NOVERIFY gate) | c:2748 |
| `commitStagedNoVerify` | Commit Staged (No Verify) | P{allowNoVerify} ...>Commit{allowNoVerify} | COMMIT `--no-verify`, same path as `commitNoVerify` | c:2753 |
| `commitEmptyNoVerify` | Commit Empty (No Verify) | P{allowNoVerify} | COMMIT `--allow-empty --no-verify` | c:2793 |
| `commitStagedSignedNoVerify` | Commit Staged (Signed Off, No Verify) | P{allowNoVerify} ...>Commit{allowNoVerify} | COMMIT `--signoff --no-verify`, same path as `commitSignedNoVerify` | c:2758 |
| `commitAmendNoVerify` | Commit (Amend, No Verify) | P{allowNoVerify} ...>Commit{allowNoVerify} | COMMIT `--amend --no-verify` | c:2763 |
| `commitSignedNoVerify` | Commit (Signed Off, No Verify) | P{allowNoVerify} ...>Commit{allowNoVerify} | COMMIT `--signoff --no-verify` | c:2768 |
| `commitStagedAmendNoVerify` | Commit Staged (Amend, No Verify) | P{allowNoVerify} ...>Commit{allowNoVerify} | COMMIT `--amend --no-verify`, same path as `commitAmendNoVerify` | c:2773 |
| `commitAllNoVerify` | Commit All (No Verify) | P{allowNoVerify} ...>Commit{allowNoVerify} | COMMIT all=true `--no-verify` | c:2778 |
| `commitAllSignedNoVerify` | Commit All (Signed Off, No Verify) | P{allowNoVerify} ...>Commit{allowNoVerify} | COMMIT all=true `--signoff --no-verify` | c:2783 |
| `commitAllAmendNoVerify` | Commit All (Amend, No Verify) | P{allowNoVerify} ...>Commit{allowNoVerify} | COMMIT all=true `--amend --no-verify` | c:2788 |
| `undoCommit` | Undo Last Commit | P ...>Commit | `git reset --soft HEAD~`; root commit: `git update-ref -d HEAD` + UNSTAGE `.`; modal for merge commit; old message put back in input box | c:2803 |

#### 07. Commit message input (COMMIT_EDITMSG) — 3

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `commitMessageAccept` | Commit | P- EB{w29} | closes the COMMIT_EDITMSG tab; the pending `git commit` then completes (docs staging-commits.md:265) | c:2675 |
| `commitMessageDiscard` | Cancel | P- EB{w29} | empties + saves + closes COMMIT_EDITMSG (git aborts on empty message) | c:2684 |
| `restoreCommitTemplate` | Restore Commit Template | P- | input box := file named by `git config --get commit.template`; no menu placement in manifest, invoker not found in files inspected | c:2798 |

#### 08. Branches (incl. Repositories-view branch artifacts) — 18

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `checkout` | Checkout to... | P VT RR SB | CHECKOUT picker; extra items create branch / create branch from / checkout detached; dirty-tree modal Stash & Checkout / Migrate Changes / Force Checkout | c:2833 |
| `graph.checkout` | Checkout | P- GR | CHECKOUT of the clicked ref badge | c:2838 |
| `checkoutDetached` | Checkout to (Detached)... | P | picker -> `git checkout -q --detach <ref>` | c:2863 |
| `graph.checkoutDetached` | Checkout (Detached) | P- GC | `git checkout -q --detach <commit>` | c:2868 |
| `branch` | Create Branch... | P GC ...>Branch | BRANCH from HEAD (from graph commit: from that commit) | c:3008 |
| `branchFrom` | Create Branch From... | P ...>Branch | pick HEAD/branch/remote/tag, then BRANCH | c:3013 |
| `deleteBranch` | Delete Branch... | P ...>Branch | DELBRANCH via picker (current branch excluded) | c:3166 |
| `graph.deleteBranch` | Delete Branch | P- GR{w14} | local badge: DELBRANCH; remote badge: `git push <remote> --delete <b>`; refuses the active branch and its upstream | c:3171 |
| `deleteRemoteBranch` | Delete Remote Branch... | P ...>Branch | picker -> `git push <remote> --delete <b>` | c:3308 |
| `renameBranch` | Rename Branch... | P ...>Branch | `git branch -m <new>` (current branch) | c:3371 |
| `repositories.checkout` | Checkout | P- AR.i[branches,tags] AR[branches,tags] en:e3 | CHECKOUT of artifact (branch or tag) | c:5215 |
| `repositories.checkoutDetached` | Checkout (Detached) | P- AR[branches,tags] | `git checkout -q --detach <artifact>` | c:5224 |
| `repositories.compareRef` | Compare with... | P- AR[branches,tags] | pick ref -> REFDIFF multi-diff | c:5260 |
| `repositories.createBranch` | Create Branch... | P- AG.i[branches] | BRANCH from HEAD (group inline +) | c:5188 |
| `repositories.deleteBranch` | Delete | P- AR[branches] en:e3 | modal, then DELBRANCH | c:5321 |
| `repositories.createFrom` | Create from... | P- AR[branches] | BRANCH from the artifact | c:5251 |
| `repositories.copyCommitHash` | Copy Commit Hash | P- AR[branches,tags] | clipboard (resolves via `git show -s`) | c:5501 |
| `repositories.copyBranchName` | Copy Branch Name | P- AR[branches] | clipboard | c:5511 |

#### 09. Remotes, fetch, pull, push, sync, publish — 18

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `fetch` | Fetch | P VT RR ...>Pull,Push | 1 remote: `git fetch [--prune]`; >1: picker -> `git fetch <remote>` or `git fetch --all` | c:3904 |
| `fetchPrune` | Fetch (Prune) | P ...>Pull,Push | `git fetch --prune` | c:3947 |
| `fetchAll` | Fetch From All Remotes | P GT.bar ...>Pull,Push | `git fetch --all [--prune]` | c:3958 |
| `fetchRef` | Fetch | P- | `git fetch <remote> <branch>` for current remote ref; no menu placement in manifest | c:3968 |
| `pull` | Pull | P VT RR ...>Pull,Push | PULL from upstream | c:4020 |
| `pullRebase` | Pull (Rebase) | P ...>Pull,Push | PULL + `-r` | c:4032 |
| `pullFrom` | Pull from... | P ...>Pull,Push | pick remote, pick remote branch -> PULL `<remote> <branch>` | c:3979 |
| `pullRef` | Pull | P- GT.bar en:e4 | PULL of graph current remote ref | c:4044 |
| `push` | Push | P VT RR ...>Pull,Push after-commit AB-dd "Commit & Push" | PUSH `<remote> <local>:<upstream>`; no upstream -> modal -> publish | c:4172 |
| `pushForce` | Push (Force) | P{allowForcePush} ...>Pull,Push{allowForcePush} | PUSH + FORCE | c:4177 |
| `pushTo` | Push to... | P ...>Pull,Push | pick remote (or Add Remote) -> `git push <remote> <branch>` (no -u) | c:4230 |
| `pushToForce` | Push to... (Force) | P{allowForcePush} ...>Pull,Push{allowForcePush} | pushTo + FORCE | c:4235 |
| `pushRef` | Push | P- GT.bar{hasUpstream} en:e4 | PUSH (graph toolbar) | c:4192 |
| `addRemote` | Add Remote... | P ...>Remote | pick URL/provider + name -> `git remote add <name> <url>` then `git fetch <name>` | c:4245 |
| `removeRemote` | Remove Remote | P ...>Remote | picker -> `git remote remove <name>` | c:4282 |
| `sync` | Sync | P ...>Pull,Push AB SB after-commit AB-dd "Commit & Sync" | SYNC (rebase iff git.rebaseWhenSync) | c:4336 |
| `syncRebase` | Sync (Rebase) | P ...>Pull,Push{idle} | SYNC with `-r` | c:4368 |
| `publish` | Publish Branch... | P GT.bar{noUpstream} ...>Branch AB SB | 0 remotes: remote-source publisher (e.g. GitHub); 1: `git push -u <remote> <branch>`; >1: picker incl. Add Remote | c:4381 |

#### 10. Stash — 19

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `stashIncludeUntracked` | Stash (Include Untracked) | P ...>Stash ...>AG-stash+ | STASH `-u` | c:4587 |
| `stash` | Stash | P ...>Stash ...>AG-stash+ | STASH | c:4575 |
| `stashStaged` | Stash Staged | P{git>=2.35} ...>Stash{git>=2.35} ...>AG-stash+{git>=2.35} en:e5 | STASH `-S` (needs git >= 2.35) | c:4581 |
| `stashPop` | Pop Stash... | P ...>Stash | picker -> `git stash pop stash@{n}` | c:4593 |
| `stashPopLatest` | Pop Latest Stash | P ...>Stash | `git stash pop` | c:4605 |
| `stashPopEditor` | Pop Stash | P- ET{w20}(Alt) | `git stash pop stash@{n}`; reached as Alt-variant of Apply in the stash editor title | c:4617 |
| `stashApply` | Apply Stash... | P ...>Stash | picker -> `git stash apply stash@{n}` | c:4628 |
| `stashApplyLatest` | Apply Latest Stash | P ...>Stash | `git stash apply` | c:4640 |
| `stashApplyEditor` | Apply Stash | P- ET{w20} | `git stash apply stash@{n}` from the stash diff editor | c:4652 |
| `stashDrop` | Drop Stash... | P ...>Stash | picker + modal -> `git stash drop stash@{n}` | c:4663 |
| `stashDropAll` | Drop All Stashes... | P ...>Stash | modal -> `git stash clear` | c:4675 |
| `stashDropEditor` | Drop Stash | P- ET{w20} | modal -> `git stash drop stash@{n}` from the stash diff editor | c:4698 |
| `stashView` | View Stash... | P ...>Stash | picker -> multi-diff (`git stash show stash@{n} --name-status -z -u`; untracked via `git ls-tree` of 3rd parent) | c:4725 |
| `repositories.stashView` | View Stash | P- AR[stashes] | same as stashView for the artifact | c:5353 |
| `repositories.stashApply` | Apply Stash | P- AR.i[stashes] AR[stashes] | `git stash apply stash@{n}` (inline icon; Alt = Pop) | c:5375 |
| `repositories.stashPop` | Pop Stash | P- AR.i[stashes](Alt) AR[stashes] | `git stash pop stash@{n}` | c:5392 |
| `repositories.stashDrop` | Drop Stash | P- AR[stashes] | modal -> `git stash drop stash@{n}` | c:5409 |
| `repositories.copyStashName` | Copy Stash Name | P- AR[stashes] | clipboard | c:5529 |
| `repositories.stashCopyBranchName` | Copy Branch Name | P- AR[stashes] | clipboard (branch the stash was made on) | c:5538 |

#### 11. Tags — 10

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `createTag` | Create Tag... | P GC ...>Tags | name + optional message -> `git tag <name> [<ref>]` or `git tag -a <name> -m <msg> [<ref>]` | c:3466 |
| `deleteTag` | Delete Tag... | P ...>Tags | picker -> `git tag -d <name>` | c:3471 |
| `graph.deleteTag` | Delete Tag | P- GR{w15} | `git tag -d <name>` on graph badge | c:3840 |
| `deleteRemoteTag` | Delete Remote Tag... | P ...>Tags | pick remote, `git ls-remote --tags <remote>`, pick -> `git push <remote> --delete <tag>` | c:3850 |
| `pushTags` | Push Tags | P ...>Tags | `git push --tags` (see Tension T5) | c:4240 |
| `pushWithTags` | Push (Follow Tags) | P | `git push --follow-tags` | c:4182 |
| `pushWithTagsForce` | Push (Follow Tags, Force) | P{allowForcePush} | `git push --follow-tags` + FORCE | c:4187 |
| `repositories.createTag` | Create Tag... | P- AG.i[tags] | same as createTag (group inline +) | c:5197 |
| `repositories.deleteTag` | Delete | P- AR[tags] en:e3 | modal -> `git tag -d <name>` | c:5337 |
| `repositories.copyTagName` | Copy Tag Name | P- AR[tags] | clipboard | c:5520 |

#### 12. Merge, rebase, cherry-pick — 9

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `merge` | Merge... | P ...>Branch | pick branch/remote/tag -> `git merge [-S] <ref>` (`-S` iff git.enableCommitSigning) | c:3396 |
| `mergeAbort` | Abort Merge | P{w8} en:e6 | `git merge --abort` | c:3423 |
| `rebase` | Rebase Branch... | P ...>Branch | pick branch (upstream first) -> `git rebase <ref>` | c:3428 |
| `cherryPick` | Cherry Pick... | P | input commit hash -> `git cherry-pick <hash>` | c:4201 |
| `graph.cherryPick` | Cherry Pick | P- GC | `git cherry-pick <commit>` | c:4216 |
| `cherryPickAbort` | Abort Cherry Pick | P{w7} | `git cherry-pick --abort` | c:4225 |
| `rebaseAbort` | Abort Rebase | P{w6} ...>Commit en:e7 | `git rebase --abort` | c:4959 |
| `repositories.merge` | Merge | P- AR[branches] | `git merge [-S] <artifact>` | c:5233 |
| `repositories.rebase` | Rebase | P- AR[branches] | `git rebase <artifact>` | c:5242 |

#### 13. Conflict resolution and 3-way merge editor — 4

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `acceptMerge` | Complete Merge | P EB{w27} en:e8 | "Complete Merge": mergeEditor.acceptMerge, then ADD the result file | c:1852 |
| `openMergeEditor` | Resolve in Merge Editor | P{w9} EB{w28} FI click[m]{git.mergeEditor} | UI: 3-way merge editor from index stages :1 base / :2 ours / :3 theirs; merge: left=Incoming right=Current; rebase: swapped | c:842 |
| `runGitMerge` | Compute Conflicts With Git | P en:e9 | `git merge-file -p <in1> <base> <in2> --no-diff3` (cwd = home dir) -> replaces Result text | c:1910 |
| `runGitMergeDiff3` | Compute Conflicts With Git (Diff3) | P en:e9 | `git merge-file -p <in1> <base> <in2> --diff3` -> replaces Result text | c:1915 |

#### 14. Worktrees — 13

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `openWorktree` | Open Worktree in Current Window | P{repos>1} RC{inWorktree} ...>Worktrees{inWorktree} | UI: open folder in current window | c:3820 |
| `openWorktreeInNewWindow` | Open Worktree in New Window | P{repos>1} RC{inWorktree} ...>Worktrees{inWorktree} | UI: open folder in new window | c:3830 |
| `migrateWorktreeChanges` | Migrate Worktree Changes... | P | in worktree `git stash push -u -m migration:<src>-<dst>`; in main `git stash pop`/`apply`; restores source on overlap/conflict; modal "Proceed" | c:3492 |
| `createWorktree` | Create Worktree... | P ...>Worktrees{inMainRepo} | pick ref or create-branch item, pick folder (default `<repo>.worktrees/<name>` beside repo) -> `git worktree add [-b <branch>] <path> <commitish>`; then copy git.worktreeIncludeFiles / symlink git.worktreeSymlinkFolders | c:3541 |
| `deleteWorktree` | Delete Worktree... | P | picker -> WTREMOVE | c:3785 |
| `deleteWorktree2` | Delete Worktree | P- RC{inWorktree} ...>Worktrees{inWorktree} | WTREMOVE of this worktree via its main repo | c:3805 |
| `repositories.createWorktree` | Create Worktree... | P- AG.i[worktrees] | same as createWorktree (group inline +) | c:5206 |
| `repositories.openWorktree` | Open | P- AR[worktrees] | UI | c:5425 |
| `repositories.openWorktreeInNewWindow` | Open in New Window | P- AR.i[worktrees] AR[worktrees] | UI | c:5435 |
| `repositories.deleteWorktree` | Delete | P- AR[worktrees] | WTREMOVE | c:5445 |
| `repositories.worktreeCopyBranchName` | Copy Branch Name | P- AR[worktrees] | clipboard | c:5462 |
| `repositories.worktreeCopyCommitHash` | Copy Commit Hash | P- AR[worktrees] | clipboard | c:5477 |
| `repositories.worktreeCopyPath` | Copy Worktree Path | P- AR[worktrees] | clipboard | c:5492 |

#### 15. Source Control Graph — 6

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `viewCommit` | Open Commit | P- blame hover blame SB | multi-diff commit vs first parent (`git diff --raw --numstat ...`); used by blame hover / status bar "Open Commit" | c:5139 |
| `copyCommitId` | Copy Commit Hash | P- GC{single} | clipboard | c:5121 |
| `copyCommitMessage` | Copy Commit Message | P- GC{single} | clipboard | c:5130 |
| `graph.compareRef` | Compare with... | P- GC | pick ref -> REFDIFF ref...commit | c:3242 |
| `graph.compareWithRemote` | Compare with Remote | P- GC en:e10 | REFDIFF upstream-ref...commit | c:3206 |
| `graph.compareWithMergeBase` | Compare with Merge Base | P- GC en:e11 | REFDIFF base-ref...commit | c:3224 |

#### 16. Blame — 2

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `blame.toggleEditorDecoration` | Toggle Git Blame Editor Decoration | P | flips git.blame.editorDecoration.enabled (user scope); data from BLAME | c:5171 |
| `blame.toggleStatusBarItem` | Toggle Git Blame Status Bar Item | P | flips git.blame.statusBarItem.enabled (user scope) | c:5176 |

#### 17. Timeline — 6

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `timeline.openDiff` | Open Changes | P- TL{w32} | UI: diff previous revision <-> this revision of the file | c:4805 |
| `timeline.copyCommitId` | Copy Commit Hash | P- TL{w31} | clipboard | c:4895 |
| `timeline.copyCommitMessage` | Copy Commit Message | P- TL{w31} | clipboard | c:4904 |
| `timeline.selectForCompare` | Select for Compare | P- TL{w32} | UI: remember revision (context key git.timeline.selectedForCompare) | c:4915 |
| `timeline.compareWithSelected` | Compare with Selected | P- TL{w33} | UI: diff selected revision <-> this revision | c:4925 |
| `timeline.viewCommit` | Open Commit | P- TL.i{w31} TL{w31} | UI: multi-diff of the whole commit | c:4846 |

#### 18. Editor housekeeping — 2

| id (`git.` omitted) | title | where | what runs | src |
|---|---|---|---|---|
| `closeAllDiffEditors` | Close All Diff Editors | P | UI: close diff tabs of this repo | c:4968 |
| `closeAllUnmodifiedEditors` | Close All Unmodified Editors | P | UI: close non-dirty tabs | c:4973 |

Condition footnotes (residual `when`, boilerplate `scmProvider == git`/`config.git.enabled`/`!git.missing`/`gitOpenRepositoryCount != 0` stripped): w1 = `remoteName != 'codespaces'` · w2 = `resourceScheme == file && scmActiveResourceHasChanges` · w3 = `resourceScheme == file` · w4 = `resourceScheme == git` · w5 = `resourceScheme == file && scmActiveResourceRepository` · w6 = `gitRebaseInProgress` · w7 = `gitCherryPickInProgress` · w8 = `gitMergeInProgress` · w9 = `!isInDiffEditor && !isMergeEditor && git.activeResourceHasMergeConflicts` · w10 = `git.unsafeRepositoryCount != 0` · w11 = `git.parentRepositoryCount != 0` · w12 = `config.git.untrackedChanges == separate` · w13 = `diffEditorOriginalUri =~ /^git\:.*%22ref%22%3A%22~%22%7D$/` · w14 = `scmHistoryItemRef =~ /^refs\/heads\/|^refs\/remotes\//` · w15 = `scmHistoryItemRef =~ /^refs\/tags\//` · w16 = `isInDiffEditor && resourceScheme =~ /^git$|^file$/` · w17 = `isInNotebookTextDiffEditor && resourceScheme =~ /^git$|^file$/` · w18 = `!isInDiffEditor && !isInNotebookTextDiffEditor && resourceScheme == git` · w19 = `!isInDiffEditor && !isMergeEditor && resourceScheme == file && scmActiveResourceHasChanges && !isSessionsWindow` · w20 = `resourceScheme == git-stash` · w21 = `!isInDiffEditor && !isMergeEditor && resourceScheme == file && git.activeResourceHasUnstagedChanges && !isSessionsWindow` · w22 = `!isInDiffEditor && !isMergeEditor && resourceScheme == file && git.activeResourceHasStagedChanges && !isSessionsWindow` · w23 = `isInDiffEditor && !isInDiffLeftEditor && !isEmbeddedDiffEditor && resourceScheme == file && !isSessionsWindow` · w24 = `isInDiffEditor && !isInDiffLeftEditor && !isEmbeddedDiffEditor && resourceScheme == git && !isSessionsWindow` · w25 = `isInDiffEditor && isInDiffRightEditor && !isEmbeddedDiffEditor && resourceScheme == file` · w26 = `isInDiffEditor && isInDiffRightEditor && !isEmbeddedDiffEditor && resourceScheme == git` · w27 = `isMergeResultEditor && mergeEditorBaseUri =~ /^(git|file):/ && mergeEditorResultUri in git.mergeChanges` · w28 = `!isInDiffEditor && !isMergeEditor && resource in git.mergeChanges && git.activeResourceHasMergeConflicts` · w29 = `editorLangId == git-commit` · w30 = `originalResource =~ /^git\:.*%22ref%22%3A%22%22%7D$/` · w31 = `timelineItem =~ /git:(file|folder|workspace):commit\b/ && !listMultiSelection` · w32 = `timelineItem =~ /git:file\b/ && !listMultiSelection` · w33 = `git.timeline.selectedForCompare && timelineItem =~ /git:file\b/ && !listMultiSelection`

Named conditions: mixed = `config.git.untrackedChanges == mixed` · !mixed = `config.git.untrackedChanges != mixed` · linux-local = `remoteName == '' && isLinux` · mac-local = `remoteName == '' && isMac` · win-local = `remoteName == '' && isWindows` · inlineOpen&diffOnClick = `config.git.showInlineOpenFileAction && config.git.openDiffOnClick` · inlineOpen&!diffOnClick = `config.git.showInlineOpenFileAction && !config.git.openDiffOnClick` · !freshRepo = `!gitFreshRepository` · allowNoVerify = `config.git.allowNoVerifyCommit` · allowForcePush = `config.git.allowForcePush` · inWorktree = `scmProviderContext == worktree` · inMainRepo = `scmProviderContext == repository` · hasUpstream = `scmCurrentHistoryItemRefHasRemote` · noUpstream = `!scmCurrentHistoryItemRefHasRemote` · single = `!listMultiSelection` · idle = `gitState == idle` · git>=2.35 = `gitVersion2.35` · worktreeFile = `scmResourceState == worktree` · repos>1 = `gitOpenRepositoryCount > 1` · closedRepos>0 = `git.closedRepositoryCount > 0` · git.mergeEditor = `config.git.mergeEditor` (setting)

Non-default enablement (all other mutating commands: `!operationInProgress`): e1 = `config.git.enabled && !git.missing && gitOpenRepositoryCount != 0 && remoteName` · e2 = `!operationInProgress && git.closedRepositoryCount != 0` · e3 = `!operationInProgress && !scmArtifactIsHistoryItemRef` · e4 = `!operationInProgress && scmCurrentHistoryItemRefInFilter && scmCurrentHistoryItemRefHasRemote` · e5 = `!operationInProgress && gitVersion2.35` · e6 = `gitMergeInProgress` · e7 = `gitRebaseInProgress` · e8 = `isMergeEditor && mergeEditorResultUri in git.mergeChanges` · e9 = `isMergeEditor` · e10 = `!operationInProgress && scmCurrentHistoryItemRefHasRemote` · e11 = `!operationInProgress && scmCurrentHistoryItemRefHasBase`

## Code-only registrations (12; no menus)
- `git.openResource`.
- `git.openWorktreeMergeEditor`: the merge editor during worktree migration, with sides labelled Workspace / Worktree.
- `git._syncAll`: SYNC on every repository that has an upstream.
- `git.copyContentToClipboard`: the copy button in the blame hover.
- `_git.cloneRepository`, `_git.checkout`, `_git.pull`, `_git.fetchRepository`, `_git.revParse`, `_git.revListCount`, `_git.revParseAbbrevRef`, `_git.mergeBranch`: internal; callers not traced.

## Sibling built-ins (checked against their manifests)
- **merge-conflict (10).**
  - CodeLens above each conflict: **Accept Current Change**, **Accept Incoming Change**, **Accept Both Changes**, **Compare Changes**.
  - `accept.all-current` / `accept.all-incoming` also appear in the `FI[m]` context menu.
  - `accept.all-both`, `accept.current`, `accept.incoming`, `accept.selection`, `accept.both`.
  - `next` / `previous` sit on the `ET` bar of conflicted files.
  - `compare`.
- **github (9).**
  - `github.publish` "Publish to GitHub": the publisher used when there are 0 remotes.
  - `graph.openOnGitHub` (`GC`) and `timeline.openOnGitHub` (`TL`).
  - Three vscode.dev link-copy commands, `openOnVscodeDev`, `createPullRequest`, `openPullRequest`.
- **git-base (1).** `git-base.api.getRemoteSources`: the clone and remote-source pickers.

## Core workbench pieces the docs rely on (verified ids; not exhaustive)
- **SCM input.**
  - `scm.acceptInput` **Cmd/Ctrl+Enter** runs `git.commit`.
  - Message history:
    - `scm.viewPreviousCommit` / `scm.viewNextCommit` use **Up / Down**, but only at the first / last cursor position;
    - `scm.forceView…` uses **Alt+Up / Alt+Down** (scm.contribution.ts:516-542).
  - `scm.clearInput` and `scm.clearValidation`: **Esc**.
  - Buttons "Generate Commit Message" (AI) and "Cancel".
  - With `git.inputValidation` on, line-length diagnostics offer three quick fixes: Clear whitespace characters / Hard wrap line / Hard wrap all lines.
- **Action button (`AB`).**
  - Shows `$(check)` Commit, or `$(check)` Continue during a merge or rebase, or Publish Branch, or Sync Changes with incoming / outgoing counts.
  - The dropdown (`AB-dd`) offers Commit / Commit (Amend) / Commit & Push / Commit & Sync.
- **Status bar (`SB`).**
  - Branch label runs `git.checkout`.
  - Sync indicator `↓n ↑m` runs `git.sync`; when there is no upstream, a cloud icon runs `git.publish`.
  - Blame item runs `git.viewCommit`.
  - Blame text for uncommitted lines reads "Not Committed Yet" / "Not Committed Yet (Staged)".
- **SCM view.**
  - View & Sort > List / Tree.
  - Collapse / Expand All.
  - `workbench.view.scm` **Ctrl+Shift+G**.
  - Open in Integrated / External Terminal.
- **Quick diff.**
  - Git supplies two bases: "Git Local Changes (Working Tree)" against the index, and "(Index)" against HEAD.
  - Clicking a gutter indicator opens the peek (`scm.diffDecorationsGutterAction=diff`), which holds `QD` Stage / Revert.
  - Keys: Alt+F3 / Shift+Alt+F3 (dirtydiff next / previous), Alt+F5 / Shift+Alt+F5 (next / previous change), Esc to close, Cmd/Ctrl+K F2 to focus.
  - "Switch Quick Diff Base".
- **Diff-editor gutter.** Core `diffEditor.revert` shows **Revert Block** / **Revert Selection** beside git's Stage Block / Stage Selection.
- **3-way merge editor.**
  - Layouts: mixed / column; show base (top / center); show non-conflicting changes.
  - Navigation: next / previous unhandled conflict; Open File; Open Base File.
  - Compare Input 1 / 2 with Base.
  - Accept All Incoming from Left; Accept All Current from Right; Accept All Combination.
  - Reset Result.
  - `mergeEditor.acceptMerge` "Complete Merge" **Cmd/Ctrl+Enter**.
  - Toggle between inputs **Cmd/Ctrl+Shift+T**.
  - Per-conflict actions: Accept {side} / Accept Combination / Append / Remove / Ignore / Reset to base.
  - The sides come from index stages :1 base, :2 ours, :3 theirs.
  - "Resolve Conflicts with AI".
- **Graph view.**
  - Repository picker; reference picker (All / Auto / chosen refs); Go to Current; Refresh; List / Tree.
  - Per commit "Open Changes"; per file "Open File".
  - Incoming Changes / Outgoing Changes nodes; Load More.
  - Data comes from `git log --topo-order --decorate=full`, `for-each-ref` and `merge-base`.
  - Filter text runs `log --author` / `--grep`; its UI entry was not traced.
- **Repositories view.** Artifact groups Branches / Stashes / Tags / Worktrees.
- **Timeline.**
  - Data: `git log … -z -n<N> [--follow] -- <file>`.
  - With `git.timeline.showUncommitted`, adds "Staged Changes" / "Uncommitted Changes" entries.
- **Status letters.** M A D R T U I C, and ! for any conflict.

## Settings that change behaviour (105 `git.*`, each once; key=default)
- **S1 Commit / message (24)** — enableSmartCommit=false (commit everything when nothing staged) · smartCommitChanges=all (all|tracked) · suggestSmartCommit=true (Yes/Always/Never modal) · postCommitCommand=none (none|push|sync) · rememberPostCommitCommand=false · promptToSaveFilesBeforeCommit=always (always|staged|never) · useEditorAsCommitInput=true (empty input → COMMIT_EDITMSG tab) · verboseCommit=false (`--verbose`, editor mode only) · enableCommitSigning=false (`-S` on commit and merge) · alwaysSignOff=false (`--signoff` on every commit) · allowNoVerifyCommit=false (gates every *NoVerify command, palette and menu) · confirmNoVerifyCommit=true · confirmEmptyCommits=true · requireGitUserConfig=true (`-c user.useConfigOnly=true`) · addAICoAuthor=off (off|chatAndAgent|all; appends `Co-authored-by: Copilot <copilot@github.com>`) · diagnosticsCommitHook.enabled=false · diagnosticsCommitHook.sources={"*":"error"} · branchProtection=[] (branch globs) · branchProtectionPrompt=alwaysPrompt (alwaysCommit|alwaysCommitToNewBranch|alwaysPrompt; changes the Commit button icon to lock or branch) · showCommitInput=true · inputValidation=false (line-length diagnostics + quick fixes "Clear whitespace characters", "Hard wrap line", "Hard wrap all lines") · inputValidationLength=72 · inputValidationSubjectLength=50 · useCommitInputAsStashMessage=false
- **S2 Remotes / sync (20)** — autofetch=false (true|false|all; first-run prompt) · autofetchPeriod=180 s · confirmSync=true · rebaseWhenSync=false · followTagsWhenSync=false · fetchOnPull=false (`git fetch --all` before pull/sync) · pruneOnFetch=false · pullTags=true (`--tags`) · autoStash=false (`--autostash`) · replaceTagsWhenPull=false · ignoreRebaseWarning=false · allowForcePush=false · useForcePushWithLease=true · useForcePushIfIncludes=true · confirmForcePush=true · supportCancellation=false · showPushSuccessNotification=false · enableStatusBarSync=true · showActionButton={commit:true,publish:true,sync:true} · pullBeforeCheckout=false (fast-forward fetch before checkout)
- **S3 Branch pickers (10)** — defaultBranchName=main (`git init -b`) · branchPrefix="" · branchValidationRegex="" · branchWhitespaceChar="-" · branchRandomName.enable=false · branchRandomName.dictionary=[adjectives,animals] · branchSortOrder=committerdate (committerdate|alphabetically) · checkoutType=[local,remote,tags] · showReferenceDetails=true · commitShortHashLength=7
- **S4 Changes list / discard / status (18)** — untrackedChanges=mixed (mixed|separate|hidden; decides Changes vs separate Untracked group and `add -A` vs `add -u`) · alwaysShowStagedChangesResourceGroup=false · countBadge=all (all|tracked|off) · openDiffOnClick=true · showInlineOpenFileAction=true · closeDiffOnOperation=false · discardUntrackedChangesToTrash=true · confirmCommittedDelete=true [consumer not traced] · decorations.enabled=true · similarityThreshold=50 (rename detection %) · statusLimit=10000 · ignoreSubmodules=false · ignoreLimitWarning=false · optimisticUpdate=true (experimental) · mergeEditor=false (click on a conflicted file opens the 3-way editor) · promptToSaveFilesBeforeStash=always · autorefresh=true · showProgress=true
- **S5 Repository discovery / worktrees / clone (17)** — enabled=true · path=null · autoRepositoryDetection=true (true|false|subFolders|openEditors) · scanRepositories=[] · repositoryScanIgnoredFolders=[node_modules] · repositoryScanMaxDepth=1 · ignoredRepositories=[] · openRepositoryInParentFolders=prompt · detectSubmodules=true · detectSubmodulesLimit=10 · detectWorktrees=false · detectWorktreesLimit=50 · worktreeIncludeFiles=[] (experimental) · worktreeSymlinkFolders=[] (experimental) · defaultCloneDirectory=null · openAfterClone=prompt · ignoreLegacyWarning=false
- **S6 Blame / timeline (9)** — blame.editorDecoration.enabled=false · blame.editorDecoration.template="${subject}, ${authorName} (${authorDateAgo})" · blame.editorDecoration.disableHover=false · blame.statusBarItem.enabled=true · blame.statusBarItem.template="${authorName} (${authorDateAgo})" · blame.ignoreWhitespace=false (`-w`) · timeline.date=committed · timeline.showAuthor=true · timeline.showUncommitted=false
- **S7 Environment / auth / logging (7)** — terminalAuthentication=true · terminalGitEditor=false · useIntegratedAskPass=true · githubAuthentication (deprecated) · commandsToLog=[] · ignoreMissingGitWarning=false · ignoreWindowsGit27Warning=false

## Absent from the git manifest at pin (pattern-checked over all 183 ids)
None of these exists as a command. For parity, sopen must either design them or fall back to a terminal, as the docs do.
- **History edits:**
  - revert a commit — the docs send you to the terminal;
  - `git reset` to an arbitrary commit;
  - interactive rebase, squash or reword.
- **Continue commands:** none for merge, rebase or cherry-pick. Commit / `$(check)` Continue covers merge and rebase; the docs use the terminal for cherry-pick and rebase continue.
- **Remotes and branches:** rename remote, set upstream, and edit remote URL. `git.ts` has `renameRemote` (:2470) and `setBranchUpstream` (:2261), but neither is wired to a command.
- **Other features:** submodule commands, bisect, gc, LFS, and pushing a single tag.
- **Discard on staged files:** `clean` is offered only on `[cu]`.

## Tensions (docs vs code at pin; no winner picked; nothing run live)
- **T1 Drag to stage.**
  - The docs (staging-commits.md:64) say dragging Changes → Staged Changes stages the file.
  - In core, `SCMTreeDragAndDrop.drop()` is empty (scmViewPane.ts:259). None found in `extensions/git/src/**` or `src/vs/workbench/contrib/scm/**` at the pin.
- **T2 History keys.**
  - The docs (staging-commits.md:113) cite `kb(history.showPrevious/showNext)`.
  - The code binds `scm.viewPreviousCommit` / `scm.viewNextCommit` and `scm.force…` (scm.contribution.ts:516-542).
  - `history.showPrevious` lives in `platform/history` per a default-branch search, which is a lead only.
- **T3 "Open in Merge Editor".**
  - The docs (merge-conflicts.md:105-107) name a right-click "Open in Merge Editor".
  - There is no such title in the git or merge-conflict manifests. The real entry points are `git.openMergeEditor` "Resolve in Merge Editor" (`EB`) and clicking the file when `git.mergeEditor` is on.
- **T4 Gutter "Unstage".**
  - The docs (staging-commits.md:94) describe one.
  - The gutter menus carry only Stage Block / Selection (index original, `w13`) plus core Revert.
  - Range unstage is `unstageSelectedRanges` on `ET` / `EC` of the Staged diff.
- **T5 `pushTags`.**
  - commands.ts:4105-4107 pushes `--tags` without returning, then falls into the else branch (4145-4168): "Pick a remote to publish the branch…" → `git push <remote> <branch>`.
  - This comes from reading the code only.

## Not verified
- **Nothing was run live.**
- **Bodies only grepped:** `continueInLocalClone`, `migrateWorktreeChanges`, `delete`, the timeline commands, and the `openFile` / `openChange` family.
- **Callers not found:** `restoreCommitTemplate`, `fetchRef`, and the `_git.*` commands.
- **Setting consumers not traced:** `confirmCommittedDelete`, `replaceTagsWhenPull`, `countBadge`, `checkoutType`, `branchSortOrder`, `statusLimit`, and the discovery settings.
- **Picker labels** such as "Create new branch..." come from the docs.
- **Core-workbench list:** partial.
- **Docs not read:** quickstart, github, troubleshooting, faq.

## Decisions
- **Pin:** 1.148.0, the API `latest` on 2026-12-01.
- **Behaviour source:** argv taken from source, because the docs seldom give it.
- **Row placement:** one row per id. Repositories-view artifact commands sit with their operation.
- **`when` clauses:** printed as footnotes, so mutually exclusive rows stay distinct.
