---
title: sopen ssh — log in to B and have B's sopen open on A
type: spec
tags: [sopen, ssh, origin, target]
---

# 16 — `sopen B` / `sopen ssh B`: B's sopen opens on the machine you came from

Status: shipped (2026-12-03) — SS-client #228, SS-wrap #229 with its fix #230, SS-real #231, then
SS-docs; M40-url (owner message 40 item 9, 2026-12-11, `xtools/ssot.md`) adds an address on B's own
loopback (§4, §6 `address`, §6.1 "An address", §7). This is the contract the code implements. It replaced 11 (origin by `ForwardAgent`, planned,
never built; retired 2026-12-03, its text in git history) as the way B reaches A; the rules 11 had for
the child A runs and for the end are §6.1 here, as built. The owner's words (message 32, 2026-12-01, verbatim in `origin/ssot.md`): "ssh b 대신에 sopen b 하면 b에 ssh
된거랑 똑같은데 단시 b안에서의 sopen이 강제로 --target에 a로 하게 해줘 … b에서 sopen을 설치 하지 않아도
자동으로 ssh 하고 나서 필요한 것을 b에 설치". Research: `research/sopen-ssh.md` (prior art, OpenSSH
source, experiments), `research/origin-wrapper-spike.md` (measured, A = macOS → B = Linux).

## 1. What the owner gets

- **`sopen B` instead of `ssh B`** — the same login (the owner's ssh config, keys, jump hosts, a pty, a
  login shell), but inside it `sopen <file>` opens **on A**, the machine `sopen B` was typed on, as
  `sopen --target A` would: it waits while A's window is open and exits with A's code. B never learns
  how to reach A and never connects to it.
- **Nothing to install on B by hand.** The first session puts a small `sopen` client on B (one static
  file under the owner's home, checked by its hash); later sessions reuse it.
- **A reads B's file over its own ssh**, exactly as `sopen B:/path` does today.

## 2. The command

- **`sopen B`** is this login when all hold: one argument, no `:` and no `/` in it, nothing at `./B`
  (not even a link), and `B` is a literal `Host` name in `~/.ssh/config` (or a file it `Include`s).
  Otherwise `sopen B` keeps today's meaning: an existing path, or a new text file (12 §11, ED-new,
  `main.rs` `new_text`). `./B` always means the file.
- **`sopen ssh B [command…]`** is this login whatever B is. `ssh` is, with `channel` and `update`, a
  word sopen reads first (a file named `ssh` is `./ssh`); `sopen --help`'s long text names it.
- **B** is a destination as `--target` takes one: `forward::check_host`. Ports,
  users, jump hosts and other options live in `~/.ssh/config` under the alias (as 01 §4a requires for
  HOST); `sopen ssh -p …` is refused with that sentence. So every ssh in §3 — and A's later reads of
  B's files — resolve the same endpoint from the same config.
- **A command** (`sopen ssh B ls -l`) runs as `ssh B ls -l` does: through B's shell (`$SHELL -c`), no
  pty unless `RequestTTY` says so, its exit status returned. Without one, the owner's configured
  `RemoteCommand` runs the same way; without either, B's login shell.
- Differences from plain `ssh B`, said in the README: sopen's keepalive (`ServerAliveInterval=10`, 3
  misses: a link down for ~30 s ends the session); motd is printed from `/etc/motd` (unless
  `~/.hushlogin`), PAM's messages and "Last login" are not; the owner's own ControlMaster for B is not
  reused (sopen keeps its own, one extra login when theirs is already up).

## 3. What happens (A = this machine, B = the destination)

1. **One login.** All of it runs on sopen's ControlMaster for B (`sftp.rs` `connection_args`):
   `ssh -G B` (for `remotecommand`, `requesttty`), the probe, the install, the forward, the session.
2. **Probe**: `uname -s`, `uname -m`, `$HOME`, `$XDG_RUNTIME_DIR`, `id -u`, whether B has a **real
   sopen**, and the login shell's PATH (`$SHELL -l -c 'printenv PATH'` — no shell syntax, fish's PATH
   is a list), one ssh call, words quoted by `forward::quote`. The answers sit between two marker lines,
   so a login banner (measured: fastfetch on the laptop) is never read as one. **A real sopen** is an
   executable `sopen` found the way `--target` finds one (`command -v sopen`, then the Homebrew
   and cargo candidate folders of `forward::INSTALL_PATHS`) that is not one of this
   feature's own files: not under `~/.local/share/sopen/remote/`, and not a launcher (every launcher
   carries the marker line `# sopen-remote launcher`). The launchers and the client use the same rule.
3. **Run dir on B**: the first of `$XDG_RUNTIME_DIR/sopen`, `~/.sopen/run`, `/tmp/sopen-<uid>` in which
   `<dir>/<16 hex>.sock` fits 100 bytes; made 0700 over SFTP, then lstat-checked (a directory, not a
   link, owned by the uid, `mode & 077 == 0`), else the next. SFTP `Stat` carries the file type
   (`is_socket` beside `is_dir`, `is_file`, `is_symlink`; `sftp.rs` `stat_of`) so sockets and
   directories can be told apart.
