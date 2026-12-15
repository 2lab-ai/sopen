# sopen

**Open a file or folder on another machine as if it were local. Same syntax as `scp`; the remote needs only sshd.**

`sopen` is the command; xtools is the multi-function tool it opens — a two-panel file browser with
a git panel and a directory tree, a text viewer and editor, image, video, audio and hex editors, and
a web view. One tool with the same keys, in a window or in the terminal, on this machine's screen or
another's.

<p align="center">
  <a href="#streaming-any-file-however-big-opens-at-once">streaming</a> · <a href="#on-another-machines-screen---target">--target</a> · <a href="#back-to-the-machine-you-came-from-sopen-b">sopen B</a> · <a href="#folders-the-file-browser-with-git">folders and git</a> · <a href="#text-the-viewer-and-xtoolss-editor">text and the editor</a> · <a href="#web-pages-sopen-url">web pages</a> · <a href="#images-crop-pixelize-paste-save-back">images</a> · <a href="#video-and-audio-cut-on-the-timeline-save-back">video and audio</a> · <a href="#big-and-binary-files">big files</a> · <a href="#in-the-terminal---tui">--tui</a> · <a href="#from-the-command-line-sopen-cut-sopen-stems---app">cut and stems</a> · <a href="#install">install</a> · <a href="docs/README.md">docs</a>
</p>

