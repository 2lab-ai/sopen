# origin — done (append-only)

Loop: ./loop.md · Each closed row or round appends one block at the bottom; nothing above it ever
changes. Rows here are snapshots, frozen when they moved.

## R0 (part 1) — OR-R closed 2026-11-24

- Result: `../research/origin.md`. Recommended route (a2): sopen's own agent on A behind
  `ForwardAgent <path>` in the owner's plain `ssh B`. B's sshd makes a per-session socket in
  `~/.ssh/agent` and sets `SSH_AUTH_SOCK`; nothing is installed or configured on B. The prototype
  between the Mac (A) and the Linux laptop (B) proved these:
  - hello and a 64 KiB range of a file on A, with the right SHA-256;
  - B with no network to A (`unshare -rn`);
  - two concurrent sessions;
  - the sockets cleaned up after `kill -9`;
  - B getting no key use (`ssh-add -l`: no identities).

  Killed: a fixed-path `RemoteForward` (a stale socket blocks the next session unless B's sshd
  changes), forwards added to a ControlMaster, and a port on A (a B→A connection; root; NAT). Kept as
  a fallback: a pty proxy (`sopen ssh B`), 2.0–4.3 MB/s. Measured costs: one agent channel moves
  1.1–2.0 MB/s (8 striped: 5.8–7.0), a stuck agent freezes the owner's A→B session, and A needs an
  ssh-agent of its own.
- The orchestrator read the prototype's session log: every forwarded connection's first message
  carries a host key whose fingerprint equals the Linux laptop's own ed25519 host key, re-read there
  with `ssh-keygen -lf`. After the runs, B's `~/.ssh/agent` holds 0 entries and B's research folder
  is gone.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| OR-R | ✅ done 2026-11-24 | Research with a running prototype: how sopen on B reaches A when only A→B ssh exists, what `sopen allow B` sets up, the threat model, and the fit with message 23's TUI. Output: `../research/origin.md`. | research unit |

## R0 (part 2) — OR-SPEC closed 2026-11-25

- Written as `../11-origin.md`. It specifies:
  - the protocol on the forwarded socket;
  - what B may read;
  - opening on A's screen;
  - the agent and its supervisor;
  - how B finds origin;
  - `sopen allow`;
  - the threat model, acceptance, the test plan and the work units, with the OR-0 spike first.
- Reviewed by two engines.
  - **Round 1 was FIX.** 9 + 13 must-fixes; merged, 18 items.
  - **Orchestrator decisions D13–D17:**
    - D13: non-local objects are refused.
    - D14: B's opens start no git. A's sopen may start only the viewers' ffmpeg and ffprobe, and A's ssh to the pinned B.
    - D15: `--repin`.
    - D16: the pin holds on every A→B connection made for B.
    - D17: a supervisor bounds a single stall. A double stall is an accepted residual.
  - **The fix-check was FIX: 3 + 7 gaps in the fixes.** They covered DNS-vouched host keys, masters reused across a re-pin, socket name lengths, O26 in practice, the descriptor budget, test placement, the mount oracle and later cache folders.
  - **No third review round.** The orchestrator checked those fixes at their cited lines on 2026-11-25. O31's arithmetic holds: `R + 4·C + P = F`, with a floor that keeps every pool positive.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| OR-SPEC | ✅ done 2026-11-25 | The numbered document for route a2 (sopen's own agent behind `ForwardAgent <path>` in the owner's plain `ssh B`), with the orchestrator's decisions below, reviewed by two engines before any code; work units. | orchestrator |

## R1 part 1 — closed (2026-12-01)

Message 32 chose the wrapper (`sopen B` in place of `ssh B`) over 11's route a2; 11's spike and units
for a2 are superseded, nothing of them was built.

- **The wrapper's spike** ran 2026-12-01 between the owner's Mac (A) and Linux laptop (B):
  [`../research/origin-wrapper-spike.md`](../research/origin-wrapper-spike.md) — a per-session `-R`
  Unix socket works (0600, never removed by sshd, a reused path fails), the env reaches B's fish login
  shell, one login covers probe, forward and session on a ControlMaster, 30 MiB ships in ~8 s.
- **The prior-art and OpenSSH-source research**: [`../research/sopen-ssh.md`](../research/sopen-ssh.md)
  — the forward added with `-O forward` on the master (a failed `-R` through a mux client logs in
  again), a small static client in place of the 93 MB app on B.
- **The contract**: [`../16-sopen-ssh.md`](../16-sopen-ssh.md), reviewed by two engines (gpt-6 and
  opus) for four rounds before it was committed.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| OR-0, OR-units | ⚫ superseded 2026-12-01 | 11 §16's spike and units for route a2 (`ForwardAgent`). Message 32 chose the wrapper (16), and the wrapper's spike ran on 2026-12-01 ([`../research/origin-wrapper-spike.md`](../research/origin-wrapper-spike.md)); 11 is marked superseded by SS-docs | — |

## R1 part 2 — `sopen B` shipped, closed 2026-12-03

SS-units (16 §9) closed: the four units in order, each merged, published to the preview channel and
taken live on the owner's machines (A = the Mac, B = the Linux laptop), then SS-7 on a clean B.

- **SS-client** — #228 · merge 38cfe24 · preview 38cfe24ab88f (2026-12-02): the protocol and client
  crates (`crates/origin-proto`, `crates/sopen-remote`), the CI `clients` workflow, the four clients
  embedded with their SHA-256.
