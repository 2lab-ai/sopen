# 19 — A lost connection comes back by itself (M40-net)

Status: planned (2026-12-23). Owner, message 40 item 1 (`xtools/ssot.md`): xtools opened on a remote folder should make its connection
again by itself when the network changes; today it stays disconnected until it is opened again.

**Done when**: xtools is open on `host:/dir`; the network changes, or the machine sleeps and wakes, or the link is gone for a minute and
back. Without a key pressed the lists, the preview, an open viewer, the git panel, the tree and a page on that host work again at the
place they were, and what was on the screen stayed there meanwhile, with one line saying that there is no connection.

## 1. Today (read at `b6c199f`)

- Everything on a host goes over sopen's one ssh master (`<state>/cm-%C`, ControlPersist 60 s, keepalive 3 × 10 s). `ssh -O check` asks the
  local process alone, so a master whose link is dead is used again until its keepalive ends it.
- A listing, a preview's preparation, a Save's first look and git's reads connect once more when they fail. A stream does when it is read
  again. The tree, a page view and a running file operation never do. An idle list notices nothing.
- A read's error loses whether the server answered or the link is gone (`remote::sftp::answered` is asked for changes alone).

## 2. The link

One **`Link`** a remote browser (one host each), a thread of its own that lives as long as the browser: never one for a local browser,
nor for `--from-origin`, where the session's end is final (16 §6). It is `Up`, `Down` (since when) or `NeedsLogin`.

**It looks again** when, and only when:

1. the master's control socket is gone (a `stat` of the path every 2 s: the list's own session keeps a living master there);
2. this machine's addresses changed (`getifaddrs`, every 2 s: the set of up, non-loopback addresses; link-local ones left out);
3. the wall clock ran ahead of the monotonic one by over 10 s between two looks: the machine slept (`Instant` stops in sleep on both systems);
4. somebody on this host reports a request that ended without the server's answer (§4), or git a lost or timed-out read.

Nothing is asked of the network while none of these happens: a probe would keep the master up for good (16 §6.1).

**The look** is a new SFTP session over the master, 5 s at most. It works: `Up`, and that session becomes the lists' (§3) if theirs was
reported lost. It does not: `Down`, and at once:

- **A new master.** Under a lock file beside the socket (`flock`; two sopen runs on one host, one start): when the master there is still the one
  that was looked through (`-O check` names its pid), `ssh -O stop`, which lets go of the socket and leaves its sessions to end by
  themselves, never `-O exit`; when another has taken its place meanwhile, that one is looked through instead. Then the start that never asks (`start_unasked`: BatchMode, no askpass), whoever started the browser. Every one of these
  processes has a time limit.
- **Tries**: at once, then after 1, 2, 4, 8 and every 15 s; after five minutes every 60 s. An address change or a wake: at once, the count from the start.
- **ssh refused for want of an answer** (a password, a passphrase, an unknown host key): `NeedsLogin`, no more tries by itself but on 2 and
  3. A key that lists goes the way it goes today, where ssh may ask.

`Up` after `Down` raises the link's **generation**, and asks the window for a pass. A hidden window catches up in its next pass.

## 3. What comes back, by itself

| Who | While down | Once up |
|---|---|---|
| Lists | rows, bar, selection stay. A listing under way is given up when the link is `Down` (its worker keeps the old connection to itself), so the keys are free | a new connection in the old one's place (the `Arc`, not the lock's inside); both sides list their folder again with the bar and the selection by name and **the top row** kept |
| Preview | what it shows stays; a card made of a lost link says so | a failed one is prepared again; a stream in `Failed` is asked once |
| An open viewer (text, hex, image, video, sound) | the screen stays; the reason on its row | its Source is asked to retry once (06 §5): the same file is `Live` with its cache, another is `Changed` as today; a video's reason goes when its frame comes |
| Git panel | rows stay | the soft refresh the focus gives (03 §5) |
| Tree | rows stay; its rows are not marked unreadable while the link is `Down` | a new session in its worker; the open folders and the unreadable rows are listed again; the bar and the top row stay. A size scan cut by the loss is not stored as whole |
| Page | the drawn page stays | loaded again when a request of it failed since, at its scroll place where the engine gives it; Cmd/Ctrl+R makes a new server at any time |
| A file operation, a Save, a git action | ends as today, its outcome said | **never repeated** |

While `Down` the status row says `<host>: no connection, trying again`, in the row's plain colour, no dialog; a key that needs the host says the same
line at once and waits for nothing. In `NeedsLogin` it says what `Unasked`'s row says today.

## 4. A lost link is told from an answer

Every read of `SftpRemote`, its ranged and tree halves and `sftp/ops.rs` puts `remote::LinkLost` into its error's chain when the request got no answer
(`!answered`: a closed channel, a time-out), as changes already tell theirs. The guesses of today (`stat /`, `lstat`) go where this says it. `Origin::fs`
connects again on `LinkLost` alone, not on a server's refusal.

## 5. What does not change

- No frame waits for the network or for a process.
- `--from-origin`: no Link; the session's end is final.
- Nothing asks on a terminal by itself; the owner's own ssh masters are never touched, only `<state>/cm-%C`.
- Windows of their own (`sopen host:file`) keep today's retry on the next key; they are not in this contract.

## 6. Work units

| Unit | Owns | Accept |
|---|---|---|
| NET-core | §2, §4, the lists, the preview, an open viewer, the git panel | the lists and a text viewer over a real `sshd` behind a proxy that goes silent, is cut, and comes back: no key pressed, the same bar, selection and top row; two browsers on one host start one master; a password host ends in `NeedsLogin` without a prompt; an idle hour asks the network nothing |
| NET-rest | the tree, the page, the video's and the sound's reasons | each over the same proxy |

**Tests.** The clock, the addresses and the socket's `stat` are given to the `Link` by a trait, so a wake and a change are said, not waited for;
a TCP proxy for `PrivateSshd` (`tests/cli.rs`) that can go silent, be cut and come back, on both systems. **Receipt**: the installed build on a
throwaway `sshd` behind that proxy, with screenshots before, during and after.

**Changed with it**: 06 §5 (`Failed`: "the next key … retries"), §7.2 and §9; 09 §7.2 (WV-F's reconnect); 03 §5 (one more refresh trigger); 02 §4.3 (the
keys a listing holds); 16 gets one line that a session's own browser has no Link.
