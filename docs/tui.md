# In the terminal: `--tui`

```sh
sopen --tui myserver:/srv/app      # the file browser in this terminal
sopen --tui ./notes.txt            # its folder with the editor open on it: Esc leaves it and ends sopen
sopen --tui ./photo.png            # any other file: its folder with its viewer open, Esc the list
```

`--tui` runs xtools in the terminal you typed it in, drawn in the same cells as its window — the
same frames, colours and keys — Korean and other wide names two cells a character. Its input and
output must be that terminal (in a pipe it is a usage error, exit 2). A text file opens in
xtools's editor (above 256 MiB, in its viewer, with a line saying why), and sopen ends when you
leave that editor — `Esc` or `F3`, asking first when there are unsaved edits; `F4` to its viewer,
or another file opened from the column, keeps xtools running. A text file that does not exist yet
(`sopen --tui ./new.txt`, its folder there) opens the editor empty, and its first Save creates it;
`Esc` with nothing typed leaves no file.

Without `--tui`, a folder still opens in a window. A text file typed in a terminal (sopen's input
and output both that terminal) opens the same editor and ends with it the same way: in a window
where there is a display, in this terminal where there is none (Linux over ssh). With its input
or output not a terminal (a pipe, a launcher) it goes to VS Code / Zed.

- **F12**, **Alt+G** (for a terminal that keeps F12) or a click on the title row's **`[GUI]`**
  moves it into a window on this machine, at the terminal's size, and back: F12 there, its
  `[TUI]`, or closing the window (Cmd/Ctrl+Q and +W too) returns
  to the terminal with everything as it was — the bar, a dialog with what you typed in it. Keys
  typed into the terminal meanwhile are dropped. On Linux without a display it says how to get
  one.