4. **Install** (when `~/.local/share/sopen/remote/<sha12>/sopen` is missing or its hash differs): the
   client for B's OS and arch, carried inside A's sopen (§5), is written to `…/remote/.tmp-<random>`
   (exclusive create; the folder chain made 0700 first), read back and hashed on A, made 0755 by
   handle, then moved to `<sha12>/sopen` — `link_new` when nothing is there (two sessions at once: the
   second finds the winner and checks its hash; without the server's `hardlink@`, a plain rename, which
   OpenSSH refuses onto an existing name, `Cargo.toml`'s note on `openssh-sftp-client-lowlevel`), and when what is there has the wrong hash,
   it is removed first (a damaged install is replaced, never trusted). The launcher `~/.local/share/sopen/remote/bin/sopen` execs it. **When B has no real sopen
   (step 2) and `~/.local/bin` is on the login PATH**, `~/.local/bin/sopen` is created as the same
   launcher (never replacing anything there), so a shell started before the session — a tmux pane
   whose PATH has `~/.local/bin` — finds `sopen` too. Otherwise the session's first line says how to
   put the launcher's folder on PATH. An OS or arch with no client: one line, then a plain session.
5. **Listener and forward.** A listens on `<state>/rev-<id>.sock` (A's 0700 state dir, path < 104
   bytes; dead `rev-*.sock` there — lstat a socket, connect refused — are removed first). Then
   `ssh -S <ctl> -O forward -R <run>/<id>.sock:<state>/rev-<id>.sock B` — on the master, never `-R` on
   the interactive ssh (a failed `-R` through a mux client drops multiplexing and logs in again,
   measured). Exit 255 (B refuses stream-local forwarding, or the path is taken): one warning line, a
   plain session.
6. **Session**: `ssh <master args> <-t|-T> -o RemoteCommand=none B -- exec sh -c '<BOOT>' sopen-ssh
   <sock> <label> <client dir> <command or "">`, every word through `forward::quote` — that quoting,
   not the login shell's choice, is what keeps fish (which expands `$` in double quotes, measured) from
   touching BOOT. BOOT (POSIX sh): export `SOPEN_ORIGIN_SOCK` and `SOPEN_ORIGIN` (= label), put the
   client's dir first on PATH; with a command, `exec "${SHELL:-/bin/sh}" -c "$cmd"`; else print
   `/etc/motd` unless `~/.hushlogin` and `exec "${SHELL:-/bin/sh}" -l`. `-tt` when `requesttty` is
   `force`; `-t` when it is `yes`, or `auto` with no command and A's stdin a terminal; else `-T`.
   **A login shell's startup can put other folders before the client's** (measured 2026-12-02, SS-6:
   the laptop's fish config, brew's `shellenv`, put `/home/linuxbrew/.linuxbrew/bin` first, so a plain
   `sopen` was B's old brew sopen). Where the shell lets BOOT act after its startup without touching
   the owner's files, it does: **fish** gets `exec "$SHELL" -l -C 'set -gx PATH <client dir> $PATH'`
   (`--init-command` runs after `config.fish`; the dir one word by `forward::quote`, which fish reads
   the same; a command: `-C … -c "$cmd"`), a sixth BOOT word. **Other shells** (bash, zsh, …) keep
   the order their startup leaves; there a plain `sopen` reaches A through B's own sopen honouring
   `SOPEN_ORIGIN_SOCK` (SS-real), and until B's sopen has it the first line says so (§4).
7. **End** — on the session's exit, SIGHUP, SIGTERM or SIGINT (`forward`'s signal recorder, whose
   `signals::SESSION` adds SIGHUP for this command):
   only if `ssh -S <ctl> -O check B` answers, `-O cancel -R <spec>` and B's socket removed over that
   SFTP session when lstat shows a socket at the recorded path (sshd never removes it, measured); each
   step capped at 5 s and never starting a new login. A's listener unlinked. Exit with the session's
   status. A killed `sopen` leaves the forward until the master's last channel ends and it idles out,
   and a dead socket that the next session or B's client removes. Its messages there ignore write
   errors (after SIGHUP the terminal is gone; `main.rs` `exit` does the same for the TUI's).

A browser of a `--from-origin` run keeps no link to B (19 §2): the session's end is final.

## 4. B's side: `sopen` inside the session

- **Inside the session the client answers every plain open itself**, whatever sopen B has (none, an old
  one without this feature, a new one): BOOT puts its folder first on PATH — after the login
  shell's startup for fish, before it for other shells (§3.6), whose startup may put B's real sopen
  first again; then SS-real's sopen sends the open to A itself, and an older one opens on B. So when B
  has a real sopen and its login shell is not fish, the session's first line adds: `if sopen here
  opens on this machine, its sopen predates sopen B sessions — run sopen update there, or use <client
  path> --target origin FILE`. It resolves each path on B
  (`realpath`), sends one `open`, stays connected until A's `ended`, prints `opened on <label>` (or the
  fixed sentence for the code) and exits with A's code (0, 1, 3; 2 usage; signal → 1). Ctrl+C or a
  dropped session closes the connection only: A's window stays (§6.1 "The end"). **An address on
  B's own loopback** (owner message 40 item 9) — `http://` or `https://` (any case), the host
  `localhost` (any case), a dotted quad in `127.0.0.0/8` of plain decimal octets or `[::1]` (any
  spelling of `::1`), written plainly — given alone (and without `--hex`; `--gui` changes nothing:
  it opens in a window), is sent as one `address` (§6): A shows it on its screen in sopen's address
  window, the page as B reaches it, through a tunnel over the session (§6.1 "An address"); B waits
  as for a file and says `opened <address> on <label>` (the address as `url::redacted` shows it:
  a query as `?…`; the fragment stays on B, never sent) or the fixed sentence, A's code the exit
  code. `host:path` or any other address: `this sopen opens only this machine's files and
  addresses on its own loopback (on <label>)`, exit 2; an address with a user or password: `an
  address with a user or password does not go through the session to <label>` (nothing of it
  sent), exit 2; one the session's rules refuse (a `\`, `//` first, past 2048 bytes …): `the
  address <why>, which the session does not carry`, exit 2; an address beside a file or another
  address, or with `--hex`: the usage sentence, exit 2. **Why only B's loopback** (decided,
  2026-12-15): it is the owner's case — a page B serves itself, a dev server — and A reaches it
  through `ssh -W` over the master, B's sshd connecting on B; any other host would need A to
  resolve B's names and forward to them (a proxy), and the Host header and the origin the page
  sees would change. The one copy of this rule is `origin_proto::address`, which the client, B's
  real sopen and A's reader (and A's child, again) all run. An A older than the `address` op
  refuses it with the sentence it gives any request with keys it does not take (§6); B says
  `<label>'s sopen is older than this one: update it there to open an address from here`, exit 1.
  What it does not do (`--here`, another `--target`, subcommands) it hands to B's real sopen
  (§3.2's rule), else says it only opens.
- **`--target origin` the client always answers itself**, in a session or not (env, else the scan),
  never handing it to a real sopen. So the session's first line can print one complete command for a
  shell started before it, whatever sopen B has: `from a shell started before this session:
  <client path> --target origin FILE`.
- **Outside a session** (no `SOPEN_ORIGIN_SOCK`) a launcher or the client hands everything to B's real
  sopen when there is one — B's own behaviour, untouched — and scans for a session only when there is
  none. §3.2's rule already keeps a launcher and the client from taking each other for a real sopen;
  as a second guard, a launcher's exec of the client sets `SOPEN_REMOTE_HOP=1` and a client started
  with it never execs a launcher, and the variable is removed before any real sopen is exec'd (so it
  never leaks into B's sopen or what that starts).
- **Finding the session (the client, and `--target origin`)**: `$SOPEN_ORIGIN_SOCK` when it answers
  `hello`; else (a tmux pane started before) the run dirs are scanned for `^[0-9a-f]{16}\.sock$` (a socket, the uid's, in a 0700
  dir), 200 ms per `hello`. Only **connect refused** marks a socket dead (then removed on an exact
  name/type/owner match); a timeout or a missing `hello` never removes one. One live → used; several
  with one label → the newest `started`; several labels → refused with the list (`SOPEN_ORIGIN=<label>`
  picks); none → `no sopen ssh session reaches this host`, exit 1. Once per shell: the tmux hint
  (`set -ga update-environment SOPEN_ORIGIN_SOCK`).
- **A real sopen on B** (installed by brew) follows `SOPEN_ORIGIN_SOCK` for a plain open and never scans
  for one — so a sopen on B's own desktop is never pulled to A. Order (01 §4a, `forward::choose`):
  `--here` > `--target` > **the session** > `SOPEN_TARGET` > config `target`. So
  inside the session every plain open goes to A; `--here` keeps it on B; an explicit `--target` is the
  owner's own word. An address on B's loopback goes to A as the client sends it (`to_session`,
  the same `origin_proto::client::open` steps), `--browser` beside it refused (`--browser does not
  go through the session to <label>, which shows an address only in sopen's own window — sopen
  --here --browser opens it on this machine`, exit 2). What the protocol cannot carry is refused as
  the client refuses it, with `--here` named as the way to do it on B: any other address (URL), one
  with a user or password, `host:path`, `--app`; `--tui`'s F12
  switch to the GUI skips the session and otherwise works as today (01 §4a's order, then the display,
  10 T11). A file that does not exist yet is refused as the client refuses it, `--here` named (no
  new-text-file route through the session; `--here` makes one on B) — named only where `--here` would
  make one, by ED-new's own rule (`main.rs` `new_text_run`: a text name, no `--hex`, input and
  output terminals, no hook keeping the run from xtools's editor), else the refusal names nothing.
  `SOPEN_ORIGIN_SOCK` naming no
  file, or refusing the connect, is a session gone (the order goes on); one that is there and does
  not answer `hello` refuses the open (exit 1, `--here` named) — never sent elsewhere.
- **`origin` as a target** (owner message 24's own words) means the session wherever a target is taken
  — `--target origin`, `SOPEN_TARGET=origin`, config `target = origin` (never a source: `origin:path`
  is deferred, §7): env, else the scan above. It is the
  explicit way from a pane started before the session when B has a real sopen that has this feature (a
  build with SS-real); with an older one, the first line's command (the client's path with
  `--target origin`) does it. `origin` is reserved for this; a host really named `origin` is reached as `user@origin` or
  through another alias.

## 5. The client binary

- `crates/origin-proto` (std only: protocol, path rules, limits — one copy, used by both sides) and
  `crates/sopen-remote` (std only: the command line, the real-sopen rule). Discovery and the open
  (path resolution, the socket) live in origin-proto's `client` module, which sopen-remote re-exports
  and B's real sopen runs too (SS-real), so the app never links the client's marker. The root is a workspace
  with `default-members = ["."]`, so plain `cargo` commands and `build.rs` (which links sherpa-onnx
  and `stdc++` for the root package) build the app as before; `-p origin-proto -p sopen-remote` reach
  the two crates (AGENTS.md "Gate").
- CI: a reusable workflow `clients.yml` builds `x86_64`/`aarch64-unknown-linux-musl` (musl-tools; the
  arm runner) and macOS arm64/x86_64 (both on the Intel runner) and tests both crates there; ci.yml's macOS check tests them on arm64; an input names its artifacts. ci.yml calls
  it (artifacts `gate-clients-*`), and one gate lane builds the app with `SOPEN_REMOTE_CLIENTS_DIR` set
  from them, so the embedding compiles on every PR. preview.yml and release.yml also call it as their
  own job `clients` (artifacts `clients-*`), beside their `gate`, and their build jobs have
  `needs: clients` (preview `[preflight, clients]`) and download them into
  `SOPEN_REMOTE_CLIENTS_DIR`. Cost: one more short job per
  publish (std-only binaries); the builds do not wait for the 8–21 min gate (`ci.yml`'s `check` job). The root `build.rs` embeds them with their SHA-256 (`include_bytes!` through `OUT_DIR`). A build without them
  says `this build carries no remote client` and runs a plain session.
- AGENTS.md's rule "The remote needs only sshd. Never install, upload or run a helper" (its "Rules")
  has one exception, quoting the owner: `sopen B`/`sopen ssh B` installs this client, only under
  `~/.local/share/sopen/remote/` (and `~/.local/bin/sopen` when B has none); nothing else installs.

## 6. The protocol (one JSON line each way; a request ≤ 8 KiB, which wins over §7's counts)

- `{"v":1,"op":"hello"}` → `{"label":"<A's short host name>","started":<unix>}` (the label only names
  the session in messages and picks among sessions).
- `{"v":1,"op":"open","paths":["/abs",…],"flags":["hex"|"gui"]}` → `{"started":true}` or
  `{"ok":false,"msg":"…"}`; later `{"ended":<code>}`. Messages to B are fixed sentences per case
  (`no such file on <B>`, the limits'), and B says `opened on <label>` or `sopen on <label> ended with
  status N` itself from the code; the child's own output stays in A's log, never sent to B (it can
  name A's paths).
- `{"v":1,"op":"address","scheme":"http"|"https","host":"<word>","port":<1–65535>,"path":"/…"}` →
  as `open`'s answers (`started`, then `ended`; refusals fixed sentences). Structured, so A never
  reads an authority B wrote: `host` one of the loopback words exactly — `localhost`, `[::1]` or a
  plain dotted quad in `127.0.0.0/8` (B puts any case of `localhost` and any spelling of `::1` so);
  `path` from its `/`, the query kept, no fragment, UTF-8, no control, bidi control or format
  character (Unicode Cf: U+200B, U+FEFF…; a terminal shows them as nothing), no white space, no `\`, no `#`, not `//` first, at most 2048 bytes. Every key belongs to its op: `paths`
  or `flags` beside `address`, or an address key beside `hello` or `open`, is `Field`'s refusal; a
  missing or mistyped one `Unreadable`'s; a rule broken `the address <why>`. `to_line` refuses
  what `parse_request` refuses. It counts as one open against §7's limits; nothing is stat'ed.
  **Version skew**: `parse_request` reads the keys before the op, so every A shipped before this op
  answers it `the request has a field this sopen does not take` (`Refusal::Field`); one that read
  the keys and not the op would say `only hello and open are asked of this sopen` (`Refusal::Op`).
  Both sentences are pinned in `origin_proto::session` (`OLDER_FIELD`, `OLDER_OP`) and held, by a
  test, to the base commit's own reader (`older_message.rs`, its git blob id checked) and to this
  one's; B, answered either to an address, says A is older (§4), exit 1. That is why `Refusal::Op`
  still says `only hello and open are asked of this sopen` on this A, `address` asked as well: its
  words are the older A's sign. An older B is untouched: it refuses an address as before (its
  sentence, exit 2), and every line an older B writes reads on this A as on the older one (a test
  over its `hello`, its `open`s and a table of its keys, well-formed or not). Two malformed lines
  are now answered otherwise, both still refused: an address key with an unknown op
  (`{"v":1,"op":"x","host":"a"}`) is `Op`'s (was `Field`'s), one with no op (`{"v":1,"host":"a"}`)
  `Unreadable`'s.
- A stats each path over SFTP first ("no such file" at once), then runs **the child (§6.1)** for
  each: `<sopen> --here --from-origin <B> [--hex|--gui] -- B:/abs` — new session (`setsid`), stdin
  `/dev/null`, cwd A's home, stdout and stderr to a 0600 file of its own in A's state dir,
  `origin-<unix ms>-<random>.log`, opened with exclusive create (never a pipe: the window outlives the
  `sopen ssh` process, and a write to a closed pipe would end it mid-save); at each child's start, logs
  beyond the newest 20 that no live child holds open are removed.
  `--from-origin` (hidden):
  - **text opens as `sopen x.txt` from a terminal does** — xtools's editor in a window (12 §11,
    ED-route; `main.rs` `text_start` counts a `--from-origin` run as one on terminals; F4 is
    xtools's own editor), and the child ends when the editor closes, so `EDITOR=sopen` on B (a
    `git commit`) waits for the edit; over 256 MiB, its viewer;
  - **no hand-off off sopen**: no Shift+F4 (VS Code/Zed), no `--app`, no `open`/`xdg-open`, no browser
    for an address; no git panel and no git; no F-key switch (§6.1);
  - the title starts `[from <B>] ` (B's destination), and controls in it become U+FFFD (§6.1). B is
    the destination as a `Target::Remote`, never
  parsed from B's string. **Master-only**: `--from-origin` hands the child the session's control path,
  and every ssh it runs for B's file goes through that master and nothing else (`-S <ctl> -o
  ControlMaster=no -o ProxyCommand=false -o BatchMode=yes -o RemoteCommand=none`,
  `remote::MASTER_ONLY_OPTIONS`: a missing master makes ssh try a direct connection, which the
  `false` proxy refuses — SS-4's `ss4_master_only_never_connects_afresh`, against a private sshd);
  it never starts a master — `ensure_master`'s start of a new one when `-O check` fails is skipped
  for it — and its SFTP channels are ssh runs of sopen's own with the same options
  (`own_subsystem_args`: the openssh crate's `Session::resume` passes only `-S <ctl> -o
  BatchMode=yes`, so with the master gone its ssh would connect afresh). So a read or a Save
  made for B uses the connection the owner opened, or fails as `the session to <B> has ended` with the
  edits kept (a failed Save keeps them as any failed Save does: the editor's buffer and its journal,
  12 §9; the hex, image and media windows' journals, 07). The window's own SFTP channel keeps that master up after the
  owner logs out of B, so a Save then still lands while the link holds.

### 6.1 What A runs, and the end

The rules 11 (retired) set for the child and for the end, as the code keeps them
(`src/origin/handler.rs`, `src/origin.rs`).

**What A runs.** One child per path: `<sopen> --here --from-origin <B> [--gui] [--hex] -- B:/abs`
(`handler::child_args`; `<sopen>` is the running `sopen B`'s own executable).
- **The process.** A session of its own, stdin `/dev/null`, stdout and stderr its 0600 log (§6); it
  goes to A's home itself. Its environment is the `sopen B` process's own — A's terminal's, display
  included — plus the session's control path (`handler::CONTROL_ENV`); nothing of B's.
- **`--here`**, because A's own config may name a `target` (the owner's does, 10 §7.1): without it,
  A's sopen would forward the open on to that HOST.
- **`--from-origin <B>`** (hidden) holds the run to B's own file: SOURCE must be `<B>:/abs` (an
  address or anything else is a usage error), and it opens in a window here — no display, exit 1,
  never another route (`main.rs` `from_origin`). In that run:
  - **No hand-off off sopen.** An editor outside sopen (VS Code, Zed: Shift+F4, F4 on a folder),
    another app (`--app`) and the system browser are refused, `<what> is not offered for a file
    opened from <B>` (`origin::refuse_hand_off`).
  - **No git.** The git panel is not offered and no git runs (`git_host::git_connect`): git on A
    would run config B could influence (`core.fsmonitor`, hooks).
  - **The F-key switch is off**, as for a run a hook drives (`gui::fkeys_for_run`), so no F-key
    watchdog child starts.
  - **The title** begins `[from <B>] `, before anything B chose, so a long name cannot push it out of
    sight; in B and in the rest of the title every control (C0, DEL, C1) and bidi control — U+202A–
    U+202E, U+2066–U+2069, U+200E, U+200F, U+061C (`origin_proto::is_bidi_control`, the list §7
    refuses in a path) — becomes U+FFFD (`origin::title`).
- **The processes started for B.** The handler starts this child and nothing else. The child starts
  the viewers' `ffmpeg` and `ffprobe` as any run does, and ssh for B's file only through the
  session's master (§6, master-only); no git, no editor outside sopen, no other app, no browser,
  no F-key watchdog.
- Images, media, folders and the binary dialog are sopen's own windows, as any run's.

**An address** (`address`, owner message 40 item 9; `src/origin/tunnel.rs`, `main.rs`
`from_origin_address`, `gui::web::address::run_held`). One child: `<sopen> --here --from-origin
<B> --address` (`handler::address_child_args`), started, logged and waited for as a file's
child. Its input is **the session's pipe**: the handler writes the address
`<scheme>://<host>:<port><path>` on its first line and keeps the write end, which only `sopen B`
holds (close-on-exec), until the child ends — never the command line, which `ps` shows every
user of A (a `?token=`), nor the environment, which every process the child starts (WebKit's)
would inherit. The pipe's end is the session's to the child: `sopen B` gone, however it went
(killed included). `--address` (hidden) needs `--from-origin` and
takes no SOURCE; the file child still refuses an address SOURCE (review round 1's rule), and the
address child takes only the form the handler writes — read back by `origin_proto::address::parse`
and checked again (A never trusts B's check), its port written; anything else exit 2.
- **The tunnel** (`origin::tunnel`): a listener of the child's own on `127.0.0.1` only, on a random
  dynamic port (49152–65535, `forward::tunnel_ports`' picks), never B's: a B that chose A's port
  could take a free one that an A service starts on later (measured on macOS: such a service binds
  `0.0.0.0:P` or `[::]:P` fine, and its `127.0.0.1:P` clients reach the tunnel, so B). Free means
  nothing listens on it on `127.0.0.1`, `0.0.0.0`, `::1` or `::`: the listener is bound without
  `SO_REUSEADDR` and `::1` is bound first as a probe (measured on macOS: with `SO_REUSEADDR` —
  std's bind sets it — a bind of `127.0.0.1:P` succeeds over another program's `0.0.0.0:P` or
  `[::]:P` listener and takes its loopback connections; without it, it fails; a listener on `::1`
  alone does not stop it, hence the probe). The listener is nonblocking (a connection reset between
  the poll and the accept is passed over, never waited for), each accepted connection blocking
  again. Each is relayed by `ssh -S <ctl> <MASTER_ONLY_OPTIONS> -W <host>:<port> <B>` — through the
  session's master and nothing else, B's sshd connecting on B (measured, OpenSSH 10.3: the page
  through the master; the master gone, `Connection closed by UNKNOWN port 65535` and no connection
  to sshd); at most 16 relays at once (`tunnel::MAX_RELAYS`; a page opens several; twelve `-W`
  through one master measured fine), past them a connection waits in the backlog. Never `-O
  forward -L`: a forward belongs to the master and would outlive the window. The relay's input and
  output are pipes of the child's, copied to and from the connection by two threads with plain
  reads and writes — never the connection itself, which the mux client would hand to the master
  (`SCM_RIGHTS`) and the master keep, and never std's `io::copy`, which on Linux moves a
  `TcpStream` to or from a pipe with splice(2) and through these pipes delivered nothing (measured
  on OpenSSH 10.5p1; why is not known). So when the child ends, the window closed or the child
  killed (SIGKILL included), the master reads the pipes' end, ends the channel's input towards B,
  the page's server closes its connection and the relay's ssh ends by itself (measured,
  `m40_url_a_killed_child_leaves_nothing_and_failures_are_said`; a mux client killed while its
  channel is open instead leaves B's end of the connection open — measured — so a relay's ssh is
  killed only after its input has ended, 3 s on, as a last resort). For a page's server that keeps
  a half-closed connection and writes nothing, the ssh would stay (measured: until that server
  closed): each relay's ssh runs under an `sh` guard (`tunnel::GUARD`, a session of its own) that
  watches a pipe whose write end only the child holds — once the child is gone, killed included,
  the guard sleeps 3 s once (time, not loop turns: a reviewer's loop of 30 × 0.1 s took 11.6 s
  under load) and kills the ssh; a guard whose ssh ended first ends its whole group, the watcher
  and its `sleep` with it (measured). A relay is listed as its ssh starts, before its threads, so
  a shutdown meanwhile reaches it; one whose thread does not start has the guard's whole group
  killed and reaped, its started threads ended, and leaves the list. The listener dies with the
  child.
- **The session's end** (`Tunnel::end_session`): the end of the session's pipe — taken from
  `sopen B`, never from the shared ssh master: that master is `ControlMaster=auto` with
  `ControlPersist=60s` and `sopen B`'s end never stops it, and any connection to its control socket
  restarts its countdown (a reviewer measured a probe keeping it up for good). At that end the
  path to B ends: the window is woken first (`Tunnel::on_end`), then every relay's connection is
  shut down — which also ends a copy stuck writing to a page that stopped reading — and their ssh
  given the grace, then killed with their guards' groups, however many relays are open (the accept
  loop's wait for a free relay slot sees the end too); no relay starts after it. **The port stays
  bound until the window closes, refusing**: each connection accepted and reset at once
  (`SO_LINGER` 0: a plain close leaves a TIME_WAIT that on Linux keeps the port unbindable for
  about a minute after the listener has gone), nothing read, nothing relayed, no ssh started
  (round 3). **The window's close** goes in the same order, so no moment leaves the port free to
  a page still running: the view is sealed as it closes (its web process, its workers and its
  service worker may outlive it a little — a reviewer measured a closed, unsealed page reaching a
  rebound port 45 times in 2.6 s), then the listener refuses while the relays end, and goes last
  (round 4) — on macOS once WebKit's processes are gone too (below, "On macOS the close ends
  WebKit's processes"). So `127.0.0.1:<P>` is never free while the page
  is up — a program of A's that bound it later would be reached same-origin by the page (a
  reviewer measured 33–37 connections of every kind in 1 s at a rebound port before a seal). The
  ruling (dispatcher, round 3): bar 3's "nothing left on A after `sopen B` ends" is the path to B —
  a listener relaying, an ssh, a forward; a port held only to refuse, which dies with the window,
  reaches nothing, and keeps bar 1 whole. The window stays, as a file's window does (below), the
  page as it was, and says `the session to <B> has ended — nothing more loads in this window`; and
  nothing loads in it any more — the view is **sealed** (`View::seal`), from the window's `logic`,
  which the tunnel's end wakes and which runs while the window is hidden too (no `ui` pass is run
  for a minimised or covered window): macOS puts a block-everything rule list on its controller
  (compiled when the view opened; a held view loads nothing before that list is ready, and one
  that does not compile refuses the view), its policy refuses its main frame's every navigation
  and any click (a subframe's other navigation is left to the lists, which block it), what was
  loading is stopped, a load or a reload asked of it is refused; the window's Cmd/Ctrl+R and F2 do
  nothing. WebKitGTK (`gtk::seal`) adds the same block-everything filter to the view's content
  manager (compiled before its first load, as macOS's), sends every connection of its context
  to the dead proxy — the tunnel's port no longer let through — refuses every navigation, every
  frame's (its policy does not say which frame, 09 §3.4), stops what was loading and refuses a
  load or a reload, at the GTK thread too. Its close waits for the GTK thread's word that it is
  sealed — that sopen has asked WebKit for the seal, in order, before the port goes — however
  long that takes, logged every 2 s, never giving up and going on unsealed, so the window's
  close, and the tunnel's listener after it, never goes on before that word (the GTK thread
  never waits on the windows' thread; a view whose GTK start failed, before the close or while it
  waits, was never made in WebKit, so there is nothing to seal and the close returns; a GTK
  thread gone otherwise without sealing it, which its loop never yet was, would leave the close
  waiting for good, the tunnel kept, until the process is ended). Measured:
  - against the private sshd, the master never touched (still up after), the relay cap full — one
    held to a server that keeps its half-closed connection and writes nothing, 15 whose local
    clients stopped reading — and a 17th in the backlog: within seconds the port refused (still
    bound: no listener of the test's could take it; a connection got its end, nothing back), every
    relay's ssh and guard group gone, every local client's connection ended, the child (the
    window) running on, no new connection to sshd; the port free once the child went
    (`m40_url_the_sessions_end_closes_the_whole_tunnel`);
  - in WebKit, in production order, a held page behind a real tunnel (its relays a stand-in `nc`):
    its polls, a Worker's, a SharedWorker's, WebSockets, its service worker's fetches and updates;
    the session's pipe ends; with no seal yet nothing more reached the page's server and the port
    could not be taken; then the seal, a reload and a load: still nothing; the tunnel dropped, the
    port free (`m40_url_a_sealed_view_loads_nothing`);
  - the session's end through `watch_session` on a real pipe (`the_sessions_end_keeps_the_port_bound_and_refusing`);
  - in WebKitGTK — the asserted outcomes on 2.54.3 under X11 (a container, `xvfb-run`) and on
    2.52.6 under Wayland (a private `kwin_wayland --virtual`); the numbers printed were read on
    2.54.3 only, in our runs — the same production order, the relays a stand-in ssh of bash's
    `/dev/tcp`: after the session's end the load asked after the seal was refused and said, the
    page as it was, nothing listening on the port once the tunnel went
    (`gtk::tests::m40_url_a_sealed_view_loads_nothing`; with the seal taken away the load went,
    RED; its "nothing more reached the page's server" holds without a seal too — the tunnel
    refuses). The seal alone, with no tunnel, the page's poll, a Worker's, a SharedWorker's, a
    WebSocket's and its service worker's each reaching the server before it (asserted): 0
    connections in the 3 s that began 1 s after the seal, with both layers and with either
    alone, the filter or the proxy; unsealed, the pollers went on (asserted more than 0; 70–72
    in our runs; `m40_url_a_sealed_view_reaches_its_origin_no_more`, RED without the seal). A
    sealed page's own `location.reload()`, `location` and click on a link of its origin, each
    refused and said, and a load and a reload sent straight to the GTK thread, asked its server
    nothing (`m40_url_a_sealed_page_navigates_nowhere`; unsealed, its reload and `location` were
    followed). The
    close: sealed as it closes, the page's server — kept listening — saw 0 connections in the
    3 s after the close; with the close's seal taken away (a test hook), the closed view's
    service worker went on reaching it (asserted more than 0; 15 in our runs;
    `m40_url_the_windows_close_leaves_the_port_to_nothing`, RED without the seal); with the GTK
    thread stalled 3.5 s, the close asked once the stall had begun returned only after the stall
    was over, sealed, and nothing reached
    the port after it (`m40_url_a_close_waits_for_a_stalled_gtk_thread`; with round 0's 2 s
    limit the close returned at 2 s unsealed and the page reached its port, RED). On Linux the
    tunnel's own sockets on the port — TIME_WAIT, the listener bound without `SO_REUSEADDR` —
    kept the test from binding `127.0.0.1:<P>` right after the window's close in our runs (the
    test takes either outcome; one run found it bindable again a minute later).

  **On macOS the close ends WebKit's processes** (F-mac-close-race; `mac::end_processes`,
  `web::held_gone`, `address::close_tunnel`), and the port goes only once those it names are gone. The seal
  is a message to them, and a busy one first carries out what was on its way: requests of the
  closed page, B's paths and queries in them, reached the program that had taken the port (in CI,
  and in 2 of 50 runs on a loaded Mac). Measured on macOS 26.7.1 with one of them stopped
  (SIGSTOP) at the close and continued once a listener of the test's had the port: 2–8 requests
  in 5 of 5 runs with the network process stopped, 2–8 in 5 of 5 with the page's web process;
  since, 0 in 20 of 20 runs each
  (`m40_url_a_network_process_held_up_at_the_close_reaches_nothing`,
  `m40_url_a_web_process_held_up_at_the_close_reaches_nothing`).
  - **All of them, at once.** The web processes (the page's, its workers'), the network process
    and the GPU process get a SIGKILL as the view closes, by the pids WebKit gives in that same
    turn of the main loop: gone 2–7 ms later, a stopped one too. Each only while its executable is
    one of WebKit's helpers by name (`com.apple.WebKit.WebContent` and its variants,
    `.Networking`, `.GPU`): a number that is another program's since is passed over, its process
    gone. WebKit's own calls
    (`_terminateNetworkProcess`, `_terminateAllWebContentProcesses`) left a stopped process there,
    20 s on, its pid no longer said. One kind alone is not enough: with the web processes ended
    WebKit started one again for the page's workers, with the network process ended the requests of
    a page held up still got out (2 of 5 runs). One started between the close and the port's end is
    ended as well.
  - **The time.** They are gone 2–7 ms after the SIGKILL; what that adds to the whole close, until
    the port is free, was not told apart from the spread of a loaded Mac.
  - **Nothing of another view's.** The network process is every view's of a run. This run has one
    view; were another open in it, only the page's own web process would be ended, and the port
    kept while the network process is there
    (`m40_url_a_held_views_close_ends_no_other_views_process`).
  - **Which there are** is asked twice, and both answers are ended: WebKit's list
    (`+[WKProcessPool _webContentProcessInfo]`, `_networkingProcessInfo`, `_gpuProcessInfo`) and
    the view's own word (its `_webProcessIdentifier`, its store's `_networkProcessIdentifier`,
    `_gpuProcessIdentifier`), so one the list lacks goes too
    (`m40_url_processes_missing_from_webkits_list_are_ended_too`). A WebKit without the list has
    named them all where the view's pool counts no other web process
    (`m40_url_a_webkit_without_the_process_list_ends_them_too`).
  - **What it did not name costs 5 s and no more.** Where it may not have named them all (no list,
    and a worker's web process beside the page's), the port goes after the whole 5 s once every
    process that is known has gone: a leak would then need the unnamed one to be busy for longer
    than that (`what_cannot_be_told_costs_the_wait_and_no_more`).
  - **One WebKit is starting still is not named, and is not waited for.** A close within 150 ms of
    the first load, or within milliseconds of a helper's crash, left such a process alive with the
    port free. It has nothing of the page's yet: in 60 closes, those among them, nothing reached
    the rebound port, with such a process stopped and continued too. Its work would come from a
    turn of this process's main loop [inferred, not read in WebKit], which turns no more after
    `close_tunnel`; it ends with this process. Waiting for it would cost 5 s at every quick close.
  - **A process that is known and still there after 5 s keeps the port**: the child stays, its
    window ordered out, refusing, until that one has gone; B's `sopen` returns then. A quit that is
    not the window's close (the Dock's, a logout) waits the same 5 s at most inside macOS's own
    callback, after which macOS ends the process. A child that is killed ends nothing of WebKit's:
    its port is free at once, before they are gone.

  The master's own end (`-O exit`) without `sopen B`'s is a load that fails: `the session to <B>
  has ended`. Nothing on A outlives the window, and nothing reaches B after `sopen B`: no relaying
  listener, no ssh, no forward.
- **`localhost` and `[::1]` on B**: A's view always loads `127.0.0.1:<A's port>`, whatever word B
  wrote — A's listener answers that address only, and `localhost` on A also resolves to `::1`. So
  the page's origin and Host header are `127.0.0.1:<A's port>` (the decided alternative's cost,
  Tensions); B's sshd resolves B's own word.
