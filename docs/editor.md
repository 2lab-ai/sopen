# Text: xtools's editor

```sh
sopen myserver:/etc/app.conf     # typed in a terminal: the editor on it; sopen returns when you leave it
EDITOR=sopen git commit          # so sopen works as $EDITOR
sopen --tui notes.txt            # in this terminal, its folder beside it
```

In the file browser, `F4` on a text file edits it in place: the list narrows into a column at the
left (its **Dir** and **Git** tabs, `Tab` between them; drag the line beside it to resize it) and
the editor takes the other side. `F6` moves the keyboard between the column and the text. A text
file above 256 MiB opens in the viewer instead. The keys follow Turbo C's editor; `Cmd` below is
`Ctrl` on Linux and in a terminal.

`sopen file.txt` typed in a terminal (its input and output both that terminal) opens the same
editor — in a window where there is a display, in the terminal where there is none (Linux over ssh)
— and sopen ends when you leave it (`Esc` or `F3`, asking first when there are unsaved edits), so
`EDITOR=sopen` works. A name that is not there yet (`sopen new.txt`, in a folder that exists on the
machine the editor runs on — with `--target <host>`, `<host>:/path/new.txt` is that host's own path)
opens the editor empty, and its first Save creates the file, never over one that appeared meanwhile;
`Esc` with nothing typed leaves no file. With its input or output not a terminal (a pipe, a launcher)
text goes to VS Code / Zed, as `Shift+F4` does from the browser.

## The screen

- **The title row** holds the menus — `File Edit Search Block Git Options` — and the view strip
  (`1 Text · 2 Hex · 3 Raw`). `F10`, or a click on a name, opens them; a letter chooses an item.
- **The edit window**: a double frame while it has the keyboard, the name on top, `line:column`
  at the bottom with `*` once modified. Text keeps the viewer's highlighting and is not wrapped while
  editing; it scrolls sideways to keep the caret in view.
- **The status row**: `Insert` / `Indent` (a word absent means that mode is off), the syntax, the
  encoding (`(guessed)` when sopen guessed it), the line ending, the file's git letter, and
  `unsaved — kept` once your edits are on disk on this machine.
- **The F-key row**: `1Help 2Save 3Exit 4View 5Save 6Panel 7SaveAs 9View 10Menu`.

## Keys

| Key | Does |
| --- | --- |
| arrows, `Home` `End` `PgUp` `PgDn` | move the caret; with `Cmd`: a word, the file's ends |
| `Shift` + a move, a drag, `Shift`+click | select; typing, a paste, `Del` or `Backspace` replace or delete the selection |
| the wheel, the scroll bar | scroll; the caret and the selection stay |
| `Cmd+A` | select all |
| `Tab` / `Shift+Tab` | a tab (or spaces to the next stop); with lines selected, indent / unindent them |
| `Insert` | Insert ↔ Overwrite |
| `Enter` | a new line, indented as the one above while Indent is on |
| `Cmd+C` `Cmd+X` `Cmd+V` (`Ctrl+Insert` `Shift+Del` `Shift+Insert`) | copy, cut, paste — in a terminal, paste with the terminal's own paste (`⌘V`, `Ctrl+Shift+V`); Edit's Paste is the window's |
| `Cmd+Del` | delete the selection or block |
| `Cmd+Y` / `Cmd+T` / `Cmd+N` | delete the line / the word right / insert a line |
| `Cmd+K` then `B` `K` `L` `T` | mark a block: begin, end, a line, a word — a marked block stays while you type and move |
| `Cmd+K` then `C` `V` `Y` `H` `I` `U` | copy the block to the caret, move it there, delete, hide, indent, unindent |
| `Cmd+Z` / `Cmd+Shift+Z` (`Alt+Backspace` / `Shift+Alt+Backspace`) | undo / redo — a legacy terminal sends `Ctrl+Shift+Z` as `Ctrl+Z`, so redo there with `F10` `E` `R` |
| `Cmd+F` | find; `Tab` there switches to Replace; options U W B N G (case, whole words, backwards, no prompt, global) |
| `Cmd+L` | find again |
| `Cmd+G` | go to a line |
| `F2`, `F5`, `Cmd+S`, `Cmd+K S` | save over the file |
| `F7`, `Cmd+Alt+S` | Save As… a new file on this machine |
| `Cmd+Shift+S` | save a copy: a new file beside it, never over it |
| `Cmd+R` | read the file again (asks first) |
| `F4` | the viewer on this file, at the caret |
| `F9` then `1` `2` `3` | that view of the file (asks first when unsaved) |
| `Shift+F4` | leave, then the file in VS Code / Zed |
| `Esc`, `F3` | leave (asking first when there are unsaved edits); `Esc` with a selection only ends it |
| `F10` | the menus |
| `F1` | the keys of where you are |

In a terminal that cannot tell `Ctrl+S` from `Ctrl+Shift+S` (until it has sent a Shift chord),
`Ctrl+S` asks first — `F2` or a click on Save saves, `C` saves a copy, any other key cancels — so
use `F2` there. Not there yet: the Git menu's items, Edit's "Delete to line end" and Search's
"Matching bracket" are shown but off.

Korean and other input methods type into the editor (and into the git panel's Find) in the window.

## Saving

- **Save** writes over the file only if it has not changed since it was read: locally by an atomic
  exchange checked against the version read; on a remote, after re-reading it, with a hard link to
  the version it replaces. If it did change, a dialog offers **Reload · Overwrite · Save As… ·
  Cancel**. A copy of what was replaced that could not be checked is kept as
  `<name>.sopen-replaced-<stamp>` and named.
- Save, Save copy, Reload and Restore run in the background with their progress on the status row;
  `Esc` stops one until it commits, and a stopped Save leaves the file as it was.
- **A remote file** is edited on the stream the preview already read: F4 fetches only what the
  preview did not.
- **Unsaved edits are kept on this machine** — in memory and, a moment later, in a journal on disk.
  After a crash, the next `F4` on that file offers them back: **Restore · Later · Discard** (Later
  keeps the journal for next time). Restore never applies them to a file that has changed since.
- Every way out with unsaved edits asks first: **Save, Save As…, Discard, Cancel**.

See also [the file browser](file-browser.md), [`--tui`](tui.md) and [Safety](safety.md).
