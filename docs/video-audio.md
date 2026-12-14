# Video and audio

```sh
sopen myserver:/tmp/talk.mp4       # video → play, cut / copy / paste, crop → save back or a new file
sopen myserver:/tmp/a.mp3          # audio → play, cut / copy / paste, mono → stereo → save back or a new file
```

Video plays in the window with sound; audio shows its waveform, a stereo file in two lanes (L and
R). Both are edited on the timeline: cut, copy and paste stretches of it, as the image window
edits a rectangle. Editing only changes the list of pieces, so playback and the paused frame show
the edit at once; ffmpeg renders it only when you Save (over the original, after keeping it — see
below) or Export (a new file next to it). A remote file plays without being downloaded: ffmpeg
reads it through sopen, which fetches only what it asks for, and the waveform of a long sound fills
in as it is read. If no audio device can be opened the video plays silently and says so.

| Key | |
|---|---|
| click on the timeline | move the playhead (and drop the selection) |
| drag on the timeline | select a stretch (the playhead follows, so you see the frame there) |
| `I` / `O` | the selection starts / ends at the playhead (to the end / from the start without one) |
| `←` / `→` | move the playhead 1 s (`⇧` 5 s; `⌥`/Alt one frame on video, 10 ms on audio) |
| `Space` | play / pause the edited timeline |
| `⇧L` | loop on / off — a video loops by default; off, playback stops at the last frame. Played from inside the selection (`I` / `O`), the selection loops instead; played from outside it, the whole file plays as before |
| `<` / `>` | the previous / next video or sound of the folder, in the list's order and around the ends (images and other files are skipped); the speed, the mute and a video's full screen carry over; unsaved edits ask first. The keys are the characters typed |
| `Home` / `End` | the first / the last frame (`End` stops playback there) |
| `PgUp` / `PgDn` | the previous / next chapter, named on the status row (`chapter 3/12 — Title`): the file's chapters where they are on the edited timeline — one in a removed stretch is skipped. More than 5 s into a chapter, `PgUp` goes back to its start. A file with no chapters: 60 s back / on (on past the end: the last frame, as `End`) |
| `↑` / `↓` | volume up / down by 5 % (0–100 %), heard at once and kept for the other files you open until sopen ends; the status row says it (`volume 80 %`) |
| `⇧M` | mute on / off (`M` alone is Mono → Stereo) |
| `[` `]` · `{` `}` · `\` | speed ×0.9 / ×1.1 · ×0.5 / ×2 · back to 1× (`₩` too, on a Korean layout), 0.25×–4×; the sound keeps its pitch, and picture and sound stay together. The keys are the characters typed, wherever the layout puts them. Speed, volume and mute only change what plays: Save and Export write the same file as without them |
| `#` | the next audio track, in the file's order and around the end; the status row names it (`audio 2/3 — kor`: its language, else its title) and keeps `audio 2/3` while it is not the first one. A file starts on the track it marks as the default (else its first), and a sound's waveform shows that one. Playing, the sound switches from the playhead; paused, the next `Space` plays the track chosen; the next file (`<` / `>`) starts on its own default. The key is the character typed. Like the speed it only changes what plays: Save and Export keep every track |
| `R` / `L` | video: turn the picture 90° clockwise / counter-clockwise — an edit (undo, the unsaved mark); the status row says the turn (`· 90°`). Save writes a turn alone without re-encoding: an MP4's, MOV's or M4V's display matrix (36 bytes of the file, every player turns by it), an MKV's or WebM's roll (a stream copy; VLC, Firefox and Safari ignore it, Export bakes it); a format with no field for a turn (AVI, MPEG-TS) is re-encoded turned, and says so. With other edits the turn is rendered into the picture |
| `F` | video: full screen — the transport shows when the mouse moves; `F` or `Esc` leaves it |
| `N` / `⇧N` | the window — a video's full screen, when it is full screen — to the next / previous display, centred there (shrunk to fit if it is larger); the status row names it for 3 s (`display 2/3 — <name> 3840×2160 ×1.5`). One display: `one display`; on Wayland the desktop moves a window that is not full screen (KDE: Meta+Shift+→); not in a terminal |
| `⇧F` | video: full screen over every display — each display shows its slice of the picture as it plays, the status row on the window's display; `⇧F` or `Esc` (on any display) back to full screen on the window's display, `F` out of both. One display: `one display`; not in a terminal. Not yet seen on two real displays: its slices are tested against made-up display lists |
| `0` · `A` · `+` / `-` · wheel · right-drag | video: fill ↔ the whole frame, 100 %, zoom, move — as in the image window; a rectangle lands on the source's pixels at any zoom |
| `⌘C` (Ctrl+C on Linux) | copy the selection (to this window only, not the system clipboard) |
| `⌘X` | cut: the selection goes, the gap closes, and it can be pasted |
| `Delete` / `Backspace` | remove the selection without keeping it |
| `⌘V` | paste what was copied or cut at the playhead, or over the selection |
| `M` | audio, mono file: Mono → Stereo — left and right are both the one channel (`M` again: mono); `M` alone, not `⇧M` (the mute) |
| `Esc` | leave the span (`⇧F`), then full screen, then clear the crop rectangle, then the selection; then, in a window of its own (`sopen <video or sound>`), the window becomes the file browser on the file's folder, the bar on the file (unsaved edits ask first; playing stops) |
| `⌘Z` / `⇧⌘Z` | undo / redo |
| `⌘S` or `F5` | Save: the edit is rendered (video: H.264 + AAC; audio: its own codec) and written over the original in the same format — refused, nothing rendered, if the file changed since it was opened. The original is kept first: a local file as a local backup (path printed); a remote one on its own server, as a hidden hard link beside it (`.<name>.sopen-backup-<time>`, named in the result — not a copy: a program that still has the original open can change it; delete it when you no longer need it). Then the window plays the saved file. `Esc` stops a Save before the original is replaced |
| `⌥⌘S` or `F7` | Save As: render the edit into a new file on this machine (never over an existing one) |
| `E` | Export In–Out of the timeline (all of it without a selection) and the crop as `<stem>.cut-<in>-<out>.<ext>` next to the original, and show its remote path; **Cancel** (or `Esc`) stops it and publishes nothing |

