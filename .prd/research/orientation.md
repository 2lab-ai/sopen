---
title: Turning images and videos on Save — the standards and who reads them (research, 2026-12-01)
status: research note; input to VW-orient (owner: "화면 방향은 … 이미지에 간단히 저장하고 출력할때만 변경해서 보여주는 식 … 표준으로")
---

# Orientation: where it is stored, who applies it, how to write it losslessly

Tags: [M] measured (macOS 26.7.1; ffmpeg/ffprobe 9.1; image 0.25.10; ImageMagick 7.1.2-30; Chrome 158,
Chromium 151, Firefox 150 and WebKit 26.x Playwright builds; ImageIO/Quick Look via Swift). [S] pinned
source read, not run. [Spec] the standard's text. [U] not verified. The prototypes (image writers, an MP4/MOV
matrix patcher, a browser reader matrix) were throwaway scripts outside the repo.

## Bottom line
- The owner's model (store the turn as metadata, apply it at display) is the universal standard for
  **JPEG and TIFF** and for **MP4/MOV** (the `tkhd` matrix). PNG's eXIf is read by browsers, macOS and the
  image crate but not Qt/Gwenview; WebP's EXIF orientation is ignored by Chrome, Firefox and Qt; GIF/BMP
  have no field. Matroska/WebM `ProjectionPoseRoll` is applied by Chrome, mpv and ffmpeg, ignored by
  WebKit, Firefox and VLC, and read with the opposite sign by Media3.
- A turn combined with other edits: bake into the pixels and reset the tag (Exif 2.32 Annex E, darktable
  export, ffmpeg autorotate) — what sopen's Save does today.

## Findings that matter
1. **WebP orientation is effectively unsupported** [M]: Exif=6 written three ways — Chrome 158, Chromium
   151 and Firefox 150 ignored it every time; WebKit, ImageIO, ImageMagick and the image crate applied it
   (the crate only without the `Exif\0\0` prefix). Qt does not parse WebP Exif (`qwebphandler.cpp:149`,
   v6.12.1) [S]. sopen's WebP encoder is lossless-only (`image-0.25.10 codecs/webp/encoder.rs:12-14`).
2. **PNG eXIf works only before the first IDAT** [M] (after IDAT only ImageMagick reads it); Qt's PNG
   handler has no eXIf code (qtbase v6.12.1) and Gwenview applies orientation only via Qt's auto-transform
   (`loadingdocumentimpl.cpp:315-316`, v25.08.3) → a KDE desktop shows an eXIf-turned PNG unturned [S].
3. **Matroska roll**: ffmpeg 9.1 `-display_rotation 90 -c copy` writes `ProjectionPoseRoll = 90.0` to mkv
   and webm [M]; Chrome/Chromium apply it [M]; WebKit ignores it [M]; Firefox ignores it on VP8 [M]; mpv
   applies it (`demux_mkv.c:1791-1793`) [S]; VLC stores it as a 360° pose only [S]; Media3 maps it with
   the opposite sign [S]. RFC 9559: roll is counter-clockwise, −180..180.
4. **jpegtran is not a lossless substitute**: `-copy all -rotate 90` keeps Orientation=6 (shows turned
   twice) [M]; `-perfect` fails on a 74×42 image and `-trim` drops edge pixels [M].
5. **sopen's video probe mixes sign conventions** (`ffmpeg.rs:796-800`): ffprobe's display-matrix
   `rotation` is counter-clockwise [M]; the legacy `rotate` tag was clockwise and existed only up to
   FFmpeg 4.4 [S]; in 9.1 `-metadata:s:v:0 rotate=90` exits 0 and writes nothing to MP4 [M]. Harmless
   today (only `% 180` and the "(rotated N°)" text use it); wrong once R/L arithmetic uses it.

