---
title: sopen as a full video player — fullscreen, monitors, feature inventory, engine (research, 2026-12-01)
status: research note; input to the player spec (owner messages of 2026-12-01: f fullscreen, fit, zoom/pan, monitors, "만능 영상 플레이어")
---

# Player research — key findings 

## Facts about sopen today
- Renderer is wgpu-first (`renderers(Auto) = [Wgpu, Glow]`, `gui/mod.rs:1971-1978`; AGENTS.md:237).
- **AGENTS.md:124-126: "ffmpeg/ffprobe are external programs … Do not link libav*. The one linked engine is
  sherpa-onnx"** — the rule that decides the engine question (introduced in spec v1 `1d9c744`, 2026-11-11;
  owner text: msg 3 "ffmpeg로 하면 되잖아"; no written reason — licence (MIT binary vs GPL ffmpeg), ABI skew
  and a minimal linked set are the likely ones [추정]).
- Fit is already contain in both windows (`select::fit` `select.rs:41-44`; image `fit_scale` `image.rs:3872`).
  Video has no zoom/pan (`media.rs:4676`) and is **decoded at ≤ 1280 wide** (`playback.rs:32, 43-47`) — a
  4K fullscreen would show a 1280 upscale.
- `F` is the image window's fit key (`image.rs:3351-3353`); egui's `consume_key(NONE, k)` also matches
  Shift/Alt (`plain_key`, `gui/mod.rs:2735-2737`), so Shift variants must be consumed first.
- In the browser's viewer, Esc becomes Leave before the view sees it (`view_keys.rs:328`): fullscreen needs a
  view state that keeps Esc.

## Fullscreen and monitors
- Players: mpv `f` (fullscreen), Esc leaves; `--fs-screen=N|all` (`all` spans on X11 only via
  `_NET_WM_FULLSCREEN_MONITORS`; macOS "behaves like current"; Wayland: no span, `set_fullscreen(output)`
  chooses one output; runtime `set screen` doesn't move windows on X11/Wayland in 0.42). IINA: no monitor key.
  VLC: fullscreen screen number option; `wall` splitter = N windows. MPC-HC/BE: fullscreen monitor setting.
  PotPlayer: Ctrl+Shift+Enter "fullscreen on another display" [unverified]. QuickTime ⌘1/⌘3/⌘4.
- eframe 0.37 `Frame::winit_window()` reaches winit's `available_monitors()`, `current_monitor()`,
  `MonitorHandle` (name/size/position/scale); egui 0.37 `ViewportCommand::SetMonitor(idx)` /
  `with_monitor(idx)` (winit order, not left-to-right) — use winit handles directly.
- macOS: native fullscreen can't hop monitors (exit, move, enter); **simple fullscreen**
  (`set_simple_fullscreen`) is synchronous and allows hops; one window cannot span displays (each display
  is a screen); Spaces setting readable via `NSScreen::screensHaveSeparateSpaces`. Wayland: no client
  placement; `set_fullscreen(output)` picks the output; windowed moves only by the compositor (KWin
  Meta+Shift+→). X11: `Borderless(Some(m))` moves then fullscreens.
- Recommended: `F` fullscreen on the current display (macOS simple fullscreen); `N` / `Shift+N` next /
  previous display (windowed or fullscreen; Wayland windowed: a status line saying the desktop moves
  windows); `Shift+F` span = one borderless-fullscreen viewport per display, each drawing its slice of the
  picture fitted to the bounding box (works under Spaces and Wayland; not run). Displays listed by logical
  origin and named on the status row (`display 2/3 — DELL U2723QE 3840×2160 ×1.5`). Decode at min(source,
  shown physical size) instead of 1280.

## Player features (mpv 0.42.0 defaults, `etc/input.conf` at v0.42.0)
Seek ↑↓ ±60 s, Shift+PgUp/PgDn ±600 s, Home, chapters PgUp/PgDn; frame step `.` `,`; speed `[` `]` `{` `}`
(reset Shift+BS — BS is sopen's remove); A-B loop and loop file; folder playlist `>` `<`; resume position;
volume `9` `0`, mute Shift+M (M is sopen's mono→stereo), boost to 130 %; audio/sub/video tracks `#` `j`
`_`; external srt/vtt (Rust parser, egui text) — **ASS needs libass (Homebrew ffmpeg 9.1 has no
`subtitles`/`ass`)**; aspect Shift+A; fill toggle; deinterlace (`bwdif` present); **HDR tone mapping needs
`zscale`/`libplacebo` (absent)**; hardware decode (VideoToolbox through pipes measured slower; zero-copy
needs mpv); screenshot `s`/Shift+S; stats Shift+I; always on top `T`; drag-and-drop. sopen's edit keys win
collisions (Space, I/O, E, M, Del/BS, ←/→ ±1 s and Shift ±5 s today, C/P/A, F-keys, Cmd/Ctrl+digits).

## Engine options
| | E1 ffmpeg CLI pipes (today) | E2 mpv as an external program (own window, JSON IPC) | E3 libmpv in a helper process | E4 libmpv in-process (OpenGL render API into glow media windows, runtime-loaded) | E5 ffmpeg libs in-process |
|---|---|---|---|---|---|
| Gives | all of fullscreen/monitors/zoom; cheap player features; not ASS/HDR/zero-copy hwdec/fast back-step | everything, but in mpv's window (not sopen's chrome/crop UI); mpv needed on the opening host | everything in sopen's window but software-render speed on macOS without IOSurface work | everything in sopen's window, GPU quality | decode only; the player is sopen's to write |
| AGENTS.md:124-126 | complies | complies | literal ok, libav runs in sopen's helper | **needs the owner to amend it** | violates |
| Licence | separate program | separate program | unclear | mpv GPLv2+ by default (Homebrew build GPL; its ffmpeg GPL-3.0+); sopen is MIT shipping binaries — "the terms of the GPL apply to the entire combination" (FSF) when linking | GPL ffmpeg linked |
Measured (an Apple-silicon Mac, ffmpeg 9.1): seek to one 1080p frame → 1280×720 RGBA pipe incl. process start 98–298 ms;
4K decode to RGBA ~5× realtime software; VideoToolbox through the pipe slower; 4K RGBA = 1 GB/s at 30 fps.

Recommendation (researcher's): Stage 1 now on E1 (display model, F/N/Shift+F, video View/navigate, decode
size, cheap features); a `Player` trait; then E4 (runtime libmpv, glow media windows, pipes as fallback,
edits stay on ffmpeg CLI) **after the owner decides AGENTS.md:124-126 and the licence**; E2 if the rule stays.
