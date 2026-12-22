---
title: sopen — an archive is a folder
type: spec
tags: [sopen, spec, xtools, archives]
---

# 18 — An archive is a folder

Status: planned (2026-12-22). Nothing here is built. Answers message 40 item 7
([`xtools/ssot.md`](xtools/ssot.md) "Readings of message 40"), unit M40-arc of the xtools loop, cut
into the units of §10. Code is cited at `0c8cccc`. **[M]** measured · **[S]** read in source ·
**[추정]** inferred, to be measured by the unit that builds on it.

The owner's words (2026-12-11):

> 아 그리고 아주 중요한거 zip이나 tgz등 파일도 파일 안의 디렉토리 내용을 프리뷰해주고 엔터 누르면 디렉토리인것처럼
> 그 안으로 들어가서 처리해줘. (이거 알아서 엔터누르면 임시 폴더 만들어서 브라우징하고 나오면 자연스럽게 해당 임시 폴더
> 삭제해주고 브레드컴은 예를들어 ~/Downloads/down.zip/a.html 이런식으로 처리

> 압축파일 수정은 수정을 할지를 뭐 키를 눌러서 on/off해줘 디폴트는 ro 모드인데 뭐 키 눌러서 rw 모드로 변경하면 파일에
> 적으면 자동으로 업데이트 처리

## 1. What the owner sees

| # | Run | Observed |
|---|---|---|
| AR1 | the bar rests on `down.zip` in preview mode | the other side lists the inside of the archive as a folder: names, sizes, dates, folders first |
| AR2 | Enter on it | the list goes in; the path reads `~/Downloads/down.zip/ [ro]`; `..` and Backspace at its top go back out with the bar on `down.zip` |
| AR3 | Enter on `a.html` inside | the page with its own CSS and pictures from the archive; the title reads `~/Downloads/down.zip/a.html` |
| AR4 | an image, a video, a text and a binary inside | the same viewer each has outside, on the same keys |
| AR5 | F5 on files and folders inside, the other side a normal folder | they are copied out, never over anything, with the report of 04 §5 |
| AR6 | leave the archive, or quit | no temporary folder of that visit is left on any machine; after `kill -9`, the next start removes it |
| AR7 | the same on `host:/…/down.zip` and `host:/…/logs.tar.gz` | the same; what crossed the network is on the status row of a receipt (AR7's numbers: §4) |
| AR8 | a write key inside while `[ro]` | nothing changes; the status row says `[ro] — Cmd/Ctrl+T makes this archive writable` |
| AR9 | Cmd/Ctrl+T, or a click on `[ro]` | the mark reads `[rw]`; F2, F5 and F6 into it, F7, F8, an editor's Save and a viewer's Save each update the archive by themselves when the operation ends |
| AR10 | the first update of a `[rw]` visit | the original is kept beside the archive first, and the status row names the copy |
| AR11 | `[rw]`, and another program changes the archive meanwhile | the update is refused, the archive untouched, the changes kept and offered |

## 2. Which files are archives

Decided by content (magic bytes, read from the 8 KiB kind sniff), then by name where the bytes say
less than the name:

| Kind | Names | Read by | Writable (`[rw]`) |
|---|---|---|---|
| zip | `.zip .jar .war .apk .aab .ipa .whl .xpi .vsix .epub .cbz .nupkg`; Office and OpenDocument files | sopen (the central directory) | yes |
| tar | `.tar` | sopen (its headers) | yes |
| compressed tar | `.tar.gz .tgz .tar.bz2 .tbz2 .tar.xz .txz .tar.zst .tzst` | one decompress pass (§4.2) | yes, up to 256 MiB unpacked work through this machine on a remote |
| one compressed file | `.gz .bz2 .xz .zst` that is not a tar | a folder holding that one file | no |
| others | `.7z .rar .iso .cpio .deb .rpm .cab` | the host's `bsdtar` (libarchive) when it has one; else the binary dialog as today, saying what is missing | no |

An archive shows its inside by default. Its other views (08's `1`…`3`) and F3's hex stay reachable, so nothing
that opens today is lost. An encrypted zip entry lists with a lock mark and refuses to open: no password is asked
in this version.

## 3. How it is built: one file layer over another

The browser, the previews, the viewers and the page server reach files through
[`RemoteFs`](../src/remote/mod.rs) (`remote/mod.rs:523`), made by one closure per browser (`Connect`,
`browser.rs:94`); the file operations through [`FileOps`](../src/remote/ops.rs), made by another (`OpsConnect`,
`browser.rs:196`) **[S]**. So an archive is a layer, not a mode of each window:

- **`Layered { base, mounts }`** implements both traits. A path under a mounted archive is answered by that
  archive; every other path goes to `base` unchanged. **Both** closures return it over the browser's one `mounts`
  table, so each viewer's and each operation's own connection knows the same archives.
- **`mounts`** is one table per browser: the archive's absolute path, its kind, its fingerprint at open, its index,
  its mode (`[ro]` / `[rw]`), its temporary folder. A path is inside an archive only when a mount says so. Nothing
  guesses from a name: a real folder called `x.zip` stays a folder.
- **`into_ranged`** of a file inside takes it out to the temporary folder first (progress and Esc as an opening
  has today) and then reads the local copy. A zip entry that is stored, not deflated, is read in place through the
  base's own ranged reads, so a video in an uncompressed zip on a remote streams.
- **Across the edge** a file operation runs as `Hosts::Two`, the bytes through this machine. Today the choice is
  made by host alone (`browser.rs:437-441`: one host is `Hosts::Same` **[S]**); it becomes "one host and the same
  mount, or neither side in one". A rename or a server-side copy is never tried across the edge.
- **Archives inside archives**: the inner one is taken out and mounted from the copy, always `[ro]`.

`label` stays the archive's host. Where the code asks `label.is_some()` to mean "remote" (17 places in
`src/gui/browser*` **[S]**), a file inside an archive answers as its host does; ARC-zip checks each place.

## 4. Reading

### 4.1 Zip
The end record and the central directory only: the last 64 KiB, then the directory's own bytes. Bounded at 200,000
entries and 64 MiB of directory; past either, the archive is refused with the number. Zip64 is read. Names decode
as UTF-8 when the flag or the bytes say so, else CP949 for a Korean name as Windows writes it, else CP437.

### 4.2 Tar and compressed tar
No index exists, so listing means reading all of it once.
- On this machine: one pass on a worker, rows shown as they are found, Esc stops it.
- On a remote: the host's own `tar` lists it, so the content never crosses the network. The command runs over the
  ssh master as the git panel's do (`remote/exec.rs` `command_args`, 03 §3.2): no prompt, stoppable, its output bounded
  (GNU `--full-time --quoting-style=escape`, libarchive's `-tvv`; both parsers tested on recorded output). A host with
  no shell or no `tar`: the bytes are streamed through this machine, and the row says how much will be read.
- The index has zip's bounds (200,000 entries, 64 MiB of names); past either the listing stops, refused with the number.
- The index is kept for the process, keyed by host, path, size and time, so going back in costs nothing.
- One file is taken out by the host's `tar -xOf` in the same way.

### 4.3 Names that must not act
An entry name is data. `..`, absolute paths, a drive letter, a NUL, an empty part, a control character and a
duplicate are shown under a safe name with a mark, and are never used as a path on any disk: a file taken out is
written to `<temp>/<number>/<its last part, made safe>`. Links inside are listed as links and never followed out
of the archive. Device entries are listed and not taken out. Taking out
stops, and the file is removed, at the first byte past the size the index promised. What one mount has taken out is
counted: a file, or a copy out, that would take it past 1 GiB asks first, saying the size and the room left, and
nothing is taken out that would leave the disk under 1 GiB free.

## 5. The temporary folder

`<state>/archives/<random>/`, 0700, on this machine, made at the first file taken out, one per mount. It holds a lock
file taken for the life of the process (`cache::Locked`).
- Every user of the mount holds it: the panels, a viewer, a running operation, and a closed viewer whose Save or export
  is still being written (`Leftover`, `browser.rs:885`). The folder is removed when the last one lets go, never by a
  count of what is on screen; at a normal exit after the browser has waited for its writes, as it does today.
- At a start, a folder there whose lock is free belongs to a run that ended: it is removed. Nothing outside
  `<state>/archives` is ever looked at, and a folder without the lock file is left and named.
- Unsaved edits of a file inside live in 07's journal as any file's do, keyed by the archive's path and the
  entry's, never in this folder: a crash loses no edit when the folder goes.

## 6. Writing (`[rw]`)

- **The key** is Cmd/Ctrl+T in the list and the archive's preview (free in every context **[S]**), and a click on the
  mark. The mode is the mount's: it ends when the browser leaves the archive, and is `[ro]` again next time.
- **When**: once at the end of an operation, not once per file: F5 of a hundred files is one update. The layer's
  write calls only stage changes in the mount; the worker that ran the operation then calls the mount's `commit`
  — after `fileops::run` returns (the one place it is called, `browser.rs:437-448`) and after a viewer's or editor's
  Save — and its result is the operation's: a failed commit reports every item as not done, the archive untouched. Esc
  before the commit drops what was staged. The status row says `updating down.zip 40%`; a second operation waits.
- **How**: a new archive is staged beside the old one, checked, and put in its place by the guarded replace of 07
  §4 (fingerprint compared, atomic, owner and mode kept).
  - zip: entries that did not change are copied as they are, still compressed; on a remote by the server
    (`copy-data`), so only the new bytes and the new directory cross the network. sopen's copy call takes a file's
    first bytes only today (`PatchFs::copy`, `remote/patch.rs:303`), while the SFTP request itself carries both offsets:
    ARC-rw adds a ranged one. A server without `copy-data` (OpenSSH before 9.0) has the tar family's rule below. A
    removed entry's bytes are not carried over. The staged file's directory is read back and compared before the
    replace.
  - tar family: rewritten in one pass; on a remote through this machine up to 256 MiB, refused with the cost above
    it (07's rule for a rewrite).
- **The original first**: the visit's first update keeps it on its own host as `.<name>.sopen-backup-<UTC stamp>`, named
  on the status row. The name is created exclusively, never over anything (`-2`, `-3`, … when it is taken). It is a copy the host makes itself (a clone or a plain copy here, `copy-data` there), so a program that
  still has the old file open cannot change it. Its fingerprint is compared with the mount's after the copy. Where the
  host cannot copy, the bytes go through this machine up to 256 MiB; past that, or with no room, the update is refused.
- **Refused**: a changed fingerprint (AR11), a signed package (`.apk .aab .ipa .xpi`: changing one breaks its
  signature, so it asks once and says so), an encrypted archive and a multi-disk zip. An archive inside an archive (§3)
  opens `[ro]` and Cmd/Ctrl+T there says that it stays so.
- **One archive per operation**: a move from one `[rw]` archive into another is refused, and the status row says to copy
  and then delete; a copy between two archives updates only the one it goes into.
- **What is kept** of each entry: name bytes, time, mode, comment, extra fields. A changed file keeps its name and
  mode and gets the time of the Save.

## 7. Terminal and window

The list, the mark and the preview are cells, so both backends show them alike (10). The mark sits after the path
in the frame's title. `SOPEN_LIST=1 sopen host:/x.zip/` lists the inside, and a path into an archive opens from the
command line: `sopen ~/Downloads/down.zip/a.html`.

## 8. Limits said out loud

- A compressed tar on a slow host is as slow as its decompression; the row shows bytes read of the total.
- A page inside an archive has 09's rules: its folder is the archive's root, and nothing outside it is served.
- F4's hand-off to VS Code or Zed is not offered inside an archive: they need a path on a disk.
- The git panel and the directory tree treat an archive as a file.

## 9. Decisions (reversible)

| # | Decision | Why |
|---|---|---|
| D1 | A layer under the file traits, not an "archive mode" in each window | every viewer, the page server and the file operations work inside at once; one place to test |
| D2 | sopen reads zip and tar itself; the host's `tar` only lists and takes out of a remote tar | zip needs a few KiB from anywhere; a remote tar.gz would otherwise cross the network whole |
| D3 | Only what is opened or copied is taken out, not the whole archive | the owner's "임시 폴더" without unpacking 5 GB to look at one page |
| D4 | One update per operation, at its end | "자동으로 업데이트", without a rebuild per file |
| D5 | Office files count as zip | today they open only a hex dialog; their pictures and text are then reachable |
| D6 | The backup sits beside the archive on its host, as a copy and not a hard link | a download would cost its size; a link is the same file, which a program that has it open can still change |

## 10. Units (WIP 1, each its own PR and prerelease)

In this order; each needs the ones above it, and each leaves the tool whole if the next never comes.

| Unit | What | Receipt |
|---|---|---|
| ARC-zip | `Layered`, mounts, the zip index, preview and Enter, the path, viewers, copying out, the temporary folder and its removal, §4.3; `[ro]` only | AR1–AR6, AR8 local; AR7's zip row: bytes read for a listing of a 1 GiB remote zip |
| ARC-tar | the tar family, local and remote; one-file compressions | AR1–AR7 on `.tar`, `.tar.gz`, `.tar.zst`; bytes that crossed for a remote 1 GiB `.tar.gz` |
| ARC-rw | Cmd/Ctrl+T, `commit`, the ranged server copy, zip updates, backup, conflict | AR8–AR11 on a zip, local and remote; the untouched entries byte-identical |
| ARC-rw-tar | updates of the tar family | AR9–AR11 on `.tar.gz` |
| ARC-more | `bsdtar` kinds, nested archives | AR1–AR5 on `.7z`, `.iso`, a zip in a zip |

Tests every unit owes: a hostile-name corpus (§4.3), a truncated and a corrupted archive at every 64th byte, an
entry that unpacks past its size, a `kill -9` between each step of an update, and the remote half against the real
`sftp-server`.

## 11. Tensions

- 02 §4 and 08 §3 say a binary file previews as hex or a card; for the kinds in §2 this document wins once ARC-zip
  ships, and that PR rewrites their rows.
- 04 §3 lists "pack" as out of scope. Making a new archive from files stays out: the owner asked to browse and
  change existing ones.
- D6 leaves a hidden file beside the archive until the owner deletes it, as a remote media Save does today.