A video or a sound opened again starts where you left it — more than 5 s in and more than 5 s
before its end — paused there, the status row saying `resumed at 12:34 · Home: from the start`;
`Home` goes back to the start. The place is kept in sopen's state folder (`SOPEN_STATE_DIR`, else
`~/.local/state/sopen`) for that file as it is (its size and time: a file changed since starts from
the start), for 90 days. Not while the window asks about unsaved edits an earlier session left (it
asks first), nor for a file shown at a git revision.

Drop a file on the window (macOS, X11; not on Wayland, where the desktop sends no dropped file): the
file browser opens it as Enter would, and a folder in its list (a browser of this machine's
folders); a video or sound window plays the dropped video or sound in place of its own (unsaved
edits ask first), and says `not a video or sound: open it from the browser` for anything else.

A video's view in a terminal (`sopen --tui`) takes the playing keys too — `Home` / `End`, `PgUp` /
`PgDn`, the volume, the mute, the speed, `#` and `<` / `>`; its status row keeps showing the track,
the speed and the sound while they are not the file's own (`audio 2/3`, `speed 1.5×`, `volume 80 %`,
`muted`). On a remote screen nothing plays: the volume, the mute, the speed and `#` say `F12 plays it
in the window` and change nothing, while `Home` / `End`, `PgUp` / `PgDn` and a resumed place move the
paused frame there, and `<` / `>` show the next file paused (at its start, or where you left it).

On video, drag a rectangle on the picture to crop what Export writes (Save writes the edit only,
never a crop over the original). Cuts land on frame times, so
the sound never drifts from the picture. Save and Export keep the picture and every audio track;
what they cannot keep (subtitles, data streams, cover art, chapters, alpha, more than 8 bits where
this ffmpeg's libx264 has no 10-bit) is named in the window before you save or export and again in
the result line. Closing with unsaved edits asks first. A save or export whose ffmpeg makes no
progress for two minutes is stopped with an error; if sopen itself is killed during one, its ffmpeg
stops with it and the half-made file is removed the next time a media window or `sopen cut` starts.
