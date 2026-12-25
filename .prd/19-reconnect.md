# 19 — A lost connection comes back by itself (M40-net)

Status: built — §2, §4 and the lists, the preview, an open viewer and the git panel of §3 on 2026-12-24, the tree and the page on 2026-12-25 (settled 2026-12-23, after two reviews and a run of its premises on a private sshd). Owner, message 40 item 1 (`xtools/ssot.md`): xtools opened on a remote folder should make its connection
again by itself when the network changes; today it stays disconnected until it is opened again.

**Done when**: xtools is open on `host:/dir`; the network changes, or the machine sleeps and wakes, or the link is gone for a minute and
back. Without a key pressed the lists, the preview, an open viewer, the git panel, the tree and a page on that host work again at the
place they were, and what was on the screen stayed there meanwhile, with one line saying that there is no connection.

## 1. Today (read at `b6c199f`)

- Everything on a host goes over sopen's one ssh master (`<state>/cm-%C`, ControlPersist 60 s, keepalive 3 × 10 s: it ends 31–40 s after the link went silent). `ssh -O check` asks the
  local process alone, so a master whose link is dead is used again until its keepalive ends it.
- A listing, a preview's preparation, a Save's first look and git's reads connect once more when they fail. A stream does when it is read
  again. The tree, a page view and a running file operation never do. An idle list notices nothing.
- A read's error loses whether the server answered or the link is gone (`remote::sftp::answered` is asked for changes alone).

## 2. The link

One **`Link`** a remote browser (one host each), a thread of its own that lives as long as the browser: never one for a local browser,
nor for `--from-origin`, where the session's end is final (16 §6). It is `Up`, `Down` (since when) or `NeedsLogin`.

**It looks again** when, and only when:

1. the master's control socket is gone, or is another one than the lists' session was made over (a `stat` of the path every 2 s: device,
   inode and ctime; another run's new master leaves the path empty for 0.14 s at most). The lists' session keeps a living master there, and the
   master asks the host itself: 31–40 s after a link went silent it ends, and its socket goes. A shorter silence needs nothing, TCP
   carries on (25 s measured);
2. this machine's addresses changed (`getifaddrs`, every 2 s: the set of up, non-loopback addresses; link-local ones left out);
3. the wall clock ran ahead of the monotonic one by over 10 s between two looks: the machine slept (`Instant` stops in sleep on both systems);
4. somebody on this host reports a request that ended without the server's answer (§4), or git a lost or timed-out read.

While none of these happens no process and no session is started; the master's own keepalive alone passes (80 bytes every 10 s, as today).

**The look** is a new SFTP session over the master that is there, 5 s at most (30 s, as any session has, over a master not looked through before: the host answered to start it, and on a slow host two browsers would take each other's new masters for dead), its client killed at that (`ensure_master` is not in its way; with no
socket there is nothing to look through). It works: `Up`, and when it went over another master than the lists', or theirs was reported lost,
that session becomes the lists' (§3) and the generation goes up. A server that refuses one session more (`MaxSessions`) answered: nothing changes. It does not work: `Down`, and at once:

- **A new master**, and never two. The check, the stop and the start are one step under a lock file beside the socket (`flock`), and every start on
  that path takes it: `ensure_master`'s for the lists, the previews, the tree, the operations and git too. (Without it, as today, two starts at
  once both succeed, and the one that lost the path stays as a process with a connection of its own that nothing ends: 79 of 88 pairs.)
  - The master there is still the one that was looked through (`-O check` names its pid): `ssh -O stop`, which lets go of the path and leaves its
    sessions alone, another run's too (measured: a running command finished and an open session answered, on a silent link as well). Never
    `-O exit`. Another one has taken its place meanwhile: that one is looked through instead.
  - Then the start that never asks (`start_unasked`: BatchMode, no askpass), whoever started the browser.
  - Each process has a time limit and is killed, with its group, at it: `ssh -G` and `-O` 5 s, a start 35 s (`ConnectTimeout=15` covers the way to the
    banner; silence after it took 30 s). One over its limit is a failed try.
- **Tries**, each wait counted from the end of the one before: at once, then after 1, 2, 4, 8 and every 15 s; after five minutes every 60 s; after an hour none by itself. An address change, a
  wake, the window coming to the front or a key that needs the host: at once, the count from the start.
- **ssh refused for want of an answer** (a password, a passphrase, an unknown host key) or a **changed host key**: `NeedsLogin`, ssh's own words on
  the status row, no more tries by itself but on 2 and 3. A failed start always exits 255, so its words decide; and with ControlPersist a jump host's
  words never arrive (`Connection closed by UNKNOWN port 65535` for a password, an unknown key and a closed port alike). When a start says only
  that, one more run that never asks, `-S none` without ControlPersist and under the same limit, tells why. (`would_have_asked` in
  `sftp/master.rs` believes the opposite today, and its stand-in test prints a line that ssh does not give there: both change.) The Link itself never asks,
  whoever started it. Only a key that lists, pressed by the person in front of it, may: the way it goes today (`start_asking`, and not once a TUI has
  held the terminal).

`Up` after `Down`, or over another master, raises the link's **generation**, and asks the window for a pass. A hidden window catches up in its next pass.

## 3. What comes back, by itself

