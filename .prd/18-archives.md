---
title: sopen — an archive is a folder
type: spec
tags: [sopen, spec, xtools, archives]
---

# 18 — An archive is a folder

Status: planned (2026-12-23). Nothing here is built. Answers message 40 item 7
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
| AR2 | Enter on it | the list goes in; the path reads `…/Downloads/down.zip [ro]`; `..` and Backspace at its top go back out with the bar on `down.zip` |
| AR3 | Enter on `a.html` inside | the page with its own CSS and pictures from the archive; the title reads `…/Downloads/down.zip/a.html` |
| AR4 | an image, a video, a text and a binary inside | the same viewer each has outside, on the same keys |
| AR5 | F5 on files and folders inside, the other side a normal folder | they are copied out, never over anything, with the report of 04 §5 |
| AR6 | leave the archive, or quit | no temporary folder of that visit is left on any machine; after `kill -9`, or a quit while a file was still being taken out, the next start removes it |
| AR7 | the same on `host:/…/down.zip` and `host:/…/logs.tar.gz` | the same; what crossed the network is on the status row of a receipt (AR7's numbers: §4) |
| AR8 | a write key inside while `[ro]` | nothing changes; the status row says `[ro] — Cmd/Ctrl+T makes this archive writable` |
| AR9 | Cmd/Ctrl+T, or a click on `[ro]` | the mark reads `[rw]`; F2, F5 and F6 into it, F7, F8, an editor's Save and a viewer's Save each update the archive by themselves when the operation ends |
| AR10 | the first update of a `[rw]` visit | the original is kept beside the archive first, and the status row names the copy |
| AR11 | `[rw]`, and another program changes the archive meanwhile | the update is refused, the archive untouched, the changes kept and offered |

## 2. Which files are archives

By name first, since the list knows no more than the name (`Browser::enter`, `browser.rs:2381`): a file named as below
is tried as that kind. Where its bytes are not one, it opens as it does today and the status row says so. A file of
another name whose first bytes are a zip's is offered on the status row of its hex view, not entered by itself.

| Kind | Names | Read by | Writable (`[rw]`) |
|---|---|---|---|
| zip | `.zip .jar .war .apk .aab .ipa .whl .xpi .vsix .epub .cbz .nupkg` | sopen (the central directory) | yes |
| tar | `.tar` | sopen (its headers) | yes |
| compressed tar | `.tar.gz .tgz .tar.bz2 .tbz2 .tar.xz .txz .tar.zst .tzst` | one decompress pass (§4.2) | yes, up to 256 MiB unpacked work through this machine on a remote |
| one compressed file | `.gz .bz2 .xz .zst` that is not a tar | a folder holding that one file | no |
| others | `.7z .rar .iso .cpio .deb .rpm .cab` | the host's `bsdtar` (libarchive) when it has one; else the hex viewer as today, saying what is missing | no |

Enter goes in; F3 on an archive opens the hex viewer Enter opens today, so nothing is lost. An encrypted zip entry, or one packed by a method sopen does not unpack, lists with a mark and
refuses to open, naming why; no password is asked in this version.

## 3. How it is built: a mount, and what is taken out

A file at a revision already works this way (03 §6.2): git's bytes are written into a private folder of this window
(`cache::RevisionSpace`, `cache.rs:741`), and the ordinary viewer for its kind opens that copy read-only
(`Browser::start_open_with` with `ReadOnly { title, edit }`, `browser.rs:1367`) **[S]**. An archive's file
does the same, which is also the owner's own picture of it ("임시 폴더 만들어서"):

- **`Mount`**: one archive entered or previewed: its host and absolute path, its kind, its fingerprint at open, its
  index, its mode (`[ro]` / `[rw]`), its space (§5) and one connection of its own, from the browser's `connect`. The
  browser's panels, viewers and operations share it (`Arc`). A panel is inside an archive only because it holds a mount;
  nothing guesses from a path, so a real folder called `x.zip` stays a folder.
- **A panel inside** shows the mount's folder: rows from the index, no request to the host. `relist`, Enter, `..` and
  Backspace ask the mount first; leaving at its top is today's `up` (the parent, the bar on the archive).
- **Enter or a preview on a file inside**: the entry is taken out into the space on a worker, with an opening's progress
  and Esc, and the copy is opened as this machine's file, its title the archive's path and the entry's: read-only while
  the mount is `[ro]`, writable while it is `[rw]` (§6). A viewer keeps the mode it was opened in; the mode is changed
  in the list, and the file opened again. The viewers and both backends are the same for a local archive and a remote
  one. Three things are added to the revisions' route:
  - a shown name that the image, media and hex windows use in place of the copy's path, which only the text window does
    today (`view_set.rs:504`; `image.rs:2564`, `media.rs:2579`, `hex.rs:2408`);
  - the read-only reason as a parameter (today it says "a file at a revision");
  - a preview's hand-over to Enter's viewer that keeps the copy's path, its local connection, the title and read-only.
    Today it hands over a writable viewer on the host's connection (`browser.rs:2088-2140`, `:2412-2432`), so an edit
    would be saved into the copy and go with it.
- **A preview never asks.** It takes out an entry of at most 64 MiB unpacked, and of a remote archive at most 32 MiB
  packed; past either it is the info card with `Enter opens it` (`prepare.rs:1027`).
- **A preview of an archive** is a new kind of preview: its top folder's rows, drawn by the list's own code, taking
  no input (02 §4.4). Today the other side has no view of a folder under the bar (`view.rs:183`), so this is new for
  archives only; folders keep what they do.
- **A page inside** needs its neighbours, which are not on the disk. It is served over the mount by the page server's
  remote route, which reads through a `RemoteFs` (`stream/page.rs` `serve`): a small **`ArchiveFs`** answers `realpath`,
  `stat`, `list_entries` and `into_ranged` from the mount, taking a neighbour out when the page asks for it. The
  page's root is the archive's top, never a folder above it (`page::root` is given the mount's).
- **Copying out** (F5) uses the same `ArchiveFs` as the source of `Hosts::Two`: today one host means `Hosts::Same`
  (`browser.rs:437`), so a side inside a mount is asked first. A rename or a server-side copy never crosses the edge.
- **What does not apply inside**: git detection is not asked (it would fail on a path below a file); the tree (F10) opens
  at the archive's own folder; F4 and Shift+F4 to VS Code or Zed say why not; a switch to another machine (F12) lands
  on the archive's folder with the bar on it.
- **Archives inside archives**: the inner one is taken out and mounted from the copy, always `[ro]`.

What this costs: a file inside is unpacked whole before its first screen, a video in a remote zip too. A deflated entry
cannot be read from its middle, and one that is stored could be; reading those in place is left out until asked for.

## 4. Reading

### 4.1 Zip
The end record and the central directory only: the last 65,557 bytes (an end record with the longest comment), then the directory's own bytes, by positional reads on
the mount's connection (`into_ranged` on a remote, the file itself here). Bounded at 200,000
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

A space as the revisions have, `<cache>/.archives/<random>/` (0700, each file in a numbered folder, 0600), one per mount,
made when the first file is taken out, its lock beside it (`cache::Locked`). The type is shared with `RevisionSpace`, so
its rules hold: it removes only while the path still names the folder it made, and making one first sweeps the folders
under `.archives` whose lock is free or gone. Nothing else on the disk is ever swept.
- The mount removes it when its last holder lets go: the panels, a preview, a viewer (its `hold`), a running operation,
  a page's server, and a closed viewer whose Save is still being written (`Leftover`, `browser.rs:861`). At a normal exit
  the browser waits for its writes first, as it does today. A thread nobody waits for may outlive `main`: its folder
  goes at the next start, as after `kill -9`.
- A start sweeps on the thread that sweeps old previews now (`browser.rs:1190`), so AR6 holds without entering an archive.
- In `[rw]` an edit not saved yet is in 07's journal, keyed by the archive and the entry, never by the copy's path: a
  crash loses no edit when the folder goes.

## 6. Writing (`[rw]`)

- **The key** is Cmd/Ctrl+T in the list inside the archive (free there **[S]**), and a click on the mark. The mode is the mount's: it ends when the browser leaves the archive, and is `[ro]` again next time.
- **When**: once at the end of an operation, not once per file: F5 of a hundred files is one update.
  - A file operation into, inside or out of the archive runs over the `ArchiveFs`, whose write calls only stage changes in
    the mount; the worker that ran `fileops::run` (`browser.rs:438` and `:448`) then calls the mount's `commit`.
  - A viewer's or editor's Save commits as its own last step, **before** the copy is replaced: the copy's file layer
    puts the staged bytes into the archive first, and fails its replace when that commit fails. The other order would lose
    edits: the journal goes and the window reads as saved as soon as the copy is replaced (`image/file.rs:214`,
    `image.rs:3565`, `hex.rs:3092`). The layer covers both replaces, `rename_over` (`remote/mod.rs:763`) and the editor's
    `exchange` (`remote/mod.rs:910`), commits once per Save, and gives the mount the new archive's fingerprint. Save copy
    and Export publish a new file beside the copy instead of replacing it, in a folder that goes: they stay off for a file
    inside, saying why; Save As stays. A closed viewer's Save is waited for with its commit. Such a viewer is opened
    writable only while the mount is `[rw]`.
  - A failed commit is the operation's result: every item not done, the archive untouched, a viewer's edits still
    unsaved. Esc before the commit drops what was staged. The status row says `updating down.zip 40%`; a second
    operation waits.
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

## 7. Terminal, window and command line

The list, the mark and the archive's preview are cells, so both backends show them alike (10). The mark sits after the
path in the frame's title. Paths are written as everywhere in xtools, whole from `/` (D7).
`sopen x.zip` and `sopen host:/x.zip` open the browser inside it, as a folder's path does (`--hex` keeps the hex window);
`sopen x.zip/a.html` opens that file: where the path does not resolve, the nearest part of it that is a file and an
archive is looked at. `SOPEN_LIST=1` lists the inside.

## 8. Limits said out loud

- A compressed tar on a slow host is as slow as its decompression; the row shows bytes read of the total.
- A page inside an archive has 09's rules, with the archive's top as its root; nothing outside it is served.
- A big file inside is unpacked whole before it shows (§3); past 1 GiB it asks (§4.3).
- The git panel and the directory tree treat an archive as a file.

## 9. Decisions (reversible)

| # | Decision | Why |
|---|---|---|
| D1 | A file inside is taken out and opened as a read-only local copy, not streamed through a layer under every viewer | viewers open a local file by its path, not through the file traits (some 30 places), so a layer would work for remote archives only; the revision files already prove this route |
| D2 | sopen reads zip and tar itself; the host's `tar` only lists and takes out of a remote tar | zip needs a few KiB from anywhere; a remote tar.gz would otherwise cross the network whole |
| D3 | Only what is opened or copied is taken out, not the whole archive | the owner's "임시 폴더" without unpacking 5 GB to look at one page |
| D4 | One update per operation, at its end | "자동으로 업데이트", without a rebuild per file |
| D5 | Office and OpenDocument files open as they do today, though they are zips | a document is not an archive to the person who opens it, and the owner named zip and tgz; ARC-more may offer their inside |
| D6 | The backup sits beside the archive on its host, as a copy and not a hard link | a download would cost its size; a link is the same file, which a program that has it open can still change |
| D7 | A path inside is spelled as the browser spells every path, not with the owner's `~` | the archive's name in the middle of the path is what the example shows; a path that changed its spelling on entering an archive would read as another place |

## 10. Units (WIP 1, each its own PR and prerelease)

In this order; each needs the ones above it, and each leaves the tool whole if the next never comes. Until their units
land: AR8's line is `[ro]` alone, without the key; F5 out of an archive and F4 on a file inside say why not; a page file
inside opens as its source, saying so; `sopen x.zip/<text file>` opens the viewer, not the editor.

| Unit | What | Receipt |
|---|---|---|
| ARC-zip | `Mount`, the zip index, the preview and Enter, the title and `[ro]`, the viewers on a taken-out copy, the space and its removal, §4.3; the command line; `[ro]` only | AR1, AR2, AR4, AR6, AR8 local and remote; bytes read to list a 1 GiB remote zip |
| ARC-fs | `ArchiveFs`: pages with their neighbours, copying out (F5) | AR3, AR5 local and remote |
| ARC-tar | the tar family, local and remote | AR1–AR6 on `.tar`, `.tar.gz`, `.tar.zst`, local and remote; bytes that crossed for a remote 1 GiB `.tar.gz` |
| ARC-rw | Cmd/Ctrl+T, `commit`, the ranged server copy, zip updates, backup, conflict | AR8–AR11 on a zip, local and remote; the untouched entries byte-identical |
| ARC-rw-tar | updates of the tar family | AR9–AR11 on `.tar.gz` |
| ARC-more (after the rest of message 40: the owner named zip, the tar family and writing) | `bsdtar` kinds, nested archives, one-file compressions, a document's inside | AR1–AR5 on `.7z`, `.iso`, a zip in a zip |

Tests every unit owes: a hostile-name corpus (§4.3), a truncated and a corrupted archive at every 64th byte, an
entry that unpacks past its size, a `kill -9` between each step of an update, and the remote half against the real
`sftp-server`, its listing connection included (the browser fixtures give a local one even for a remote host).

## 11. Tensions

- 02 §4 and 08 §3 say a binary file previews as hex or a card; for the kinds in §2 this document wins once ARC-zip
  ships, and that PR rewrites their rows.
- 04 §3 lists "pack" as out of scope. Making a new archive from files stays out: the owner asked to browse and
  change existing ones.
- D6 leaves a hidden file beside the archive until the owner deletes it, as a remote media Save does today.