- **The window** (`address::run_held`): the address window (09 §7) on the tunnel's address, its
  view held to the tunnel's origin in every frame and every request — a rule list of its own
  (block `.*`, then `^<scheme>://127\.0\.0\.1:<port>/`, its WebSocket `ws:`/`wss:` at the same
  host and port, `data:`, `blob:`), compiled per origin; the main frame and every subframe kept to
  that origin (a subframe's `data:`, `blob:`, `about:` too), a subframe out left to the list,
  counted (`Content::Held`, macOS `Scope::Held`); on Linux (`gtk::Scope::Held`, WebKitGTK) the
  same rule list as its content filter, a proxy of its own context that sends every connection
  to a dead proxy but the tunnel's `127.0.0.1:<port>`, and every frame kept to the origin by its
  policy — a frame's navigation out refused and said, as a file view's there (09 §3.4), nothing
  counted on the bar (WebKitGTK says nothing of a block, 09 §3.3); WebTransport and WebRTC off
  (§7). B's address is
  what it shows — the title `[from <B>] xtools — <address>`, the bar's document, every line, an
  engine's words included — never the tunnel's port (each `127.0.0.1:<A's port>` written as B's
  `<host>:<port>`). Outside requests blocked are counted on the bar (`N outside requests
  blocked`), so a page that needs another port of B's does not just look broken. A link clicked
  out (or a script's click) is refused and said, `<link>: not opened — the system browser is not
  offered for a page opened from <B>` — never A's browser or any app (`url::open` refuses in a
  `--from-origin` run too); its context menu has neither WebKit's Share nor Search With (measured
  in an address window's: Share on a link; on Linux every view's context menu is refused whole,
  measured for a right click on a link out). Scripts as an address window's (on, `scripts ON` in
  the warn colour, F2). Its own non-persistent data store (09 §2.5): nothing kept, nothing shared,
  and no server preconnect (§7, "The click"; on Linux its proxy holds that connection). Its
  failure lines name no `--browser`: `cannot load
  <address>: <why> — Cmd/Ctrl+R tries again`, where `<why>` is the tunnel's when a relay failed —
  `<B> did not forward <host>:<port>: nothing listens there, or its sshd forwards no TCP`
  (measured: a closed port and `AllowTcpForwarding no` give the same words through a mux client,
  `Stdio forwarding request failed: Session open refused by peer`), or `the session to <B> has
  ended`; a certificate `the certificate of <address> is not trusted, and this window takes no
  other`; a login or a client certificate `… asks for a login, which this window does not give`.
- **No other route**: no display here, or an engine that does not hold such a page (`Engine::held`:
  a WebKit without macOS's private switches; a WebKitGTK without its feature switches, whose GLib
  does not keep only the tunnel's port off the proxy, or on an X11 `DISPLAY` other than a local
  `:<n>`, §7), is exit 1 with its line — never the system browser. A WebKitGTK that refuses the
  view itself once the window is open (its per-view checks, §7) says why in the window, which
  loads nothing, and the run exits 0 when the window is closed.
- **§6.1 carries over whole**: `--here`, the session of its own and the log; master-only ssh; the
  F-key switch off (`gui::fkeys_for_run` returns for a `--from-origin` run; the address child never
  calls it); no git; no hand-off off sopen; the title; the end — `ended` once the window closes, B
  ending first leaving A's window as it is.

**The end.**
- The handler waits for every child of an `open`; once all have ended it sends `ended` with one
  code — the first non-zero child's, else 0; a child that could not be started or waited for counts
  as 1 — and nothing else (`handler::open`; a signal there is 128 + n, `ended_code`).
- B exits with that code: 0, 1, 2 and 3 as A's sopen meant them, anything else 1
  (`origin_proto::exit_code`), after `opened on <label>` for 0, else `sopen on <label> ended with
  status N` (`(signal n?)` above 128; `ended_line`).
- **B ending first** (Ctrl+C, a dropped session) closes the connection only. A's window stays: B
  cannot close A's windows, and unsaved edits there are never dropped (01 A11). B's sopen ends by
  the signal, so a shell says 130 after Ctrl+C (`ss_real_ctrl_c_closes_the_connection_only`,
  SS-4's `ss4_b_leaving_never_ends_the_child`).

## 7. Limits (threat model: root or the same uid on B can use the socket)

- What B can make A do: open B's own files on A's screen, in sopen's own windows (where the owner may
  edit them and save them back to B, as with `sopen B:/path`), and show a page B serves on its own
  loopback, in sopen's own address window held to the tunnel's origin (owner message 40 item 9) —
  nothing else. Ops `hello`, `open`, `address`; flags `hex`, `gui`; never `--app`, another host's
  URL, `--browser`, `--target`, `--here`, env, cwd or a host.
- **A page from B** (§6.1 "An address"): it reaches the tunnel's origin and nothing else on A —
  measured on macOS (`m40_url_a_held_page_reaches_nothing_but_its_origin`, a second loopback server
  here standing for A's own; Linux, WebKitGTK 2.54.3, is the bullet below): an image, a
  stylesheet, an iframe, a `fetch`, a WebSocket,
  preconnect and prefetch hints, a form posted out, a redirect of the main frame or of an image, a
  script's `location`, a link on the page, a script's click on a link out — no connection; a
  navigation out refused and said. **The click**: with WebKit's default store a script's click on a
  link out, refused by the policy, made a bare TCP connection to the link's host and port first
  (measured: one connection, no request — WV-B measured the same for an address window's click out
  on Linux); so a held view's non-persistent store is made from WebKit's private
  `_WKWebsiteDataStoreConfiguration` with `allowsServerPreconnect` off (`mac.rs` `held_store`),
  and the same click then made none (measured, five runs of five). A WebKit that does not answer
  those selectors shows no page from a session (`Engine::held`, exit 1 — failing closed, never the
  plain store); the owner's own click is not measured. **WebTransport and WebRTC** are off in a
  held view (`mac.rs` `features_off`: `WebTransportEnabled` and `PeerConnectionEnabled` of
  `+[WKPreferences _features]`, set by the private `_setEnabled:forFeature:` before the view is
  made): with them on, WebTransport from the page, a dedicated Worker or a same-origin subframe
  made a TCP connection with a TLS ClientHello and QUIC UDP datagrams to another port of A, past
  the rule list and with no event (measured in the control, an address window: 4 TCP connections,
  12 datagrams); each is switched off and read back off (`_isEnabledForFeature:`) before the view
  is made, and a listed feature that stays on refuses the view; with them off `typeof WebTransport` and `typeof RTCPeerConnection` are
  `undefined` there and nothing reaches the port, TCP or UDP (measured). A WebKit without those
  selectors shows no page from a session (exit 1); a feature it does not list is one it does not
  have. Held as well, as guards (each reaching the other server in the control): XHR,
  EventSource, `sendBeacon`, `<a ping>`, a CSP report, `@font-face`, `<object>`, `<embed>`,
  `<audio>`, a video redirected out, HLS (an outside variant playlist, segment and AES key), a
  Worker's `fetch` and `importScripts`, a SharedWorker's `fetch`, a service worker's `fetch`es
  (its script loaded and its own requests held; that it controlled the page, so that its fetch
  handler ran, is asserted on Linux only). A blocked WebSocket
  is not counted on the bar: WebKit says nothing of it through the delegate that counts the rule
  list's blocks (a reviewer measured: no event), so the bar's `N outside requests blocked` leaves
  WebSockets out. Its residual, the limit it is: **DNS** lookups of names a page writes are not contained (09 §3.3). The tunnel's listener is open to
  every process on A while the window is up, as any `ssh -L`; after the session's end it only
  refuses (§6.1), and it goes with the window. Another program may bind `0.0.0.0:<P>` beside it
  (an exact address and the wildcard coexist), but a connection to `127.0.0.1:<P>` goes to the
  tunnel's exact-address listener (measured 20 of 20), never to the other program.
- **Linux** (WebKitGTK; `gtk::tests::m40_url_*`). The asserted outcomes below hold on 2.54.3
  under X11 (Debian trixie in a container, `xvfb-run`, `:99`) and on 2.52.6 under Wayland (a
  private `kwin_wayland --virtual`); the numbers and lists printed were read on 2.54.3 only.
  A held view is held three ways: the macOS rule list as its content filter; a proxy of its
  own context — every connection to the dead proxy `http://127.0.0.1:0` but `127.0.0.1:<the
  tunnel's port>`, GLib's `ignore_hosts` entry with a port matching that port only (the
  origin, its `fetch` and its WebSocket reach it; another port of the same host, `localhost`,
  `[::1]` and `127.0.0.2` — at the tunnel's port and at another — reach nothing); and every
  frame's navigation kept to the origin by its policy, said when refused, the main frame's held
  at its main resource and behind it by the commit's check, as an address window's (09 §7).
  The filter alone and the proxy alone each held the page's outside requests, the form, the
  redirects and the script's `location` (a run with one taken away); a click's bare connection
  only the proxy holds. Asserted with no connection to a second loopback server here or to its
  neighbours (`[::1]`, `127.0.0.2` at both ports, `localhost`), each asserted to reach it from
  the control (an address window): an image, a stylesheet, an iframe, a `fetch`, a WebSocket,
  a redirect of the main frame and of an image, a form posted into a frame, a frame's script's
  `location`; XHR, EventSource, `sendBeacon`, `<a ping>`, a CSP report, `@font-face`,
  `<object>`, `<embed>`, a script, `preload` and `modulepreload` hints, a Worker's `fetch` and
  `importScripts`, a SharedWorker's `fetch`, a service worker's install, activation and fetch
  handler (the page controlled by it — the page reports `navigator.serviceWorker.controller` set —
  and its handler answering the page's request itself, both asserted), a preconnect hint (its bare
  connection). A form posted out and a script's `location` in the main frame are refused by the
  policy before any request and said; in the control they reached the other server in some runs,
  not all (an address window holds its main frame at its main resource, after the request can
  have gone, 09 §7), so their frame forms are what the control asserts. A link on the page asks
  nothing. Not exercised (no request in the control either, so they prove nothing): `<audio>`,
  a video redirected out, HLS (media asked for nothing here, not even its own origin's source), a
  speculation rules prefetch, a `<link rel=prefetch>` (WebKitGTK's `LinkPrefetch` is off).
  **The click**: a script's click, a detached link's and a real one on a link out are refused
  by the policy and said; with the filter alone each made a new bare TCP connection to the
  link's host first (no request — as WV-B's file view), with the proxy none: the proxy holds
  it, as `allowsServerPreconnect` does on macOS. **WebTransport**: a held view turns it off and
  reads it back off before the view is made (`webkit_settings_set_feature_enabled`, WebKitGTK
  2.42), and `typeof WebTransport` is `undefined` in its page, a frame, a Worker, a SharedWorker
  and its service worker (asserted) — that is the evidence: with it forced on in the control
  (the page, its frame and its Worker then have it, asserted) its session reached nothing, TCP
  or UDP, in our runs, so the held view's reaching nothing proves nothing by itself. A new view
  has it off where WebKitGTK lists it (asserted; 2.54.3 lists it). A listed feature that stays
  on refuses the view; one not listed is one this WebKitGTK does not have. **WebRTC**: every view
  has its setting off and a held view reads it back off; `typeof RTCPeerConnection` is
  `undefined` in all five (asserted). 2.54.3's build has none even with the setting on (printed,
  not asserted: a build's own). **The web process's network**: where the engine tests ran — X11
  `:99` and Wayland — the web process has a network namespace of its own and the network
  process sopen's (both asserted: `/proc/<pid>/ns/net`), so a socket the web process opened by
  itself — a media pipeline's own downloads, say — is on that namespace's own loopback, never
  this machine's. With X11 over TCP (`127.0.0.1:5`) the web process shared sopen's network —
  observed once by hand on 2.54.3, not a test — so any `DISPLAY` but a local `:<n>` or
  `:<n>.<screen>` (one not UTF-8 too) refuses a page from a session. The context menu is
  refused whole; the bar says no count of outside requests blocked. **Fails closed**:
  `Engine::held` — exit 1 before the window, on the windows' thread, GLib only (WebKit is never
  called off the GTK thread) — for that `DISPLAY`, a WebKitGTK without the feature switches
  (2.42) or the WebRTC setting's read-back (2.38), or one whose GLib resolver — the one WebKit's
  network process gives libsoup for a custom proxy — does not answer the tunnel's port direct
  and another port, `localhost`, `[::1]` and `127.0.0.2` with the dead proxy (asked at run
  time). A listed feature that stays on, WebRTC's setting read back on, or a held list that does
  not compile refuses the view itself: its window says why once and loads nothing — its page's
  server is asked nothing (asserted for the list) — and the run exits 0 when the window is
  closed (the dispatcher's ruling: failing closed as the sandbox's read-back does). GLib's host
  rule matches a name's suffix too — `http://a.127.0.0.1:<the tunnel's port>/` is answered
  direct (asserted) — but WebKit's URL parser refuses a name ending in `.127.0.0.1` (`new URL`
  throws: asserted), so a page cannot name one.
- Addresses: §6's `address` rules — B's loopback words only, port 1–65535, path ≤ 2048 bytes with
  no control, bidi control or format character (Unicode Cf: U+200B, U+FEFF…), space, `\`, `#`
  and not `//` first; A's port a random dynamic one, never B's, never one something listens on,
  on `127.0.0.1` only.
- Paths: absolute, UTF-8, ≤ 4096 bytes, no NUL, no C0/C1 or bidi/format controls (§6.1's list), no
  `/../`, not `//` first (A writes `B:/abs`, and `B://host/x` would be an address to A for a B
  named `http`; review round 1); ≤ 16 per request (and the 8 KiB cap).
- Rate: ≤ 4 children alive, ≤ 30 opens a minute (an address one, as a file); 2 s to read a request; errors never show A's paths or
  environment.
- The socket: 0600 in a 0700 dir on B; A's listener in A's 0700 state dir; a compromised B cannot point
  the forward elsewhere (OpenSSH connects only the registered target).
- Not in this spec: opening **A's** files from B (`origin:PATH`, the owner's message-24 example
  `sopen --target origin origin:~/A.mp3`) — it would let B choose A's paths. Deferred, not dropped;
  until then `origin:PATH` is refused as a source (exit 2, `session::ORIGIN_NOT_A_SOURCE`).

## 8. Acceptance

- SS-1 A stand-in `ssh` (a script recording argv; a fake master answering `-O`) → each step's exact
  argv; `-p` refused; a command routed as §2; a failed `-O forward` → one warning, a plain session;
  end (exit, SIGHUP, SIGTERM) → `-O check`, `-O cancel`, the socket removed, the listener gone; a dead
  master → no new login at the end.
- SS-2 `sopen B` routing: a Host alias with no `./B` → login; `./B` present → the file; not an alias →
  a new text file as today.
- SS-3 The client and real-sopen discovery: env, scan (client and `origin` only), refused vs timeout,
  two labels; a plain open on a real sopen never scans; the precedence order; outside a session a
  launcher hands off to a real sopen and inside one the client keeps plain opens; the "real sopen" rule
  (a launcher at `~/.local/bin/sopen` or anything under `…/remote/` is never one) and
  `SOPEN_REMOTE_HOP` (no loop: launcher → client → launcher ends after one hand-off); a plain open in an
  old pane with a real sopen stays on B (by a recording stand-in, not a window).
- SS-4 The A handler: whitelist, path rules, limits, the child's argv and environment; `ended` relayed
  with fixed sentences only; B's Ctrl+C leaves A's window; text from B opens in xtools's editor and B's
  command returns when it closes; **log out with a window from B still open, then Save there** → the
  save lands and the window lives (its output goes to the file); **master-only**: with the master
  removed and key authentication still available, the child's read and Save fail (edits kept, the
  failure said) and no new connection or authentication is attempted (sshd's log / a stand-in counting
  connections); with the master alive, an alias that uses `ProxyJump` still reads through it.
- SS-5 Install: exclusive create, a corrupted upload refused, a damaged installed client replaced, two
  installers at once, reuse; the `~/.local/bin/sopen` rule (created only when B has no real sopen —
  a brew sopen outside the `sh -c` PATH counts — and `~/.local/bin` is on the login PATH; never
  replacing); `RequestTTY force` with A's stdin not a terminal → `-tt`.
- SS-6 **Live receipt** (A = the owner's Mac, B = their Linux laptop; windows open only on the Mac): in
  tmux on A `sopen <B>`; in it `sopen ~/x.png` → a window on A titled `[from …]` on `<B>:/home/…/x.png`
  (screenshot), B waits, closing the window ends B's command with 0 — **with B's sopen the current
  release, older than this feature** (new A, old B: the client answers in the session); a second session
  at once; a tmux pane on B started before (no origin variables), B's sopen still the old release → the
  first line's command `<client path> --target origin ~/x.png` opens on A and the old sopen is never
  run (a wrapper counting its runs); once B's sopen has SS-real, `sopen --target origin ~/x.png` does
  the same; logout → no socket on B (`ls`), no listener on A. No window ever opens on the laptop (the B-local branch is SS-3's).
- SS-7 A clean B: a host (or container) with no sopen and `~/.local/bin` on the login PATH → the first
  session installs, and a shell started before it (its PATH already holding `~/.local/bin`) finds
  `~/.local/bin/sopen` and opens on A; B refusing stream-local forwarding → one warning, a plain session.

## 9. Work units

| ID | Scope | Depends |
|---|---|---|
| SS-client | §5 crates and CI (`clients` job, embedding), §4 client side, §6 protocol in `origin-proto` | — |
| SS-wrap | §2 command, §3 steps, §6 A handler incl. `--from-origin`, §7 limits | SS-client |
| SS-real | §4 real sopen on B: `SOPEN_ORIGIN_SOCK` in `forward::choose`, 01 §4a | SS-wrap |
| SS-docs | README (§2 differences), 01 §4a, AGENTS.md exception, 11's sections that 16 kept brought in (§6.1) and 11 retired | SS-real |

All four have shipped; their PRs and receipts are in `origin/loop.done.md`.

## Tensions

- **"The client answers every plain open itself" (§4) vs a login shell that reorders PATH (§3.6)**,
  measured in SS-6 (2026-12-02): BOOT's PATH holds only until the login shell's startup runs. Settled
  for fish by `-C` after its config; for bash and zsh — whose startup files BOOT cannot follow without
  touching the owner's — a plain `sopen` inside the session is B's own sopen whenever its startup puts
  that first, and reaches A only once that sopen has SS-real; the first line says so meanwhile.
- **The tunnel as the view's own HTTP proxy vs a loopback listener the view loads (M40-url,
  decided 2026-12-15).** A proxy would keep the origin, the Host header and `localhost` as B wrote
  them, A's port would never be B's choice, and on Linux it would also catch the bare connections
  09 §7 measured past the policy. Not taken: on macOS it needs `WKWebsiteDataStore`'s
  `proxyConfigurations` (macOS 14, `nw_proxy_config_t`), which the repo's `objc2-web-kit` 0.3.2
  leaves out (its `translation-config.toml`), and whether either engine sends a loopback host
  through a per-view proxy is not measured. Taken: a listener on `127.0.0.1` at a random dynamic
  port of A's own (never B's: round 1, a reviewer's measurement) that the view loads,
  so the page's origin and Host header are `127.0.0.1:<A's port>` — a dev server that checks its
  Host against `localhost` alone refuses it — and a click out's bare connection is held off on
  macOS by a private WebKit switch, on Linux by a dead proxy of the view's own that lets only
  the tunnel's port through (§7).
