---
title: sopen ssh B — prior art, OpenSSH facts, design (research, 2026-12-01)
status: research note; input to 16-sopen-ssh.md (owner message of 2026-12-01)
---

# `sopen ssh B`: a reverse open channel from B to A

Two inputs: a prior-art and OpenSSH-source survey (experiments on macOS localhost, OpenSSH 10.3p1), and a
live spike A = macOS → B = Linux over Tailscale (`origin-wrapper-spike.md`). Pinned permalinks for every
prior-art claim were in the research hand-back; the table keeps the conclusions.

## Bottom line
- The wrapper design holds: a per-session random Unix socket forwarded A → B, the env exported by the
  remote command, B's `sopen` sending a one-line request, A opening `B:/abs` itself (A → B only).
- **Add the forward with `ssh -S CTL -O forward -R …` on sopen's ControlMaster**, not `-R` on the
  interactive ssh: a forward that fails through a mux client makes ssh drop multiplexing and log in again
  (`mux.c` L2459-2470, `ssh.c` L1650-1657, measured); `-O forward` exits 255 cleanly (kitty does this).
- **Do not upload A's release binary**: `sopen-linux-x86_64` is 93 MB and needs `libasound.so.2`,
  `libstdc++.so.6`, GLIBC_2.35 — it won't start on a headless server or Ubuntu 20.04/Debian 11/RHEL 8,
  and a Mac A's binary is the wrong platform anyway. B needs a **tiny static client** (musl) that
  resolves paths, connects to the socket and sends one line — embedded in A's binary, uploaded over SFTP
  on the same master, verified by hash.
- **Name: `sopen ssh [ssh-args] DEST`.** `target.rs:75`: a word with no `:` is a local path; `B:` already
  means B's home. `sopen ssh` follows `channel`/`update` (`main.rs:207-215`).

## Prior art 
| Tool | Back channel | Env | Install | Security | tmux |
|---|---|---|---|---|---|
| rmate | TCP 52698 `-R`, or a fixed `~/.rmate.socket` | fixed port | manual | none (loopback TCP open to all users) | works (fixed) |
| VS Code Remote-SSH `code` | per-terminal random Unix socket, relayed by its server | injected `VSCODE_IPC_HOOK_CLI` | server on B, or local download + transfer; glibc ≥ 2.28; keep 5 | same uid can drive the window | broken (issue #2763 since 2020) |
| kitty `kitten ssh` | TTY for bootstrap; remote control `-R 0:<sock> -O forward` on its ControlMaster | in a tarball over the TTY | shell integration re-sent each connect; `kitten` downloaded on first use, no checksum | "full access to the local computer" | "may or may not work" |
| iTerm2 `it2ssh` | OSC 1337 conductor in the pty | conductor `setenv` | uploads over the TTY | in-band channel spoofable (Calif, 2026-04-17) | tmux passthrough |
| xxh / sshrc | none | in the command | rsync/scp; mktemp per session | n/a | n/a |
| clipper / lemonade | fixed `-R` socket / TCP | — | manual | no auth | fixed path → stale-socket problem |
No tool does exactly this; the closest are kitty's `-O forward` on a master + env from the bootstrap, and
VS Code's per-terminal random socket. Everyone loses the env in tmux.

## OpenSSH facts (V_10_3_P1 `2d98db9`)
1. B's **sshd** creates the `-R` socket (server `fwd_opts`: mask 0177, unlink off; `servconf.c`
   L476-479); the client's `StreamLocalBindUnlink` affects only `-L`. Socket `srw-------`.
2. Needs `AllowStreamLocalForwarding` (default yes), not `DisableForwarding`, not a `restrict` key.
3. sshd never unlinks a forwarded socket (`misc.c` L2001-2041, `channels.c` L4029-4096): a reused path
   → "remote port forwarding failed", exit 255 with `ExitOnForwardFailure`. → random path per session;
   the client removes stale sockets (exact name, type, owner match).
4. `sun_path`: 104 bytes macOS, 108 Linux; tokens in a `RemoteForward` path expand on **A** → B's path
   absolute, its dir created first.
5. The socket exists before the session's command starts (`ssh.c` L2241-2337).
6. A forward through a mux client is added to the **master** and outlives the client until `-O cancel`;
   an idle master with `ControlPersist` exits (a killed A leaks the forward ≤ ControlPersist).
7. With a command, sshd runs `shell -c cmd` (non-login) and skips motd/"Last login" (`session.c`
   L1640-1670, L711-785); `SSH_TTY` is set with a pty; `exec $SHELL -l` gives a login shell (zsh, bash,
   fish measured).
8. `SendEnv`/`SetEnv` need `AcceptEnv`; exporting in the command needs nothing.
9. `-o` on the command line wins; a command line plus a configured `RemoteCommand` is fatal (sopen
   already passes `RemoteCommand=none`, `forward.rs:439-442`).
10. `-R` Unix sockets work through ProxyCommand/ProxyJump (measured with `ProxyCommand ssh -W`).
11. A compromised B cannot redirect the forward: A's client connects only to the registered local target
   (`channels.c` L4859-4878).

