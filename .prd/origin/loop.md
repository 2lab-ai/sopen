# origin — loop (open items only)

Status: done (2026-12-03). Target: [`ssot.md`](ssot.md); contract: [`../16-sopen-ssh.md`](../16-sopen-ssh.md).
Round 0 (the research and the first spec) and round 1 (`sopen B`: SS-client, SS-wrap, SS-real, SS-docs
and SS-7's clean-B receipt) are closed — [`loop.done.md`](loop.done.md). Nothing is open.

## Build facts

- Measured 2026-11-24: the Mac's ssh client OpenSSH 10.3p1; the Linux host's OpenSSH 10.5p1, its
  sshd sets none of `StreamLocalBindUnlink`, `AllowStreamLocalForwarding`, `AllowTcpForwarding`
  (defaults apply); its `XDG_RUNTIME_DIR` is a 0700 directory. The Mac's sshd accepts only
  `LANG LC_*` environment.
- A clean B for receipts (SS-7, 2026-12-03): a throwaway Ubuntu 24.04 container with openssh-server
  on a loopback port, reached through a scratch ssh config (an `ssh` wrapper adding `-F` first on
  PATH, so `sopen ssh <alias>` takes it — the plain `sopen <alias>` reads only `~/.ssh/config`);
  windows from it open on the Mac, and `SOPEN_SCREENSHOT` set on the `sopen ssh` run reaches A's
  child, which shoots its window and ends.