- **With a target** (`--target`, `SOPEN_TARGET` or a config `target` naming another machine), F12
  opens the window on that machine's screen instead, at the same folders, bars, selections,
  dialog and viewer, and at the terminal's size: sopen there runs over ssh, the way a `--target`
  run does (it needs sopen installed, and reaches this machine's files by its own ssh). Meanwhile
  the terminal waits, dimmed, its line saying where xtools is, the other machine's last message
  on the status row; only Ctrl+C is read. F12 there, its `[TUI]` or closing it (its own unsaved
  edits ask first there) brings the terminal back with what was done in the window. **Ctrl+C**
  here ends the window there — or, if it has unsaved edits, leaves it open and says so; a second
  Ctrl+C stops waiting for the other machine. Before it goes, a running copy, git action or save
  is waited for (`waiting for …` on the status row); unsaved edits in the viewer ask `Save the
  changes to … before switching to …?` — Save, Save As… (it switches once that has landed),
  Discard (the file opens there as stored, and the edits here are dropped once its window hands back — kept here if it never does) or Cancel; and the planner's
  plan asks first, saying it goes with the switch (Switch · Cancel). The git panel goes with it too
  — its bar, marks, details pane, filters, Find's text and one dialog with what is typed in it, the
  one in front: an action's, a history edit's own (Reword's, Squash's, Author and date's, the
  planner's message and author), the filters' or the history search — and the tree's bar and the
  folders opened or closed in it, of the panels on screen; a dialog behind the one in front, one
  too long to carry, what is chosen in a restore's, and a plan or dialog of a panel not on screen
  do not cross, and the question names them.
  Every way the other side can end — sopen not installed there, a usage error from an older
  sopen, ssh not reaching it, a refused save — is one line on the status row, and the terminal
  lists again.
- **Drawn in the terminal as in the window**, clicks and the wheel acting on each (one line a part,
  so a unit that moves a part to cells edits that part's line):
  - F1's key help;
  - the text viewer (Enter on a text file: its bar, its rows, wrapped or not, highlighted, Go to, its scroll bar, F8's encodings);
  - the hex editor (`2` in a viewer: its rows, cursor, Go to field, buttons and status row);
  - xtools's text editor (F4 on a text file: the column with its Dir and Git tabs, the edit window, its title row's menus, status row, F-key row, menus, Find, Go to, prompts and the recovery row of a journal an earlier session left);
  - the preview of a text or hex file beside the list (its frame titled with the file, its rows, its `reading … %`, `…` and failure lines; a page file's as its source);
  - a picture's preview beside the list and its viewer (Enter: its frame, the row `crop and pixelize: F12 in the window`, its status row and the lines to read whole; `F` there fills the terminal with the picture, its status row kept, and `F` or Esc gives the frame back — 08 §4a), the picture itself drawn in every terminal — by kitty's graphics protocol where the terminal answers kitty's query, by iTerm2's inline images where it answers iTerm2's (`ReportCellSize`, or XTVERSION naming iTerm2 or WezTerm), by sixel where its attributes say `4` and the cell's size is known (else half blocks), never past a multiplexer (XTVERSION's tmux, `TMUX`, a `TERM` of `tmux…` / `screen…`: it answers for itself), which is half blocks; where none of that answers, by `TERM_PROGRAM` `iTerm.app` / `WezTerm` (iTerm2's) or `TERM` `xterm-kitty` (kitty's), unless `HC_TERMINAL_ID` is set; else as half blocks, `▀` cells two pixels each — or as `SOPEN_PICTURES=kitty|iterm2|sixel|blocks|none` or `pictures` in the config says (herdr parses kitty's frames whether or not it draws them: `blocks` there; `none`: a box inside the frame); F1's help says which and why on its last line but one;
  - a video's viewer (Enter: its frame titled `Video Edit`, the frame on screen drawn in it as a picture is — by the same protocol, half blocks at worst — its transport row with Play / Pause and the clock, the row `crop and cut: F12 in the window`, its status row and the lines to read whole; `F` there fills the terminal with the frame, its status row kept, and `F` or Esc gives the frame back; `R` / `L` turn it as in the window). On a local screen Space plays it, with sound from this machine; on a remote screen nothing plays and no sound comes out here: its first frame shows (and the frame where a seek stops), Space says `F12 plays it in the window` on its status row, which names the screen first (`screen: remote (SSH_CONNECTION)`);
  - the directory tree (F10: its rows, sizes, info line, bar and scroll bar; clicks and the wheel act on it);
  - the git panel's graph (its frame, heads, rows, lanes, labels, bar, scroll bar, rule and paging line; clicks, the right click and the wheel act on it);
  - the git panel's details pane and its banner (a click on a step's button is the step's key);
  - the git panel's history planner (its rows, bar, scroll bar, note, buttons and keys' hint);
  - the git panel's Find field with its `Aa` toggle and the history search (a letter typed in the graph or Cmd/Ctrl+F; Cmd/Ctrl+Shift+F);
  - the git panel's command log and Backups list (Cmd/Ctrl+L and B: their rows, bar, scroll bar and buttons, and the log's entry shown whole);
  - the git panel's menu (F10, Shift+F10 or a right click: every action of what is under the bar, and in the repository's menu each Ctrl+Shift key of the panel's and in a file row's menu Shift+F3's file at this revision, which a terminal without the kitty protocol cannot send);
  - the git panel's filters (Ctrl+K);
  - the git panel's action dialogs, their result (and a read's failure, a tag's details) and "Stop git?" (their fields, choices, plan and buttons);
  - a commit's quick edit's dialog (Reword's and Squash's message, Author and date's fields, Drop's and the rest of the history row's: its plan and buttons);
  - the git panel's history planner's own dialogs (a row's message, the author and dates, Esc's question and the run's confirmation: their fields, options, plan and buttons).
- **Not drawn in the terminal yet**, each a box saying `F12 shows it in the window` (inside the git
  panel's frame for its parts; a click on it is F12) — but a page, whose view 1 (`1` in a page
  file's viewer; it opens on its source, 3) is one row in its frame, `the page is drawn in the
  window — F12`, the rest of it blank (a click on it is F12 too):
  - the preview of a video or a sound, and the info card;
  - the other viewers (a sound's is a box), a picture's toolbar — crop, pixelize and the clipboard are the window's — and its loading screen while it streams in or asks about memory, and a video's timeline, crop rectangle and the rows of an earlier session's edits;
  - the viewers' dialogs.
- **Keys**: where the terminal offers the kitty keyboard protocol sopen turns it on and every key
  arrives as in the window. Elsewhere Ctrl+digits and some Ctrl+Shift chords cannot arrive, so
  **Alt+1…0 are F1…F10** (on a Mac the terminal must send Option as Alt). Ctrl is the window's
  Cmd/Ctrl on every machine: Ctrl+Q quits, Ctrl+C copies.
- **Mouse**: clicks and the wheel act on the rows and the F-key row, every scroll bar's arrows, track
  and thumb scroll its rows, and the line between the panels is dragged to resize them; to select text
  with the terminal itself, hold Shift while dragging (in most terminals).
- **Copy** goes to the clipboard through the terminal (OSC 52; some terminals ask first, or need it
  turned on), up to 256 KiB — a larger copy says so on the status row instead; paste with the
  terminal's own paste.
- **Colours** are 24-bit where `COLORTERM` says `truecolor` or `24bit`, else the nearest of the
  256-colour palette.
- **The screen** is this machine's (local) or another's (remote: xtools reached over ssh) —
  remote where `SSH_CONNECTION` or else `SSH_TTY` is set, else local; `SOPEN_SCREEN=local|remote`
  or `screen` in the config says it instead (`remote` where a terminal here is looked at from
  another machine, as a herdr pane can be, which no ssh variable shows; any other value is an
  error at start). F1's help says which and why on its last line, and a video's status row on a
  remote screen: a video plays on a local screen only — on a remote one its sound would come
  out of this machine, not where you look.
- The terminal is left as it was found however xtools ends — quit, a crash, SIGTERM, SIGHUP; when
  the terminal itself goes away, sopen ends too (exit 129). Messages written to the standard error
  while xtools holds the terminal are printed once it has let go.
