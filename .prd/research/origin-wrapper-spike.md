---
title: origin by wrapper — spike (A = macOS, B = Linux over Tailscale), 2026-12-01
status: research note, input to the `sopen ssh B` design (owner message of 2026-12-01)
---

# `sopen ssh B` — the measured facts

A = macOS (OpenSSH_10.3p1), B = Linux x86_64, glibc 2.44, OpenSSH_10.5p1, fish login shell, sshd with
default StreamLocal options, `PrintMotd no`. Scripts kept with the spike's working notes (not in the repo).

1. **`-R <B path>:<A path>` Unix socket**: created on B mode 0600, owner = the user, in a 0700 dir.
   sshd **never removes it** — not on a clean exit, a killed client, `-O cancel` or `-O exit`. A reused
   path fails (`remote port forwarding failed for listen path …`, exit 255 with
   `ExitOnForwardFailure=yes`, and the remote command never runs); client-side
   `StreamLocalBindUnlink=yes` changes nothing (it is a server option). → **a fresh random path per
   session, and the wrapper removes its socket (and dead ones it finds) itself.** Two concurrent
   sessions on different random paths work side by side.
2. **Path limits on A (macOS)**: a Unix socket path < 104 bytes; the forward target must contain a `/`
   (a bare name is a bad spec); a relative `./` target resolves against the ssh *master's* cwd. →
   A's socket lives under a short absolute dir (e.g. `$TMPDIR` is too long on macOS:
   use `~/.sopen/run/` or `/tmp/sopen-<uid>/`).
3. **Login shell with the env**: `ssh -t -R … B 'export SOPEN_ORIGIN=<path>; exec $SHELL -l'` → the
   variable arrives in fish, the shell is a login shell (same fastfetch banner as plain `ssh -tt`, no
   motd either way), the socket round trip works from it. Only difference: one extra `~/.local/bin` in
   PATH. Fish expands `$VAR` inside double quotes before `sh` sees it — the bootstrap must be written for
   `sh` and passed so the remote login shell (fish or not) never parses it (`sh -c '…'`).
4. **ControlMaster from the wrapper** (`-o ControlMaster=auto -o ControlPath=… -o ControlPersist=…`, no
   config change): a probe then the interactive session with `-R` reuse one authentication (0 new auths
   in the second client); `-R` works over a muxed session; the forward stays alive after the muxed
   client exits until `-O cancel`/`-O exit` (and the socket file stays on B even then). ControlPath
   ceiling on macOS = 86 bytes (ssh binds a temp name 17 bytes longer). sopen already runs such masters
   (`~/.local/state/sopen/cm-<%C>`), so the wrapper can reuse that directory.
5. **Killing A's ssh**: without a pty, B's processes live until their next I/O on the socket
   (BrokenPipe); with a pty, B's session and its children are gone within ~1 s.
6. **Shipping a binary over the connection**: 30 MiB in 7.95–8.93 s (≈3.5 MB/s over Tailscale direct),
   sha256 equal both sides; the real `sopen-linux-x86_64` (93 MB) would take ≈ 25 s [추정]. B needs
   `sopen-linux-x86_64` (glibc build). B here already has `sopen 0.1.0 (preview e7fdd3b6d33b)` from
   Homebrew at `/home/linuxbrew/.linuxbrew/bin/sopen`.
7. **Security notes**: the wrapper must not rely on host-key pinning for trust — a user's alias may turn
   host-key checking off — trust comes from A having started the ssh itself. B → A has no network path
   in the design (only the forwarded socket); `SSH_CONNECTION` on B shows A's address, which the design
   never uses.
8. A's clock was 4.06 s behind NTP during the spike; don't compare timestamps across hosts.
