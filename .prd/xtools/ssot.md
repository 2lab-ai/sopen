# xtools — fixed target (TUI and GUI, editor, view modes, web pages)

Status: in-progress (opened 2026-11-24)

This file fixes the target of the xtools workstream, which covers owner messages 18, 20–23 and 29.
It is not reinterpreted during the loop; a change of scope comes only from a new owner message,
quoted here verbatim. (Message 19, the F-keys, belongs to the browser workstream: `../browser/ssot.md`.)

## Owner messages (verbatim)

Message 18 (2026-11-24):

> 1. sopen 주소를 치면 터널만 하는게 아니라 타겟에서 sopen으로 프리뷰 보여줘 안에 크롬이든 뭐든 브라우저 내장해서 보여줘
> 2. 그리고 sopen xtools에서 .html이든 htm이든 xml이든 이면 해당 파일을 소스가 아니라 웹페이지 형태로 보여줘야함
> 이거는 좀 리서치하고 크롬을 빌드해서 넣는게 아니고 그냥 os별 디폴트 내장 브라우저 뭔가 쓸수 있을것 같은데 그걸로 보여줄수 있도록해줘

Message 20 (2026-11-24; its first line quotes a progress note sopen's driver had sent):

> >  sopen <URL>, and show .html/.htm/.xml files rendered as pages in the browser
>
> 프리뷰가 아니라 엔터 눌렀을때 표시되는 곳에서는 현재 파일을 어떤식으로 보여줄지 정할 수 있도록해줘
>
> 디폴트로 뷰어 모드인거고
>
> 이미지면 디폴트로 이미지로 보여주는데 모드를 헥스 모드 선택할수 있게 해줘. (모든 파일은 헥스 모드로 선택할 수 있음.)
> html이나 json등은 그냥 raw text 모드랑 hex mode모두 선택할수 있어야함.
> (이 뷰어상태에서 디폴트로 1이 디폴트 뷰, 2가 hex 뷰, 3이 기타 뷰로해줘. 그리고 텍스트 모드일경우에는 ascii, utf8, utf16, ucs2, ucs4 등 인코딩을 고를수 있어야함.)

Message 21 (2026-11-24):

> 그리고 에디터도 디폴트로 로컬 에디터에 git graph쓸수 있도록 해줘 이거 좀 생각해서 지금 이 90년대 취향으로 pctools/터보 c 에디터 감성으로 간단한 텍스트 에디터 + git graph로 깃작업할수 있는 에디터로 만들어줘. 신택스 하일라이트랑 디렉토리 뷰어가 있어야함. 아니 프리뷰를 보다가 f4를 누르면 디렉토리 패널 자체를 왼쪽으로 밀고 프리뷰 패널이 그대로 에디터가 되도록해주곻 왼쪽 디렉토리 뷰에 탭을 추가해서 디렉토리/git뷰를 전환할 수 있도록해줘. 이거 좀 생각해서 리서치하고 구현해줘

Message 22 (2026-11-24):

> 그리고 전체 프로젝트는 디폴트는 sopen이고 sopen은 cli고 디폴트 다기능 툴 이름을 xtools로 이름 지어줘 이 컨셉으로 간다

Message 23 (2026-11-24):

> 그리고 이 xtools는 터미널 tui가 디폴트고 (이미지나 영상 빼고 다 실제 tui랑 1:1 매칭되고 잇는 ui임
> 그 tui상태에서 버튼 누르면 tui가 그대로 gui로 변하게 해줘 gui에서는 이미지나 영상등을 출력해줄수 있고 그 이미지 출력할수 있는 터미널 모드도 있지 않나? 거기서는 네이티브 터미널에서 그대로 이미지와 영상 출력할 수 있게 해주고 이것도 리서치해서 어떻게 하는게 가장 좋을지 고민하고 작업 해줘

Message 25 (2026-11-27; it belongs to the CLI, 01 A18 — recorded here because it came in this drive):

> 그리고 llmux 처럼 sopen channel stable|preview 고를수 있고 sopen update 할수 있도록해줘

Message 26 (2026-11-27):

> sopen 으로 url 넣으면 디폴트로 target의 xtools에서 브라우징해줘 지금은 아무것도 안되고 있음

Message 29 (2026-12-01):

> 1./ 그리고 에디터 중요한 것: undo랑 redo가 완벽하게 항상 모두 기록해서 10시간 테긋트 작업을 했어도 ctlr+z로 처음으로 돌아오고 다시 redo로 10시간 작업 끝까지 돌아갈수 있어야하고 중간에 undo하다가 분기점에서 직접 에디팅을 해도 이거 트리 구조로 작업 했던 모든 leaf 노드로 돌아갈수 있어야함 ctrl+z로 undo를 하다가 분기점에 도달하면 유저에게 물어줘 루트 노드가 출발점이고 처음 작업을 진행한 곳이 첫번째 leaf 노드고 거기서 undo를 해서 중간까지 왔다가 작업을 하면 새로운 leaf 노드가 생기는거고 이걸 완벽하게 트리구조로 어떻게든 보여주고 이런 트리를 완벽하게 서로 트래벌할 수 있게 해줘
>
> 이거 충분히 리서치하고 작업해줘 아마 비슷한 작업을 한 사람이 있을꺼야 에디터면 이 기능은 필수라고 생각함
>
>
> 2. 그리고 텍스트 뷰어랑 에디터랑 지금 구분이 안감. 뭔가 ui적으로 뷰어와 에디터를 구분해줘야함
>
> 3. 그리고 git을 추가 해달란건 vscode에서 git 폴더에서 변경점과 staged로 옮기고 해당 staged된 내역만 커밋할수 있고 이런 작업을 할수 있는 그거 리서치해서 추가해줘
> vscode에서 할수 있는 모든 기능이 다 들어가야함 /zworkflow:using-dotprd
>
> 4. git graph에서 있으면 좋은데 없는 기능 추가해줘.
> 4.1 drop (commit) - 커밋 히스토리 중간에 있는 커밋 drop, edit (commit) 중간에 있는 커밋에서 편집하면 해당 시점의 diff가 적용된 파일을 불러와서 원하는대로 편집하고 저장하면 해당 커밋에 추가 됨. -> 이러면 아마 이후 커밋 떄문에 충돌날수 있는데 이건 알아서 처리하도록해줘. 어케 하지? 이거 아마 ai model로 충돌 처리 해야하려나? 이거 기계적으로 처리할수 있는지 리서치하고 없으면 prd까지만 만들어줘.
>
> 4.2 커밋 드랍하고 해당 드랍한 변겨점을 live changes로 갖구오는거 원하는대로 편집하거나 아니면 커밋하지 않고 버릴수도 있는걸 유저가 선택할수 있도록해줘. 이 기능 아주 필요함. 이때 해당 커밋에서 변경된 파일 리스트에서 고를수 있어야함. 모두 고르거나 일부만 고르거나 일부만 고르면 해당 커밋은 남는거고
>
> 이부분 충분히 리서치해서 기계적으로 처리할수 있으면 처리해주고 기계적으로 처리할 수 없으면 llmux를 연결하고 llmux를 통해서 모델에게 지시하고 충돌처리할 수 있도록 해줘 (리서치 필요 Ui를 어떻게 할지) 나는 sopen에 llmux 연결해서 충돌 처리 하게 할수 있으면 그렇게 구현해줘

Message 30 (2026-12-01; message 23's pictures, not yet on the installed build):

> 그리고 지금 kitty 터미널에서 왜 이미지 표시안됨? tui 모드에서 그래픽 모드 지원해달라고 했잖아 kitty 에서 kitten icat으로 이미지 표시되는데 왜 sopen tui에서 이미지 표시 못하고 있음?

Message 33 (2026-12-01; messages 31 and 32 are the v0.1.0 release and the origin workstream's):

> 아 그리고 이미지랑 영상은 f로 풀스크린 모드로 보게 해줘 이게 빠졌네 그리고 fit를 height나 wide로 가장 많이 나오는걸로 디폴트로 해주고 마음대로 확대 축소 이동할수 있게 해줘 (영상도 특히)

Message 34 (2026-12-01, sent with message 33's text again):

> 그리고 모니터가 여러곳일경우 모니터를 모두 사용해서 출력하거나 특정 모니터로도 쉽게 이동하게 해줘 f 상태에서도 이거 충분히 리서치해줘 만능 영상 플레이어가 되기도 해야지

Message 35 (2026-12-01):

> f -> 디폴트는 원본 이미지를 최대한 비율유지하고 최대로 보여주게 해줘.
> - 이상태에서 r이나 l을 누르면 화면이 좌로 우로 90도 회전
> - 0을 누르면 이 상태에서 화면을 최대한 채우는 모드로 플립. (화면에 검은 화면이 없도록 작은쪽을 최대로 큰쪽은 위아래나 좌우 좀 짤려도
> - 이상태에서 마우스 드래그, 스크롤로 확대 축소 다 가능해서
> - 그리고 영상은 디폴트로 루프 모드뭐 루프 모드 온오프 키도 넣어줘

Message 36 (2026-12-01):

> 회전은 뷰어 모드일때는 항상 가능

Message 37 (2026-12-01):

> 화면 돌리고 저장하면 이미지도 그대로 저장 영상도 돌아간채로 저장되야함

Message 38 (2026-12-01):

> 이거 화면 방향은 그냥 이미지에 아마 간단히 저장하고 출력할때만 변경해서 보여주는 식이 맞는데 이거 리서치해서 표준으로 구현해줘

Message 39 (2026-12-01):

> 이미지를 볼때 <- -> 좌우 화살표를 누르면 다음 이미지가 나오도록해주고 디폴트로 해당 디렉토리의 이미지 루프 하게 해줘

Message 40 (2026-12-11; sent in parts while PL-tracks was being coded):

> 다음 작업들 체크하고 해줘
>
> 1. soepn으로 xtools이 로컬에 열렸는데 나중에 네트워크 환경이 바뀌어도 자동으로 재접속되게 해줘 다시 열면 되는데 해당 xtools는 접속 끊겨서 나옴
> 2. Png? 일부 파일들 스트리밍 안하고 다운로드 전체 받아서 처리하고 있음 븅신아
> 3. html은 프리뷰에 알아서 텍스트가 아니라 html 보여줘 (그리고 프리뷰 윈도 포커스되어 잇으면 거기서 클릭이랑 스크롤 드래그등도 처리해줘 )
> 4. svg도 프리뷰로 보여주고 미리 보여줄수 있는건 다 보여줘 (pdf)
> 5. 그리고 sopen으로 파일하나만 열었어도 해당 뷰어에서 esc누르면 해당 파일이 있던 폴더 열어줘 그게 자연스럽잖아
>
> 그리고 html 출력 왜이렇게 느려? 확인해줘 가장 빠른 속도로 출력하게 해줘
>
> 아 그리고 아주 중요한거 zip이나 tgz등 파일도 파일 안의 디렉토리 내용을 프리뷰해주고 엔터 누르면 디렉토리인것처럼 그 안으로 들어가서 처리해줘. (이거 알아서 엔터누르면 임시 폴더 만들어서 브라우징하고 나오면 자연스럽게 해당 임시 폴더 삭제해주고 브레드컴은 예를들어 ~/Downloads/down.zip/a.html 이런식으로 처리
>
> 아 그리고 xtools에 가운데 divider 클릭해서 좌우로 크기 조절가능하게 해주고 스크롤바 마우스로 움직일수 있게 해줘

(A last line about the driver's working method, not about sopen, is not quoted.)

Message 40's follow-ups (2026-12-11), answers to the driver's two questions and two more lines:

On page scripts in the viewer and the preview:

> 뷰어에서는 키고 프리뷰에서는 설정 어딘가에서 on/off하게해줘

On what may be done inside an archive:

> 수정도 반영

> 압축파일 수정은 수정을 할지를 뭐 키를 눌러서 on/off해줘 디폴트는 ro 모드인데 뭐 키 눌러서 rw 모드로 변경하면 파일에 적으면 자동으로 업데이트 처리
>
> (on the driver's summary "the viewer on, the preview a switch, off by default, the network blocked in both":)
> 둘다 어디선가 옵션에서 on/off할수 있게만 해줘 클릭해서 온오프하든 스크립트랑 네트워크 둘다 온오프할수 있게 해줘 경고 표시는 해줘

And item 9 (2026-12-11), after a terminal paste: inside a `sopen <B>` session on B, `sopen
http://127.0.0.1:<port>/` was refused with `this sopen opens only this machine's files (on <A>) — sopen
--here opens it on this machine`; the owner's line:

> 이렇게 해당 머신에서 접근가능한 페이지가 sopen으로 ssh 대신 들어가면 안열림

The owner's choice on the player's engine (2026-12-01, asked after the research
[`../research/player.md`](../research/player.md)): "1단계 먼저, 엔진은 나중" — the player's first stage
on the ffmpeg programs sopen runs today (AGENTS.md's "Do not link libav*" unchanged); ASS subtitles, HDR
tone mapping, zero-copy hardware decoding and a fast frame-back wait for a later engine decision.

## Fixed scope

1. **Names (message 22).** The project and its command stay **sopen**: the CLI. The multi-function
   tool it opens (the file browser, the viewers, the editor, the git panel) is **xtools**, and that
   is the name the owner sees for it: window and screen titles, the help screen, the README.
2. **TUI first, GUI the same screen (message 23).**
   - xtools runs in the terminal as a TUI by default.
   - The GUI shows the same screen 1:1: everything except images and video (and web pages, item 5)
     is the same cells in both.
   - A button in the TUI turns the running TUI into the GUI, keeping where the owner is.
   - The GUI shows images and video. A terminal that can draw images (the research names which:
     kitty's graphics protocol, iTerm2's inline images, sixel, …) shows images and video in the
     TUI itself; any other terminal shows what a text screen can.
   - How this is built is decided by research with a prototype (XR-T in `loop.md`), not guessed.
3. **The built-in editor (message 21).**
   - xtools has its own simple text editor in the 1990s PC Tools / Turbo C IDE feel, with syntax
     highlighting, a directory view and git work through the git panel (03).
   - **F4 while previewing** pushes the directory panel to the left and turns the preview panel, in
     place, into the editor on the same file.
   - The left panel gets **tabs** that switch it between the directory view and the git view.
4. **View modes in the Enter viewer (message 20).** The window Enter opens lets the owner choose how
   the current file is shown. Choosing a mode happens there, not in the preview pane.
   - It opens in the file's **default view** (the viewer mode): an image as an image, a web page
     as a page, text as text.
   - **1** = the default view, **2** = the hex view, **3** = the other view.
   - **Every** file can be shown in hex (2).
   - An image's default is the image; hex is selectable.
   - HTML, JSON and similar files can be shown as raw text (3) and as hex (2).
   - In the text view, the encoding can be chosen: at least ASCII, UTF-8, UTF-16, UCS-2 and UCS-4
     (byte orders included where they apply).
5. **Web pages (message 18).**
   - `sopen http://…` or `https://…`, run on a remote, still reaches the target machine through the
     tunnel #82 built; the target opens the page in xtools with an embedded web engine instead of
     its system browser. Closing that window ends the tunnel, as ending sopen does today.
   - A `.html`, `.htm` or `.xml` file is shown as a web page, not as its source, local or remote.
   - The page is drawn by the engine each OS already has: WKWebView on macOS, WebKitGTK on Linux.
     sopen never builds or ships Chromium. The research note (`../research/web-view.md`, from VR-W)
     decides how it is embedded.
   - Message 26 makes this the default on every route: `sopen URL` opens an xtools window with the
     address on the machine that shows things (here, HOST through the tunnel, or HOST as written);
     `--browser` keeps the system browser (09 §7). Its "nothing happens" half was a forward bug:
     a KDE HOST's `xdg-open` ran a missing `kfmclient` and reported success, because the forward
     did not import `KDE_SESSION_VERSION` (#160).
6. **Undo that keeps everything, as a tree (message 29, item 1).** xtools's editor keeps every step
   from the moment a file is opened — no count or size limit, nothing dropped by a Save, a re-read or a
   change on disk — as a tree whose branches start where an undo was followed by an edit. Undo held
   reaches the file as opened and Redo held returns along the same path; at a branch point sopen asks;
   every leaf is numbered and a tree view reaches any node; the history outlives a close or a crash.
   Contract: [`../13-undo-history.md`](../13-undo-history.md).
7. **The viewer and the editor look different (message 29, item 2).** The text area's paper, the
   frame, a mode badge and the status row's first field tell them apart at a glance (12 §4.1,
   VE-look).
8. **VS Code's source control (message 29, item 3).** Changes and staged changes, staging by file, hunk
   and line, committing only what is staged, and every other command VS Code's built-in git extension
   has — with its merge-conflict extension and the core source-control pieces they rely on (14 §9) —
   each given a place in sopen or a stated reason. Contract:
   [`../14-source-control.md`](../14-source-control.md).
9. **History edits Git Graph lacks (message 29, item 4).** Drop a middle commit (there since 03 §7.8),
   edit a file as of a middle commit and fold the edit into it (4.1), take a commit's changes — all
   files or chosen ones — out into live changes (4.2), with the commits above rebuilt and their
   conflicts settled mechanically where that loses nothing, and through llmux by a model, accepted per
   hunk, where it does not. Contract: [`../15-history-rewrite.md`](../15-history-rewrite.md).
10. **Full screen, fit and zoom in the image and video viewers (messages 33, 35, 39).** `F` shows the
    picture full screen at its largest whole size (contain); `0` flips to filling the screen (no black,
    the longer side cut) and back; drag and the wheel move and zoom (video too); video loops by default
    with a key to turn it off; ← / → in the image viewer go to the folder's previous / next image,
    wrapping at the ends. Contract: 08 (written by VW-zoom's PR).
11. **Turning a picture (messages 35–38).** `R` / `L` turn the image or the video 90° whenever a viewer
    shows it; a turn is an edit, and Save writes it the standard way (research
    [`../research/orientation.md`](../research/orientation.md)). Contract: 08 (written by VW-orient's PR).
12. **Displays and a full video player (message 34 and the engine choice).** In and out of full screen,
    the picture moves to another display or spans all of them; the video viewer gains the player
    features of mpv-class players that the ffmpeg programs allow (research
    [`../research/player.md`](../research/player.md)). Contract: a player spec (PL-SPEC).

Readings the workstream made on 2026-11-24 (reversible; the owner may change them):
- "xtools" in message 18 is the same name message 22 gives the tool.
- Message 21's "에디터도 디폴트로 로컬 에디터" makes xtools's own editor the default where sopen
  handed text to VS Code or Zed (01 A2, owner message 10). The spec keeps VS Code / Zed reachable
  and says how; it also decides whether `sopen host:/file.txt` from the command line opens the
  editor or the viewer.
- A web page, like an image or video, is GUI-only content (or drawn where a terminal can show
  pictures); the TUI shows its source otherwise.
- The preview pane keeps showing a file's default view; whether a web page runs live in the preview
  pane (it would run whenever the bar moves over it) is decided in the spec after the research.
- What "3, the other view" is for a file whose default view is already text is decided in the spec.
- Item 2 decides the architecture of items 3 and 4: they are not built as GUI-only screens before
  XR-T's decision.

Readings of message 29 made on 2026-12-01 (reversible; the owner may change them):
- "분기점에 도달하면 유저에게 물어줘": the Undo that lands on a branch point stops there with the
  question on the status row; the next Ctrl+Z goes on; Ctrl+K then a digit, ← / → or Z (the tree), or
  the window's buttons, answer it; every other key types or acts as usual (13 §4.2).
- "뭔가 ui적으로 뷰어와 에디터를 구분": the editor's text area is blue and framed double with an
  ` EDIT ` badge; the viewer's is black with ` VIEW ` (12 §4.1) — one skin token each.
- "vscode에서 할수 있는 모든 기능": the index is VS Code 1.148.0's built-in git extension (183
  commands), its merge-conflict extension (10) and the core workbench pieces the research lists; VS
  Code UI that has no meaning in sopen is listed with the reason (14 §7, §9).
- "이건 알아서 처리하도록해줘" and "기계적으로 처리할 수 없으면 llmux": mechanical first (an in-memory
  rebuild with a preflight); a model only for content conflicts, proposing, the owner picking, never
  committing, after a per-repository consent (15 §6).

Readings of messages 33–39 made on 2026-12-01 (reversible; the owner may change them):
- "가장 많이 나오는걸로" and "원본 이미지를 최대한 비율유지하고 최대로": contain — the whole picture,
  aspect kept, as large as the screen allows (small pictures grow too).
- `F` is the full-screen key in both windows, so the image window's fit moves from `F` to `0`, which
  message 35 names for the flip; `A` stays 100 %.
- "r이나 l … 좌로 우로": `R` turns clockwise (right), `L` counter-clockwise (left). The video loop key
  is `Shift+L` (mpv's loop-file key), since `L` turns.
- "회전은 뷰어 모드일때는 항상 가능" and message 37: a turn is an edit (the title's `*`, Undo, the
  journal), not a view setting, and lasts until saved or undone.
- Message 38's standard, one rule in two steps: a turn never costs quality; among the ways that cost
  none, the one every viewer shows turned. So: JPEG and TIFF the Exif/TIFF orientation tag; PNG, WebP,
  GIF and BMP the pixels turned exactly; MP4/MOV the track matrix; MKV/WebM the Matroska roll, which
  some players ignore (the status line says so) — that row is the open trade between messages 37 and
  38, the owner's to flip.
- Message 39: the arrows move between images and no longer pan (drag and the trackpad pan); in the
  video viewer ← / → stay seeks.

Readings of message 40 made on 2026-12-11 (reversible; the owner may change them). Measured first on
the installed build 2256ac5f8c1a, a 60 MB PNG and HTML files local and on another host:
- Item 2 ("Png? … 다운로드 전체 받아서"): message 17's contract again — nothing is read whole before it
  shows. Measured: the browser's preview reads a remote image whole (up to 32 MiB, else the card) before
  any picture (`02-architecture.md` §4.2's image row says so, against 06 §1); the streamed image window
  draws only at 25, 50 and 75 % and only JPEG and PNG. So every surface (the preview, Enter, a window of
  its own, the terminal) shows an image from its first bytes — rows as they arrive where the format
  allows — and no image is refused a preview for its size alone. Each route that still reads a whole
  file before its first screen is listed with its reason in 06, or changed.
- Item 3: the preview already draws a page in a window (09); it shows the source in a terminal and in
  `sopen x.html`, and runs no script anywhere. "포커스되어 있으면": while the preview side has the
  keyboard (Tab to it, or a click on it), the page takes the mouse — clicks, the wheel, drags,
  selection — as the viewer's page does.
- Item 4 ("미리 보여줄수 있는건 다"): SVG and PDF drawn, and every kind sopen can decode with what it
  ships or the host has (09, 08 §3 rewritten); "다" is the list in 08, each kind named with what draws it.
- Item 5: Esc, after everything Esc already does in that window (a dialog, a selection, full screen),
  opens the browser on the file's folder with the bar on the file — the same window, local or remote.
- Item 6: the time from the bar's rest to the page on screen is measured hop by hop and cut; the
  numbers go in 09.
- Item 7: an archive (zip, tar and its compressed forms, and what else the host's tools read) is a
  folder: its preview lists the inside, Enter goes in, the path reads `~/Downloads/down.zip/a.html`,
  and leaving it leaves nothing behind. The owner's "임시 폴더" is the mechanism's shape: the inside is
  listed from the archive's own index, a file is taken out to a temporary folder when it is opened or
  copied, and that folder is removed when the browser leaves the archive (and found and removed at the
  next start after a crash). Read-only: nothing is written into an archive.
- Item 1: a connection that drops (a network change, sleep) is made again by itself — the panels,
  previews and viewers on that host carry on; while it is down they say so and keep what they showed.
- The follow-ups: a page view (the viewer's and the preview's) has two switches, scripts and network, each
  set in the config and flipped by a click on the page's row or a key, and a warning mark on that row while
  either is on. Defaults: the viewer's scripts on and its network off; the preview's both off. The network
  switch on lets the page load other addresses; off keeps 09's rule (only the page's own files).
- An archive is read-only (`[ro]` on its path) until a key switches it to read-write (`[rw]`); in `[rw]`,
  whatever writes inside it (a Save, a copy in, a delete, a rename, a new folder) updates the archive by
  itself — the original kept as a backup first. The key is named in the archive's document.
- Item 9: inside a `sopen <B>` session, `sopen <address>` opens, on A's screen in sopen's address window, the
  address as B reaches it (B's loopback through a tunnel over the session). 16 §7's limit grows by exactly
  that: B can make A show an address B reaches, in sopen's own window, never A's browser.
- Item 8: the line between the two panels is dragged to resize them, and every scroll bar in xtools is
  dragged with the mouse — in the window and in a terminal that reports the mouse.

## Not in scope

Unless a new owner message asks for them:
- Windows (sopen does not build there; `01-spec.md` §9);
- a full browser: tabs, history, bookmarks, downloads, accounts;
- a full IDE: projects, build, debugger, language servers.