## Design (as recommended; decisions reversible)
- **Master**: sopen's existing `cm-%C` (`sftp.rs:688-722`: `-S <state>/cm-%C -o ControlMaster=auto -o
  ControlPersist=60s -o ServerAliveInterval=10 -o ServerAliveCountMax=3`): one login covers probe,
  install, forward, shell and later SFTP reads.
- **Steps**: `ssh -G` (resolve; `remotecommand`, `requesttty`) → probe (`uname -s/-m`, `$HOME`,
  `$XDG_RUNTIME_DIR`, `id -u`) → run dir on B (first of `$XDG_RUNTIME_DIR/sopen`, `~/.sopen/run`,
  `/tmp/sopen-<uid>` whose `<dir>/<16hex>.sock` fits 100 bytes; 0700, lstat-checked: a dir, not a
  link, owned by the uid, `mode & 077 == 0`) → install the client if needed → A listens on
  `<state>/rev-<id>.sock` → `ssh -S ctl -O forward -R <run>/<id>.sock:<state>/rev-<id>.sock DEST` (255 →
  one warning line, plain ssh) → session `ssh M -t -o RemoteCommand=none DEST -- exec sh -c '<BOOT>'
  sopen-ssh <sock> <label> <clientbin dir> <user RemoteCommand>` → on exit: `-O cancel -R`, remove B's
  socket over SFTP (exact recorded path, lstat a socket), unlink A's listener, exit with the session's
  status.
- **BOOT** (POSIX sh, passed so B's login shell never parses it): export `SOPEN_ORIGIN_SOCK`,
  `SOPEN_ORIGIN`, prepend the client's dir to PATH; replay the user's `RemoteCommand` if any; print
  `/etc/motd` unless `~/.hushlogin`; `exec "${SHELL:-/bin/sh}" -l`.
- **B-side client `sopen-remote`** (installed as `sopen` on the session's PATH): std-only Rust, musl
  x86_64/aarch64 + macOS arm64/x86_64, built in CI and embedded in A's binary with hashes; cached at
  `~/.local/share/sopen/remote/<sha12>/sopen`, uploaded over SFTP (exclusive create → read back →
  SHA-256 equal to the embedded hash → 0755 by handle → rename), launcher
  `~/.local/share/sopen/remote/bin/sopen`. It handles `sopen [--hex|--gui] PATH…` (realpath on B, one
  request, prints the reply); anything else `exec`s the next `sopen` on PATH. A real sopen on B gets the
  same discovery: in such a session a plain `sopen X` goes to the origin; explicit `--here`/`--target`
  win. Never replace an existing `~/.local/bin/sopen`.
- **Protocol**: one JSON line each way per connection, request ≤ 8 KiB: `hello` → `{label, started}`;
  `open {paths, flags}` → `{ok}` / `{ok:false, msg}`. A checks each path over SFTP (stat) and starts a
  detached `sopen --here [--hex|--gui] -- DEST:/abs` (argv only; the host is the `sopen ssh`
  destination as `Target::Remote`, never re-parsed from B's string).
- **Discovery without the env** (tmux, old shells): `$SOPEN_ORIGIN_SOCK` if it connects; else scan the
  run-dir candidates for `^[0-9a-f]{16}\.sock$` (a socket, my uid, a 0700 dir), 200 ms connect each,
  stale ones unlinked on exact match; one live → use; several with one label → newest `started`;
  several labels → refuse and list (`SOPEN_ORIGIN=<label>` picks); none → `no sopen ssh session
  reaches this host`, exit 1. Hint once: PATH entry and tmux `update-environment SOPEN_ORIGIN_SOCK`.

## Threat model
- Other users on B: 0600 socket in a 0700 dir (the dir is the real guard; `/tmp` pre-creation blocked
  by the owner/mode check). Unlike rmate/lemonade, no loopback TCP.
- Root or the same uid on B (or a compromised sshd): can only ask A to **open B's own files on A's
  screen** — nuisance and crafted files fed to A's decoders without the owner starting it. Limits: ≤ 4
  opens in flight, ≤ 30/min, 2 s read timeout, ≤ 16 paths/request; errors never reveal A's paths or env.
  A token adds nothing (the same uid can read it).
- Whitelist: ops `hello`, `open`; flags `hex`, `gui`. Never `--app`, URLs, `--browser`, `--target`,
  `--here`, env, cwd or a host. Paths: absolute, UTF-8, ≤ 4096 bytes, no NUL or control characters, no
  `/../`.
- A side: listener in A's private 0700 state dir (`create_private_dir`, `sftp.rs:618-686`).
- A socket, not the terminal: in-band TTY channels can be spoofed by printed output (iTerm2, 2026).

## Degrades to plain ssh + one warning line
B refuses stream-local forwarding (`AllowStreamLocalForwarding no`, `DisableForwarding`, `restrict`);
`ForceCommand` (no env/PATH; discovery still finds the socket); non-OpenSSH B [unverified]; an OS/arch the
client does not cover. Unverified: Linux errno details, the client's size.