- **SS-wrap** — #229 · merge 1ff24cc (2026-12-02): `sopen B` / `sopen ssh B`, the steps on the
  master, A's handler and `--from-origin`, the limits. Its preview did not publish: the app carried
  the client's marker once, 5 not 4. The fix, #230 · merge eb394db · preview eb394db71626
  (2026-12-03). After that deploy: in a `sopen B` session on the Linux laptop with a fish login
  shell the client came first, and a plain `sopen <png>` opened on the Mac titled `[from <B>]`,
  exit 0; logout left nothing.
- **SS-real** — #231 · merge 174b460 · preview 174b46038599 (2026-12-03, after one rerun of an
  unrelated flaky test, `s8::es3…`, recorded in `../xtools/loop.md` F-timing): B's own sopen
  follows the session (`forward::choose`, 01 §4a). After that deploy: in bash with brew's sopen first
  on PATH, a listing probe and a plain `sopen <png>` went to the Mac, the same title, exit 0; logout
  left nothing.
- **SS-docs** (this ledger's PR): README's `sopen B` section; 01 §4a's order with the session and
  `origin` as a target; AGENTS.md's two exceptions (the client installed on B; the private-sshd
  tests); 16 marked shipped, present tense, `forward::choose` cited by name, 11's child and end rules
  brought in as §6.1 as the code keeps them; 11 deleted (git history keeps it), every link to it
  re-pointed but this ledger's frozen R0 part 2 line. The review's one code nit: inside a session
  `sopen --hex <a file not there yet>` — and, found on the way, `sopen new.png` — named `sopen
  --here opens a new file on this machine`, which `--here` never does there (ED-new takes no
  `--hex`, `--app` or non-text name); `to_session` now names it only where ED-new's own predicate
  (`new_text`) would make the file — RED then GREEN for each in `tests/cli/ss_real.rs`
  (`ss_real_a_file_not_there_yet_is_refused_naming_here`).
- **SS-7** (16 §8), live, 2026-12-03, with A the Mac's installed preview 174b46038599 and B a
  throwaway Ubuntu 24.04 container (openssh-server on a loopback port, a user `b` with
  `~/.local/bin` on its login PATH, no sopen, key authentication): `sopen ssh <alias>` — the first
  session installed the linux-aarch64 client under `~/.local/share/sopen/remote/<sha12>/` (its
  SHA-256 starting with the folder's name), the launcher at `…/remote/bin/sopen`, and
  `~/.local/bin/sopen` (B had no sopen); the first line was only `from a shell started before this
  session: <client path> --target origin FILE`; the socket 0600 in `~/.sopen/run` (no
  `XDG_RUNTIME_DIR` there). In the session `command -v sopen` gave `~/.local/bin/sopen`, and
  `sopen ~/x.png` said `opened on <A>`, exit 0: A's child shot its window titled `[from <alias>]
  <alias>:/home/b/x.png` (looked at: the picture in the image window). A bash login shell started
  before the session (`docker exec`, its PATH already holding `~/.local/bin`, no session variables)
  then ran `sopen ~/y.png`: `~/.local/bin/sopen` found the session by the scan, `opened on <A>`,
  exit 0, its window shot the same way. Logout: exit 0, B's run folder empty, no `rev-*.sock` on A.
  The second clause: with `AllowStreamLocalForwarding no` on B, `sopen ssh <alias> <command>` said
  one line — `<alias> did not take the session's socket (muxclient: master forward request failed):
  it refuses stream-local forwarding, or the path is taken; a plain session — sopen there opens on
  <alias>` — ran the command with no `SOPEN_ORIGIN_SOCK`, exit 0, nothing left. The container, its
  image and the scratch ssh config were removed. The plain `sopen <alias>` route was not taken here:
  it reads only `~/.ssh/config`, which this receipt did not edit (SS-2's tests and SS-6 cover it).
- Route a2's decisions 1–17 (2026-11-24/25), kept in `loop.md` while 11 was the plan, leave it with
  11; `loop.md` at 174b460 and 11 in git history hold them.

### Closed rows

| ID | Status | What | Who |
|---|---|---|---|
| SS-client | ✅ done 2026-12-02 | 16 §5 crates and CI (`clients`, the embedding), §4's client, §6's protocol in `origin-proto`. #228 | coder |
| SS-wrap | ✅ done 2026-12-03 | 16 §2 command, §3 steps, §6 A's handler and `--from-origin`, §7 limits. #229, its publish fixed by #230 | coder |
| SS-real | ✅ done 2026-12-03 | 16 §4: B's own sopen follows `SOPEN_ORIGIN_SOCK` (`forward::choose`); `origin` as a target; a silent session refuses. #231 | coder |
| SS-docs | ✅ done 2026-12-03 | README, 01 §4a, AGENTS.md's exceptions, 16 shipped with §6.1, 11 retired; the `--hex` new-file hint. Its PR is the one this ledger rides in | coder |
| SS-7 | ✅ done 2026-12-03 | 16 §8 SS-7 live on a clean B container: the first session installs, `~/.local/bin/sopen` made, a plain open and a pre-session shell's open reach A; forwarding refused → one warning, a plain session | coder |
| SS-units | ✅ done 2026-12-03 | Message 32's route, the rows above | coder |

### SS-docs review round 1 (2026-12-04)

- The `--here` hint's rule was still partial: `to_session` asked `new_text`, but `--here` makes a
  new file only on ED-new's whole rule, `new_text_run` — also this run's terminals and hooks (with
  pipes, 01 A2's route to an editor takes no missing file). It now asks `new_text_run`, the rule
  `run_open` asks. RED (a pipe's `sopen new.txt` in a session named `--here`), then GREEN; a run
  on a pty pins the terminal case, the hint shown, in the same test.
- README: `--here` needs sopen itself on B — the client only opens files and refuses `--here`,
  `--app` and sopen's other commands (`this sopen only opens files`) — and makes a new text file
  only on a terminal.