| Who | While down | Once up |
|---|---|---|
| Lists | rows, bar, selection stay. A listing under way is given up when the link is `Down`: the panel drops its receiver, so a late answer is never read, and the keys are free at once; the worker ends by its own request's limit, holding the old connection and its lock, which nobody else waits for any more | a new connection in the old one's place (the `Arc`, not the lock's inside); both sides list their folder again with the bar and the selection by name and **the top row** kept; a name that is gone leaves the bar at its row's number. A folder that gives no answer over that session either (a mount of the host's that hangs) says so and is left: no session after another |
| Preview | what it shows stays; a card made of a lost link says so, and so does the side for a file the bar comes to: nothing is prepared | on a new session, whatever the old one still waits for: a failed one, and one that ran out of its time, is prepared again; a stream in `Failed` is asked once |
| An open viewer (text, hex, image, video, sound) | the screen stays; the reason on its row | its Source is asked to retry once (06 §5): the same file is `Live` with its cache, another is `Changed` as today; one that seems live is given up when it gets no answer for 5 s. A video's reason goes when its frame comes; its playback, a sound's too, and a waveform go on from where the loss stopped them, unless the playhead was moved since; the check of the file for a Save (07 §4.5) that it cut off is made again |
| Git panel | rows stay | the soft refresh the focus gives (03 §5) |
| Tree | rows stay; its rows are not marked unreadable while the link is `Down`: its worker keeps what got no answer and says nothing of it. A key that needs the host is not done (F10 opens none); one whose connection was still being made waits | a new session in its worker, and what was kept asked over it: a size scan goes on where it was cut, its clock without the time away — silent or not: its time over in a silence, it waits for the link's look — and is whole only when it is. The open folders, the unreadable rows and those listed only in part are listed again, whole where they were; the bar and the top row stay, by name. A tree still connecting connects again. Where the server has no room for the new session (`MaxSessions`) the old one goes on |
| Page | the drawn page stays; Cmd/Ctrl+R waits for the host | loaded again, once, when a request of it failed since, at its scroll place where the engine gives it (WebKit's reload does; what was typed into it goes, as with any reload); one that had all it asked for is not, and connects at its next request. A request that still waits for the old session has 5 s to be answered. Cmd/Ctrl+R makes a new server at any time |
| A file operation, a Save, a git action | ends as today, its outcome said | **never repeated** |

A viewer's stream that lost its own session, the link up, is mended by trigger 4: the look finds the host, and the stream connects once
(06 §5). So do the tree and a page, once between two losses of the link: a folder on a mount that hangs would take one session after another. After that
only a key (→, Space or Cmd/Ctrl+R in the tree, Cmd/Ctrl+R on a page) connects. While `Down` or in `NeedsLogin` no stream, preview or git read connects: only the link does. While `Down` a key in a viewer, or Cmd/Ctrl+R in the
git panel, has it try at once; in `NeedsLogin` neither does anything, since only a key that lists may ask (§2), and both go on over the login that brings.

While `Down` the status row says `<host>: no connection, trying again` — once the hour is over `<host>: no connection; the next key that needs it tries again` —
in the row's plain colour, no dialog; a key that needs the host says the same line at once and waits for nothing. In `NeedsLogin` it says what `Unasked`'s row says today.

## 4. A lost link is told from an answer

Every read of `SftpRemote`, its ranged and tree halves and `sftp/ops.rs` puts `remote::LinkLost` into its error's chain when the request got no answer
(`!answered`: a closed channel, a time-out), as changes already tell theirs. The guesses of today (`stat /`, `lstat`) go where this says it. `Origin::fs`
connects again on `LinkLost` alone (or where it has no session yet, `remote::NotConnected`), not on a server's refusal. The tree's errors are words, without a chain:
its worker reports the loss to the link where it makes them, and notes it with the request, so that one whose folder's links or mount table lost their
answer is no answer either. The page server notes it with the connection it asked (`stream::page::Pulse`): what an old one says late is its own. A connection that cannot be made is a `LinkLost` as well, but not one whose session the
server refused (`MaxSessions`): it answered.

## 5. What does not change

- No frame waits for the network or for a process.
- `--from-origin`: no Link; the session's end is final.
- Nothing asks on a terminal by itself; the owner's own ssh masters are never touched, only `<state>/cm-%C`.
- Windows of their own (`sopen host:file`) keep today's retry on the next key; they are not in this contract.

## 6. Work units

| Unit | Owns | Accept |
|---|---|---|
| NET-core, NET-view (built) | §2, §4, the lists; the preview, an open viewer with the video's and the sound's reasons, the git panel | the lists and a text viewer over a real `sshd` behind a proxy that goes silent, is cut, and comes back: no key pressed, the same bar, selection and top row; two browsers on one path start one master and leave no process without a socket, and the one whose master was replaced lists again; a password host, and one behind a jump host that wants a password, end in `NeedsLogin` without a prompt; an idle hour starts no process and no session, counted; every process over its limit is gone |
| NET-tree (built) | the tree, the page | the tree over the same proxy; the page, which no terminal draws, over sessions the test loses, on WebKit itself where the machine has it (macOS) |

**Tests.** The clock, the addresses and the socket's `stat` are given to the `Link` by a trait, so a wake and a change are said, not waited for (`Instant` is `CLOCK_UPTIME_RAW` on macOS and `CLOCK_MONOTONIC` on Linux, which stand still in sleep; std does not promise it, a comment names them);
a TCP proxy for `PrivateSshd` (`tests/cli.rs`) that can go silent, be cut and come back, on both systems. **Receipt**: the installed build on a
throwaway `sshd` behind that proxy, with screenshots before, during and after.

**Changed with it**: 06 §5 (`Failed`: "the next key … retries"), §7.2 and §9; 09 §3.1 (Channels) and its Tensions (WV-F's reconnect); 05 §6.2–§6.4; 03 §5 (one more refresh trigger); 02 §4.3 (the
keys a listing holds); 16 gets one line that a session's own browser has no Link.