## Images — where and how (all [M] unless marked)
| Format | Field | Lossless write |
|---|---|---|
| JPEG | Exif APP1, IFD0 0x0112 SHORT count 1 [Spec Exif 2.32 p.34] | Patch the 2 bytes at entry+8 in the TIFF header's byte order. No Exif: insert after SOI or after JFIF APP0 `FF E1 00 22 45 78 69 66 00 00 4D 4D 00 2A 00 00 00 08 00 01 01 12 00 03 00 00 00 01 00 0V 00 00 00 00 00 00`. Exif without the tag: append a copy of IFD0 with the entry (tags ascending) at the end of the TIFF block on an even offset, repoint the header, fix the APP1 length (≤ 65535); MakerNote and Exif-IFD offsets stay valid. |
| TIFF | tag 274 in IFD0 [Spec TIFF 6.0 pp.36-37] | Patch in place (II and MM); absent → append a new IFD0 and repoint. |
| PNG | `eXIf` before IDAT [Spec PNG 3rd ed. Table 7] | Insert/replace before the first IDAT, CRC over type+data, never a second chunk (png crate rejects duplicates). |
| WebP | VP8X flag E + `EXIF` chunk (bare TIFF block, no prefix) | Wrap simple files in VP8X, chunk after the image data, fix the RIFF size. |
| GIF, BMP | none | Turn the pixels (exact; gif crate keeps an exact ≤ 256-colour palette [S]). |
| HEIC/AVIF | `irot`/`imir` | out of scope (not in sopen's image features). |

Readers (Exif=6, 64×32): JPEG and TIFF applied by the image crate, ImageMagick, ImageIO/Quick Look,
Chrome, Firefox, WebKit, and Qt (`qjpeghandler.cpp`, `qtiffhandler.cpp`) [S]; PNG-before-IDAT by all but
Qt; WebP by the crate, ImageMagick, ImageIO and WebKit only. Exif beats XMP everywhere; IFD0 beats IFD1.
`image-orientation: from-image` shipped in Chrome 81, Firefox 26, Safari 13.1 (MDN BCD).
image crate 0.25.10: `orientation()` from Exif for JPEG/WebP/PNG, tag 274 for TIFF, always none for
GIF/BMP; `Orientation::remove_from_exif_chunk` patches IFD0 in place but there is no public setter (sopen
needs ~30 lines of its own). R/L on the 8 Exif values, machine-checked (16/16) [M]:
R: 1→6, 6→3, 3→8, 8→1, 2→7, 7→4, 4→5, 5→2. L: 1→8, 8→3, 3→6, 6→1, 2→5, 5→4, 4→7, 7→2.

## Video
- `-display_rotation` is counter-clockwise [Spec man page; M], absolute (overrides the input's), −90 ≡
  270 (byte-identical), first in n6.0 [S]; Matroska roll written from n6.1, read from n5.1 [S].
  Matrices: 90 → a=0 b=−1 c=1 d=0; −90 → a=0 b=1 c=−1 d=0; 180 → a=−1 d=−1 [M].
- Re-encode path: frames come out turned, no matrix in the output; an input `-display_rotation` is
  applied before `-vf crop` (crop measured in the turned frame) [M].
- MP4/MOV `tkhd` applied by AVFoundation/QuickTime, Quick Look, Chrome, Firefox, WebKit [M], mpv, VLC,
  Media3 [S].
- Turn-only Save on MP4, two methods [M]: **in-place matrix patch** (5 bytes differ; streams, titles,
  chapters identical; only when the existing matrix is a pure turn; match the trak by `track_ID`; tkhd v1,
  fragmented and 64-bit-box files not run) vs **`-display_rotation:v:N <ccw> -i in -map 0 -c copy`** (drops
  an audio track's `name=Commentary` and duplicates the chapter text track on a test file).

## Not run
Windows, Google Photos, Lightroom, macOS Preview/Photos rotate-and-save, GNOME viewers, Slack/GitHub
previews; release (non-Playwright) Firefox/WebKit, iOS/Android devices; Gwenview itself (Qt conclusions
from source); tkhd v1/fragmented files; MPF/Ultra HDR JPEG inserts; codec SEI orientation with a
container matrix. Exif 2.32 (DC-X008-2019) cited; DC-008-2023 not downloaded.