[![sopen: the tutorial and 13 demos at 2lab.ai/sopen, with English and Korean captions — over a terminal on laptop where "sopen --target laptop dashboard.png" was typed on server, and the image window it opened on laptop's screen](screenshots/sopen-film-poster.png)](https://www.2lab.ai/sopen)

<p align="center"><sub>▶ <a href="https://www.2lab.ai/sopen">The tutorial and a short demo of each part</a>, recorded on the real sopen with demo data, with English and Korean captions.</sub></p>

```sh
sopen myserver:~/project             # a folder → the xtools file browser: two panels and the git panel
sopen myserver:/etc/app.conf         # text, typed in a terminal → xtools's editor; sopen returns when you leave it
EDITOR=sopen git commit              # …so sopen works as $EDITOR
sopen myserver:/tmp/shot.png         # an image → crop, pixelize, cut / copy / paste, save back
sopen myserver:/tmp/talk.mp4         # a video → play, cut / copy / paste on the timeline, crop → save back or export
sopen myserver:/tmp/a.mp3            # audio → cut / copy / paste, mono → stereo → save back or export
sopen myserver:/srv/disk.img         # anything else → asks: the hex editor (the default) or save it to a path
sopen http://127.0.0.1:3000/         # a web address → the page in an xtools window
sopen --tui myserver:~/project       # the same file browser in this terminal; F12 moves it into a window
sopen --target laptop myserver:/tmp/a.mp3   # any of these on laptop's screen instead of this one
sopen cut myserver:/tmp/talk.mp4 1:05 1:20  # a clip next to the original
sopen stems myserver:/tmp/a.mp3      # voice and music → two new files next to it
```

Same syntax as `scp`. Uses your `ssh` and `~/.ssh/config`; the remote needs nothing but sshd.

## Streaming: any file, however big, opens at once

[![scp and sopen side by side, both started on the same 24 GB video on the same server over the same 100 Mbit/s link, 29.5 s after Enter: on the left scp has copied 331 MB (1 %) at 11.4 MB/s with 33:30 to go, so nothing can play yet; on the right sopen is playing the video at 0:50:02, after a jump to minute 50](screenshots/streaming-24gb-video.png)](https://www.2lab.ai/sopen#streaming)

A remote file is never copied first just to be looked at. Every viewer — video and audio, the hex
editor, the text viewer and editor, images — reads what is on screen and a little around it, then
the rest as you move, like a video stream: however big the file, it shows at once. Measured from
one server over a link held to 100 Mbit/s:

| Opening | Copied first with `scp` | With `sopen` |
| --- | --- | --- |
| a 24 GB video | 34 min before the first frame | playing 0.5 s after Enter, 2.3 MB read; at minute 50 one second after the click |
| a 24 GB disk image, in the hex editor | 36 min | the first screen after 64 KiB; 20 GB in, 192 KiB read in all |
| a 182 MB log with a 150 MB line, in the text viewer | 15 s | the first screen after 64 KiB; line 400,001 after 32 MB |
| a 10240×5760 JPEG of 18.8 MB | 1.6 s | the whole picture 0.8 s after Enter, sharpening as the rest arrives |

<sub>The `scp` times are each file's size at the 11.4 MB/s `scp` showed on that link; the `sopen`
bytes are sopen's own stream counters. ▶ <a href="https://www.2lab.ai/sopen#streaming">The
comparison, recorded</a> on the real sopen in two Linux containers.</sub>

## On another machine's screen: `--target`

![A terminal on the machine laptop: "ssh server", then on server "cd report && ls" lists dashboard.png, and "sopen --target laptop dashboard.png"; beside the terminal, on laptop's own screen, the xtools image window has opened on the server's dashboard.png](screenshots/target.png)

You sit at one machine and work on another over ssh. Tell sopen there which screen is yours, and a
file you open on the server shows up on your screen, in xtools, read from the server as it is.
`laptop` runs its own installed sopen (it gets `--here`, so it never sends the file on again); the
file's machine still needs only sshd.

```sh
sopen --target laptop ~/report/dashboard.png    # typed on the server: opens on laptop's screen
sopen config target laptop                      # from now on `sopen SOURCE` opens on laptop
sopen --here ~/notes.txt                        # …but this one here
sopen --tui --target laptop ~/src               # the file browser in this terminal; F12 moves it to a window on laptop
sopen --target laptop http://127.0.0.1:8000/    # a page served here, in xtools on laptop, through an ssh tunnel
```

From `sopen --tui` with a target, `F12` opens the window on that screen at the same folders, bars,
selections, open dialog and viewer, and `F12` there — or closing the window — brings the terminal
back with what was done in it. Unsaved edits are asked about first, a running copy or save is
waited for, and `Ctrl+C` in the waiting terminal ends the window there — or leaves it open if it
has unsaved edits. The target reaches this
machine's files by its own ssh, by this machine's short host name. Details:
[docs/target.md](docs/target.md) and [docs/tui.md](docs/tui.md).

## Back to the machine you came from: `sopen B`

```sh
sopen myserver                    # log in as `ssh myserver` does (a Host alias in ~/.ssh/config)
sopen ssh myserver                # the same login, whatever the name (even with a file of that name here)
sopen ssh myserver make test      # a command there, as `ssh myserver make test` runs it
# then, in that session on myserver:
sopen ~/report/dashboard.png      # opens on the machine you typed `sopen myserver` on
sopen --here ~/notes.txt          # …but this one on myserver (sopen installed there, not only the client)
```

`--target` needs the server to reach your machine by ssh. When it cannot — it has no way to reach
your machine, or may not connect to it — log in with `sopen B` instead of `ssh B`. It is the same
login: your ssh config, keys and jump hosts, a terminal, your login shell. Inside it, `sopen FILE`
opens FILE on the machine you came from, in xtools, read from B over that same login; B never
connects to that machine and is never told how to reach it. The `sopen` on B waits while the window is
open, says `opened on <your machine>` and exits with its code.

How it differs from `ssh B`:

- `sopen B` is the login only when B is the one argument, has no `:` or `/`, nothing is at `./B`,
  and B is a literal `Host` name in `~/.ssh/config` (or a file it `Include`s); otherwise it opens
  the file `B`, or a new text file, as before. `sopen ssh B` is always the login.
- Ports, users, jump hosts and other ssh options live in `~/.ssh/config` under the alias:
  `sopen ssh -p 2222 B` is refused.
- The first session puts a small static client on B, checked by its hash, under
  `~/.local/share/sopen/remote/`; later sessions reuse it. Only when B has no sopen of its own and
  `~/.local/bin` is on its login PATH, `~/.local/bin/sopen` is added — never over anything — so a
  shell started before the session finds `sopen` too. Nothing else is ever installed on a remote.
- A shell started before the session (a tmux pane) reaches it with `sopen --target origin FILE`,
  or with the client's own path, which the session's first line prints; where B has only the
  client, a plain `sopen FILE` there finds the session too.
- The client only opens files on your machine. `--here`, `--app` and sopen's other commands need
  sopen itself installed on B (`brew install 2lab-ai/tap/sopen-preview`), to which the client
  hands them; with only the client they are refused (`this sopen only opens files`). With sopen
  installed on B, `--here` keeps an open on B.
- sopen keeps its own ssh connection, with a keepalive (a link down for about 30 s ends the
  session); `/etc/motd` is printed, PAM's messages and "Last login" are not.

What B can do through the session — open B's own existing files in sopen's windows on your screen,
where you may edit them and save them back to B, and show a page B serves on its own loopback
(`sopen http://127.0.0.1:5173/` in the session: your screen shows the page as B reaches it, in
sopen's address window, through a tunnel over the session that closes with the window) — and what
it cannot:

- no other address, `host:path` or `--app` (refused; sopen installed on B names `--here`, which
  does them on B), and none of your machine's files (`origin:path` is refused);
- a page from B reaches nothing on your machine but its tunnel: other addresses it asks for are
  blocked (counted on the window's bar), a link out is not opened, never your browser;
- no editor outside sopen, no other app, no browser, no git on your machine;
- at most four opens at once and 30 a minute; a file not there yet is refused — `sopen --here`
  makes a new text file on B, in its editor, where sopen is installed there and runs on a terminal;
- `Ctrl+C` on B closes only its connection: the window stays, with any unsaved edits.

Shells: in fish, and in any shell when B has no sopen or a sopen with this feature, a plain `sopen`
reaches your machine. With an older sopen on B and bash or zsh, whose startup may put it first on
PATH, the session's first line says what to do: `sopen update` there, or the client's path with
`--target origin`. Details: [the spec](.prd/16-sopen-ssh.md).

## Folders: the file browser, with git

```sh
sopen myserver:/srv/app        # two panels on the folder, as in Total Commander
```

![The xtools file browser on /srv/app: the left panel lists the folder (.git, assets, docs, src, tests, .gitignore, Cargo.toml, README.md, server.log) with the bar on "..", and the right panel is the repository's git panel: the uncommitted changes on top, a stash, the branches feature/tags, main, fix/empty-title and feature/search, the tags v0.3.1, v0.2.0 and v0.1.0, the lanes drawn in text cells, and "17 commits · all loaded"](screenshots/browse-git-graph.png)

<sub>Every screenshot is the real app, recorded in a Linux container with demo data under `/srv`.</sub>

Rest the bar on a file and the other side previews it; `Enter` opens it in the viewer for its kind.
`F5` / `F6` copy and move (to a `host:/path` too) and `F7` makes a folder, never over anything; `F8`
deletes, asking first — a local entry into the Trash. `F9` puts two folders side by side, `F10`
shows the directory tree with the size of every folder.

Inside a git work tree the other side is the repository's git panel: the graph, with branches, tags,
the stash and the uncommitted changes on top. `Enter` on a commit shows its details and the files it
changed, `Enter` on a file its diff; a file's `F10` menu has the file as it was at that commit, the
version before, and its diff against your working file now. Every Git Graph action is there —
cherry-pick, rebase, branch, reword, drop, and free history editing up to a planned `rebase -i`
(`⌘E`) — each shown first in a dialog with the exact git command lines and the backup refs it
writes; `⌘Z` undoes the newest backup. It runs the host's own `git`; nothing is installed.

<p align="center">
  <img src="screenshots/git-file-menu.png" width="49%" alt="The git panel with the commit 8603a0fd &quot;Graceful shutdown on SIGTERM&quot; open below the graph: its parents, author, date and the changed file src/notes.rs (+1 -0), and that file's menu open: File at this revision (Shift+F3), Version before, Diff against the working file, Repository…">
  <img src="screenshots/git-cherry-pick.png" width="49%" alt="The git panel's dialog &quot;Cherry-pick 1 commit onto main&quot; over the graph: the options Record origin (-x) and Don't commit, the change &quot;main: + 8603a0fd&quot;, the command it runs, &quot;git cherry-pick 8603a0fd50f7…&quot;, and the buttons Run and Cancel">
</p>

The panels, the git panel and history editing, the directory tree, file operations and every key:
[docs/file-browser.md](docs/file-browser.md).

## Text: the viewer and xtools's editor

```sh
sopen myserver:/etc/app.conf     # typed in a terminal: the editor on it; sopen returns when you leave it
EDITOR=sopen git commit          # so sopen works as $EDITOR
```

![xtools's editor on /srv/app/src/notes.rs: the title row's menus File, Edit, Search, Block, Git and Options; the list narrowed to a column at the left with its Dir and Git tabs; the Rust source highlighted, with a line added at the end and the last lines selected; the status row reads Insert Indent, Rust, UTF-8, LF and "unsaved — kept"](screenshots/editor.png)

`Enter` on a text file opens the viewer, which reads a chunk at a time: a 182 MB log with a 150 MB
line opens at once, wrapped, anywhere in it, and an old encoding such as CP949 reads as sopen
guesses it (`F8` picks another).

`F4` edits the file right there, in xtools's own editor: the list narrows into a column with Dir and
Git tabs, and the keys are Turbo C's — `F10` for the menus, `F2` saves, `⌘F` finds and replaces,
`⌘K` marks blocks, `Shift` with a move selects, `Tab` indents the selected lines. A remote file is
edited on the stream its preview already read. Save writes back only if the file has not changed
meanwhile (otherwise Reload · Overwrite · Save As… · Cancel); unsaved edits are kept on this
machine, and after a crash the next `F4` offers them back (Restore · Later · Discard).

`sopen file.txt` typed in a terminal opens the same editor — in a window, or in the terminal where
there is no display — and returns when you leave it (`Esc`, asking first about unsaved edits), so
`EDITOR=sopen` works. `sopen new.txt`, a name not there yet in a folder that exists on the machine the
editor runs on, opens it empty, and its first Save creates it — never over a file that appeared
meanwhile. With its input or output not a terminal (a pipe, a launcher), text goes to VS Code / Zed,
as `Shift+F4` does. Details: [docs/editor.md](docs/editor.md) and
[the text viewer](docs/file-browser.md#the-text-viewer).

![The xtools text viewer on /srv/data/app.log (401,001 lines, 181.6 MB, plain text, UTF-8) at line 400001 of 401001: one log line, "2026-11-25T10:00:00.000Z WARN payload" and then x after x, wrapped over every row of the window; the title row offers 1 Text · 2 Hex · 3 Raw](screenshots/text-giant-line.png)

## Web pages: `sopen URL`

```sh
sopen http://127.0.0.1:3000/                     # the page in an xtools window; sopen returns when it closes
sopen --target laptop http://127.0.0.1:3000/     # this machine's dev server, on laptop's screen, through an ssh tunnel
sopen --browser http://127.0.0.1:3000/           # the default browser instead
```

<p align="center">
  <img src="screenshots/web-page.png" width="49%" alt="sopen http://127.0.0.1:8000/ in an xtools Web Page window: a dev server's page, notes-api v0.3.1, with the cards Notes 1216, Requests / min 42 and Status healthy and the line &quot;Scripts: on — counted in this page&quot;; the top bar says scripts ON and the F-key row offers 2 JS off and 3 Exit">
  <img src="screenshots/page-preview.png" width="49%" alt="The xtools file browser on /srv/site with the bar on index.html: the other side previews the file as its page, scripts off, so the Notes card shows a dash and the page says &quot;Scripts: off&quot;">
</p>

An `http://` or `https://` address opens in an xtools window with its scripts on (`F2` turns them
off), kept to the address's origin — a link elsewhere goes to the default browser — and sopen
returns when the window is closed (`Esc`); `⌘R` reloads. With a target, a loopback address
(`localhost`, `127.x.y.z`, `[::1]`) is served from this machine through an ssh tunnel of its own,
closed with the window there. In the file browser an `.html` or `.htm` file previews and opens as
its page, scripts off (`1 Page · 2 Hex · 3 Text`). macOS draws pages with its WebKit, Linux with
WebKitGTK 4.1; without a web engine a page shows its source and an address goes to the default
browser. Details: [docs/urls.md](docs/urls.md).

## Images: crop, pixelize, paste, save back

```sh
sopen myserver:/tmp/shot.png
```

![The xtools image window on a 1920×1080 PNG at 75 %: a 335×180 rectangle over the account names, pixelized in 16 px blocks; the toolbar holds Crop, Pixelize, the block-size slider at 16, Undo, Redo, Save and Save copy, then the Paste choice (Stretch, Fit, 1:1) and the Background and Text colours; the status row says the edit is unsaved and already kept on disk](screenshots/image-pixelize.png)

The picture opens as large as it fits; `F` shows it full screen, `0` fills the screen instead (the
longer side cut), `A` is 100 %, `+` / `-`, the wheel and a pinch zoom, a right-drag moves it, and
`←` / `→` go to the folder's previous / next image; `R` / `L` turn it 90° (Save writes a JPEG's or
TIFF's turn into its orientation tag, the picture's bytes untouched). Drag a rectangle, then `C`
crops, `P` pixelizes, and `⌘X` / `⌘C` / `⌘V` cut, copy and paste a picture or text into it (Ctrl on
Linux).
`⌘S` backs the original up locally and saves over the remote file in the same format; `⇧⌘S` writes
`<name>.edited.<ext>` next to it; `⌥⌘S` a new file on this machine. Details:
[docs/images.md](docs/images.md).

## Video and audio: cut on the timeline, save back

```sh
sopen myserver:/tmp/talk.mp4
sopen myserver:/tmp/a.mp3
```

![The xtools audio window on a 19-second mono 44100 Hz file: a green waveform with the stretch from In 0:06.35 to Out 0:10.94 (4.59 s) selected, and the buttons Play, In, Out, Undo, Redo, Mono → Stereo, Save, Save As… and Export](screenshots/audio-select.png)

A video loops (`⇧L` turns it off) and has the image's view keys: `F` full screen, `0` fill, `A`
100 %, `+` / `-`, the wheel; `R` / `L` turn it 90° (Save writes a turn alone into an MP4's or MOV's
display matrix or an MKV's or WebM's roll, nothing re-encoded; an AVI or MPEG-TS, and a turn with
other edits, are re-encoded turned). Drag on the timeline to select a stretch; `⌘X`, `⌘C` and `⌘V` cut,
copy and paste it, and playback shows the edit at once. ffmpeg renders only when you Save — over the original, which is kept first
— or Export (`E`: `<stem>.cut-<in>-<out>.<ext>` next to it). `M` turns a mono sound into stereo; on
video a rectangle crops what Export writes. A remote file plays without being downloaded. Details:
[docs/video-audio.md](docs/video-audio.md).

## Big and binary files

```sh
sopen myserver:/srv/data/backup-2026-11.img   # a dialog first: hex editor (Enter), Save to…, Cancel
sopen --hex myserver:/srv/notes.txt           # any file straight in the hex editor
```

![The xtools hex editor on /srv/data/backup-2026-11.img, a 25.8 GB (24 GiB) disk image, gone to offset 0x500000000: the three bytes overwritten there with C0 FF EE are highlighted, the status row says "3 bytes changed … unsaved — kept", and the toolbar holds Go to, Undo, Redo, Save, Save copy and Save As…](screenshots/hex-24gb.png)

Anything that is not a folder, text, a page, an image or media opens a small dialog first; nothing
is downloaded yet. `Enter` opens the hex editor at once, reading only the rows on screen — here a 24
GB disk image, three bytes overwritten far into it. On a server with `copy-data` (OpenSSH 9.0 or
later) Save copies the file on the server, writes your changed bytes into the copy and puts it in
place of the original: a 4-byte change to a 24 GB file sends 4 bytes, not the file. Details:
[docs/binary.md](docs/binary.md).

## In the terminal: `--tui`

```sh
sopen --tui myserver:/srv/app      # the file browser in this terminal
sopen --tui notes.txt              # its folder, the editor open on it; leaving the editor ends it
```

![sopen --tui in a terminal: the file browser on /srv/app drawn in text cells, the folder listed on the left and the repository's git panel on the right with its lanes, labels and commits, and "[GUI]" on the title row](screenshots/tui.png)

The same xtools in the terminal you typed it in, drawn in the same cells with the same keys and the
mouse: the file browser, the text viewer and editor, the hex editor, the directory tree and the
whole git panel. A picture's preview and its view are drawn in the terminal itself, locally or over
ssh, in every terminal, by what it answers at start: kitty's graphics protocol where it answers
kitty's graphics query (kitty; WezTerm does), iTerm2's inline images where it answers iTerm2's
cell-size query or names itself iTerm2 or WezTerm, sixel where it says it draws sixel and its cell's
size is known — never past a multiplexer such as tmux, which answers for itself: half blocks there,
two pixels a cell. Where none of that answers, `TERM_PROGRAM` (`iTerm.app`, `WezTerm`: iTerm2's)
or `TERM` (`xterm-kitty`: kitty's) decides, unless `HC_TERMINAL_ID` says herdr; else half blocks.
`SOPEN_PICTURES=kitty|iterm2|sixel|blocks|none` chooses for it where an answer is not a drawing
(herdr parses kitty's frames whether or not it draws them: `blocks` there), and F1's help says which
and why. It also says whether the screen is this machine's or another's — another's where
`SSH_CONNECTION` or `SSH_TTY` is set — and why;
`SOPEN_SCREEN=local|remote` (or `screen` in the config) says it instead, as `remote` must where a
terminal here is looked at from elsewhere (a herdr pane). A video's view is drawn the same way: on
a local screen Space plays it, its frames in the terminal and its sound from this machine; on a
remote one it shows its first frame and `F12 plays it in the window`, with no sound here. Sound,
the timeline's edits and pages are drawn in the window:
`F12` (or `Alt+G`, or a click on `[GUI]`) moves xtools into a window and back with everything as it
was — on this machine,
or [with a target](#on-another-machines-screen---target) on that one's screen. Details:
[docs/tui.md](docs/tui.md).

## From the command line: `sopen cut`, `sopen stems`, `--app`

```sh
sopen cut myserver:/tmp/talk.mp4 1:05 1:20.5 --crop 0,0,1280,720
sopen stems myserver:/tmp/talk.mp3    # → talk.voice.mp3 and talk.music.mp3 next to it
sopen myserver:/srv/data.bin --app ImHex    # macOS: the app's name, as `open -a` takes it
```

`sopen cut` re-encodes the stretch from `IN` to `OUT` so it is exact and uploads it next to the
original as `<stem>.cut-<in>-<out>.<ext>`. `sopen stems` separates the voice from the music on this
machine's CPU and uploads both as new files next to the original, never over anything. `--app`
fetches a copy for any local app and uploads your changes when you press Enter. Details:
[docs/cli.md](docs/cli.md).

## What makes it work

- **Only what is on screen is read.** Remote files are never downloaded just to look at them: sopen
  reads what is on screen and a little around it, the rest as you move, like a video stream — a
  24 GB file in the hex editor shows its first screen after reading 64 KiB of it. It all comes over
  SFTP; video and audio are decoded here by ffmpeg from that stream.
- **Edits stay on this machine until Save.** Edits in the editor and in the image, video, audio and
  hex windows are kept on this machine until you save — in memory and, a moment later, on disk, so
  a crash loses at most that moment's — and Save writes back to the remote file, Save As to a local
  one. After a crash the next open offers them back.
- **Nothing is installed on the remote.** It needs only sshd with its SFTP subsystem (the default);
  sopen installs and runs nothing there — but for the small client a
  [`sopen B` login](#back-to-the-machine-you-came-from-sopen-b) puts in your home there, which
  nothing else needs. The git panel runs the remote's own `git` over the same
  connection and uploads nothing. Text that goes to VS Code Remote - SSH or Zed (`Shift+F4`, or
  `sopen file.txt` with no terminal) is theirs: they install their own remote server — that is the
  editor's, not sopen's. [What the remote needs](docs/requirements.md#what-the-remote-needs).
- **Nothing is overwritten silently.** Every write first re-checks the remote file and writes
  nothing if it changed; a write goes to a temporary file that is renamed over the original.
  [Safety](docs/safety.md).

## Install

| You want | Command | Runs on |
| --- | --- | --- |
| sopen, rolling preview | `brew install 2lab-ai/tap/sopen-preview` | macOS (arm64, x86_64), Linux (x86_64, aarch64); pulls in ffmpeg |
| Build from source | `git clone https://github.com/2lab-ai/sopen && cd sopen && just build` | your checkout |

The formula also installs the model `sopen stems` uses (67 MB) and
[`THIRD-PARTY-NOTICES`](THIRD-PARTY-NOTICES). `just build` runs `cargo build --release --locked`;
the default build downloads sherpa-onnx and checks it (`SHERPA_ONNX_LIB_DIR` for offline builds).

Pick a channel and update, through brew:

```sh
sopen channel           # channel: preview (via brew)
sopen channel stable    # installs 2lab-ai/tap/sopen, removes sopen-preview — once stable has a release
sopen channel preview   # and back
sopen update            # brew upgrade on this channel: sopen-preview 2026.11.27.0138 → 2026.11.28.0101
```

The stable channel has no release yet, so for now `sopen channel stable` says so and changes
nothing. Windows already open keep the old version until they are reopened. A sopen built from
source is not brew's and does not update itself this way. A file named `channel` or `update` is
`./channel`. Details: [spec §4b](.prd/01-spec.md#4b-release-channel-and-update-a18-msg-25).

## Requirements

- Media: `ffmpeg` and `ffprobe` (the formula installs them).
- The git panel: git 2.20 or newer where the repository is.
- `sopen stems`: its model (the formula installs it) and about 6.5 GB of memory at its peak.
- Text: xtools's own editor for `sopen file.txt` in a terminal and for F4 in the file browser;
  otherwise (input or output not a terminal, and `Shift+F4`) VS Code — for a remote file with
  its Remote - SSH extension — else Zed.
- Web pages: macOS's WebKit; on Linux WebKitGTK 4.1 (`libwebkit2gtk-4.1`) with `bwrap` and
  `xdg-dbus-proxy` for its sandbox.
- Linux: the ALSA and C++ runtimes, and a desktop session (X11 or Wayland) for the windows — or
  `--tui`.
- The remote: only sshd with its SFTP subsystem.

Full list: [docs/requirements.md](docs/requirements.md).

## Docs

- [requirements](docs/requirements.md) — this machine and the remote
- [the file browser](docs/file-browser.md) — panels, preview, the git panel, history editing, the directory tree, file operations, the text viewer, every key
- [the editor](docs/editor.md) — xtools's text editor: keys, menus, blocks, Find and Replace, saving and recovery
- [`--tui`](docs/tui.md) — xtools in the terminal, F12 into a window here or on another machine
- [images](docs/images.md) — crop, pixelize, cut / copy / paste, saving
- [video and audio](docs/video-audio.md) — the timeline, Mono → Stereo, Save and Export
- [binary files](docs/binary.md) — the binary-file dialog and the hex editor
- [`--target`](docs/target.md) — another machine's screen, the config file, `fkeys`
- [web addresses](docs/urls.md) — `sopen URL`, the window and the tunnel
- [command line](docs/cli.md) — `--app`, `sopen cut`, `sopen stems`
- [safety](docs/safety.md) — how writes are checked, backups, kept edits
- [docs index](docs/README.md)

## Safety and caveats

- Every write re-checks the remote file first and writes nothing if it changed; your edits are
  kept. The check is best-effort: sopen cannot lock the remote file. [Safety](docs/safety.md).
- Rename, copy, move, make folder and exports never replace an existing name. Delete asks first and
  says where things go: a remote entry is deleted permanently (SFTP has no Trash).
- A remote media Save keeps the original as a hidden hard link beside it — not a copy: a program
  that still has it open can change it ([video and audio](docs/video-audio.md)).
- The editor's Save keeps a version it replaced but could not check as
  `<name>.sopen-replaced-<stamp>` and names it ([the editor](docs/editor.md#saving)).
- The `--target` tunnel is tested against a stand-in `ssh`, not yet a real one, and an address is in
  the ssh command line, so `ps` on either machine can show it ([web addresses](docs/urls.md)).
- On macOS, by default, the top row sends F1–F12 without fn while xtools is in front — a global
  setting, so other apps see F-keys too; that a plain F5 then reaches xtools is not yet checked on
  a real keyboard ([`fkeys`](docs/target.md)).

## Status

Under construction — see [`.prd/01-spec.md`](.prd/01-spec.md).

## Credits

The windows' font is JetBrains Mono NL (`assets/fonts/JetBrainsMonoNL-Regular.ttf`) by
[The JetBrains Mono Project Authors](https://github.com/JetBrains/JetBrainsMono), licensed under the
[SIL Open Font License 1.1](https://scripts.sil.org/OFL) (`assets/fonts/OFL-JetBrainsMono.txt`). The
frames and the code page 437 glyphs it lacks are PxPlus IBM VGA 8x16
(`assets/fonts/PxPlus_IBM_VGA_8x16.ttf`) from
[The Ultimate Oldschool PC Font Pack](https://int10h.org/oldschool-pc-fonts/) by VileR, licensed
under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/)
(`assets/fonts/LICENSE-PxPlus_IBM_VGA_8x16.txt`). `sopen --version` and `sopen --help` print both
credits too. The look follows PC Tools by Central Point Software.

Voice/music separation: UVR-MDX-NET-Voc_FT from Ultimate Vocal Remover (Anjok07 & aufr33, MIT —
credit requested by its authors); ONNX conversion and engine: k2-fsa/sherpa-onnx (Apache-2.0).
sherpa-onnx and the ONNX Runtime it brings are linked into the binary; their licences, and those
of what they include, are in [`THIRD-PARTY-NOTICES`](THIRD-PARTY-NOTICES), which the formula
installs with sopen. `sopen --version` and `sopen --help` print this credit too.

## Agent instructions

If you are an AI agent working on this repository, read [`AGENTS.md`](AGENTS.md) before making changes.

## License

MIT (the fonts and the libraries named in [Credits](#credits) keep their own licences).
