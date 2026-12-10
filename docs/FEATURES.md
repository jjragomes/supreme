# Supreme: features and guide

Everything Supreme does, how to use it, and how to change it. For installing,
see the [README](../README.md).

- [Opening files and folders](#opening-files-and-folders)
- [Sidebar](#sidebar)
- [Tabs and editing](#tabs-and-editing)
- [Find and replace](#find-and-replace)
- [Multiple cursors](#multiple-cursors)
- [Saving](#saving)
- [Syntax highlighting and languages](#syntax-highlighting-and-languages)
- [Command palette](#command-palette)
- [Terminals](#terminals)
- [Status bar](#status-bar)
- [Shortcuts](#shortcuts)
- [Customising](#customising)
- [Known limits](#known-limits)
- [Development notes](#development-notes)

## Opening files and folders

```bash
sup                     # new window
sup .                   # new window showing this folder
sup src/main.rs         # open a file (its folder shows in the sidebar)
sup notes/todo.md       # a file that doesn't exist yet opens empty; saving creates it
sup -a ../other-repo    # add to the running window (opens one if none is running)
sup -a README.md
```

- Folders join the sidebar and files open in tabs. A file that's already open
  switches to its tab.
- **One window:** `sup -a PATH` sends files and folders to the window that's
  already open.
- The WSL launcher turns paths into Windows paths (`\\wsl.localhost\…`) and
  starts the editor in the background, so the shell stays free. Set
  `SUPREME_EXE` to run a different binary; a Linux binary gets Linux paths.
- **File → Add Folder** (Ctrl+O) and **Save As** take a typed path; `~` works.

## Sidebar

- Shows one or more folders. Folders are listed first, and `.git` is hidden.
- Right-click a file or folder for **New File**, **New Folder**, **Delete**,
  **Refresh Folder**, **Find in Folder** and **Open Terminal Here**.
- Right-click a top folder to remove it from the sidebar.
- Right-click the empty space below the folders for **Add Folder to
  Workspace…**, the same as **File → Add Folder** (Ctrl+O).
- The **TERMINALS** section at the bottom lists terminal sessions (see
  [Terminals](#terminals)).

## Tabs and editing

- Monospace editor with line numbers and no line wrapping.
- Ctrl+PageDown / Ctrl+PageUp move between tabs. Ctrl+W or a middle-click
  closes one.
- Ctrl+= and Ctrl+- change the font size, and Ctrl+0 resets it. The size is
  remembered and applies to the terminals too.

## Find and replace

- **Ctrl+F** finds and **Ctrl+Shift+F** finds and replaces, in the current tab.
- Toggles for case-sensitive and regex search. Every match is outlined, and the
  bar shows the count ("3 of 12").
- Find Next/Previous (F3 / Shift+F3), **Find All** (a cursor at every match),
  **Replace Next** and **Replace All**.
- In regex mode the replacement can use `$1` or `${name}`.
- In the find bar: Enter finds the next match, Shift+Enter the previous,
  Alt+Enter puts a cursor on every match. Tab moves to the replace field, where
  Enter replaces the current match and moves on.

**Find in Folder:** right-click a folder to search every text file under it.
Click a result to open the file at the match.

## Multiple cursors

- **Ctrl+D** selects the word under the cursor, then each next occurrence.
- **Ctrl+Alt+Up / Ctrl+Alt+Down** add a cursor on the line above or below.
- Typing, deleting, pasting, copying and arrow keys act on all cursors.
- Esc or a click goes back to one cursor.

## Saving

- Save (Ctrl+S) and Save As (Ctrl+Shift+S).
- Unsaved tabs show a `•`, and the window title a `●`. The mark clears if you
  undo back to the saved text.
- **No lost work:** Supreme asks before closing a tab or quitting with unsaved
  changes, and before quitting while a terminal is running a command.

## Syntax highlighting and languages

- 194 languages (Sublime Text's grammar format, via syntect), plus your own
  grammars.
- The default theme is "Supreme Night", from the logo's colours; about 30
  others are built in. **Theme: …** in the palette switches.
- **Knows the language without a file name:** a pasted or untitled buffer gets
  its language from the first line (`<?php`, `#!/usr/bin/env node`). Once you
  pause typing, it guesses from what the text looks like: PHP, JavaScript,
  TypeScript, Python, Rust, Go, Java, C#, C, C++, Ruby, Lua, HTML, XML, CSS,
  JSON, YAML, TOML, SQL, shell, Markdown or Dockerfile. When it isn't sure it
  stays Plain Text.
- The language is chosen in this order: set by you → `languages.toml` → file
  name → first line → guessed from the text → Plain Text.
- A language you set by hand is remembered for that file.

## Command palette

**Ctrl+Shift+P** opens a fuzzy search over every command (Ctrl+P too, until
there is a "go to file").

- Type to filter, ↑/↓ to choose, Enter to run, Esc to close.
- Type `set syntax php`, or just `php`, to force a language, like Sublime.
- Type `term` for the terminal commands: new terminal, show, rename, restart
  and close.

## Terminals

![A terminal session in Supreme](images/terminal.png)

### Sessions

- The **+** on the TERMINALS header starts a shell in the sidebar folder that
  holds the current file. **Open Terminal Here** on any folder starts one
  there. The **Terminal** menu and the palette can do both.
- On Windows the shell is bash in WSL, in the folder's own distro: a folder
  under `\\wsl.localhost\Ubuntu\…` opens in Ubuntu at that Linux path. On
  Linux it is `$SHELL`.
- Each session gets a row named after its folder ("src", then "src 2"). Rename
  it with a double-click on the row, the row's right-click menu or the
  **Rename** button.
- Picking a row fills the editor area with that terminal, always at full size.
  The file tabs stay visible with none selected. Picking a file or a tab brings
  the editor back.
- Sessions keep running while hidden. Output in a hidden session updates its
  row at most twice a second, so busy hidden terminals cost almost no CPU.

### Row marks

| Mark | Meaning |
|------|---------|
| Green dot, command underneath | A command is running |
| Yellow dot | New output you haven't seen |
| ✓ | The last command, or the shell, ended with code 0 |
| ✗ | It ended with an error code |

While a command runs, the bar above the terminal shows it next to the session's
current folder.

### When a shell ends

The row stays, marked ✓ or ✗, and clicking it still shows the last screen.
**Restart** starts a new shell in the same folder; **Close** removes the row.
Closing a terminal that is running a command asks first.

### After restarting Supreme

Sessions come back with the same names and folders, as fresh shells. Each one
starts the first time you open it.

### Keys

- Every key goes to the shell: Ctrl+C stops a command, Ctrl+P is the previous
  command, and Esc and Tab belong to the shell.
- The only exceptions are **Ctrl+Shift+P** for the palette and **Ctrl+= / Ctrl+- /
  Ctrl+0** for the font size. Ctrl+- is therefore not the shell's undo; Ctrl+_
  still is.
- There is no shortcut to open or switch sessions: use the sidebar, the
  **Terminal** menu or the palette.

### Copy, paste and scrolling

- **Ctrl+Shift+C** copies the selection and **Ctrl+Shift+V** pastes. The
  right-click menu has Copy, Paste and Clear; both paste into the shell or the
  program running in it, tmux included.
- Drag to select. Double-click selects a word and triple-click a line.
- The mouse wheel or **Shift+PageUp / Shift+PageDown** scroll back through the
  history. A "↑ N lines" banner shows how far back you are.
- Programs that use the mouse (vim, htop, tmux with `mouse on`) get the clicks
  and the wheel.

### Links

Hold Ctrl and click:

- a URL to open it in the browser;
- a file path to open it in a tab. `path:line` and `path:line:col` (also
  `path(line,col)`) jump to that place. Relative paths are read from the
  shell's current folder.

A link longer than the terminal's width that wraps onto the next rows is
found whole, also inside tmux and other full-screen programs (there a URL is
joined with the next row when it fills its row to the last column).

### Full-screen programs

vim, htop, less, man and tmux work, including tmux splits, your own
`~/.tmux.conf` key bindings and its mouse mode.

### Choosing the shell

**Preferences → Terminal (terminal.toml)** sets the program, its arguments and
whether bash gets Supreme's hooks:

```toml
shell = "powershell.exe"   # empty: wsl.exe on Windows, $SHELL on Linux
args = []                  # empty: Supreme passes the folder (and, for bash, its hooks)
integration = true         # false: plain bash, no running/✓/✗ marks
```

With bash, directly or through `wsl.exe`, Supreme adds a few lines after your
`~/.bashrc`. They are passed in the launch command, so nothing is written to
your files. They report the running command, its exit status and the current
folder through the terminal title, so the sidebar can show them and relative
paths can be clicked. Other shells work too, without those marks.

## Status bar

- The file path, save and error messages, and the cursor's line and column.
- The language and how it was chosen: `PHP · file name`, `Python · guessed`,
  `Markdown · set by you`. Click it to change the language.
- With a terminal showing: the session name, the program and the size in
  columns × rows.
- A mistake in a config file shows here; click it for the list.

## Shortcuts

| Keys | Action |
|------|--------|
| Ctrl+N | New file |
| Ctrl+O | Add folder |
| Ctrl+S | Save |
| Ctrl+Shift+S | Save as |
| Ctrl+W | Close tab (or middle-click the tab) |
| Ctrl+PageDown / Ctrl+PageUp | Next / previous tab |
| Ctrl+Q | Quit |
| Ctrl+F | Find |
| Ctrl+Shift+F | Find and replace |
| F3 / Shift+F3 | Find next / previous |
| Ctrl+D | Select the word, then add the next occurrence |
| Ctrl+Alt+Up / Ctrl+Alt+Down | Add a cursor above / below |
| Esc | Back to one cursor; closes the find bar |
| Ctrl+= / Ctrl+- / Ctrl+0 | Font size bigger / smaller / default |
| Ctrl+Shift+P | Command palette (Ctrl+P opens it too, outside terminals) |
| Ctrl+Alt+Shift+P | Show the scope names under the cursor (for writing theme rules) |

In a terminal: Ctrl+Shift+C copy, Ctrl+Shift+V paste, Ctrl+click opens a link,
Shift+PageUp / Shift+PageDown scroll. Everything else goes to the shell (see
[Keys](#keys)).

## Customising

Everything lives in one folder:

- Windows: `%APPDATA%\supreme`
- Linux: `~/.config/supreme` (or `$XDG_CONFIG_HOME/supreme`)
- Anywhere: set `SUPREME_CONFIG` to a folder

Open it with **Preferences → Open Config Folder**. Each file is created from a
commented template the first time you open it from the Preferences menu or the
palette. Save a file and Supreme reloads it. A mistake is reported in the
status bar (click it for the list), and the rest still applies.

| File | What it sets |
|------|--------------|
| `theme.toml` | `base` theme, `[editor]` colours (background, caret, selection, line numbers), `[scopes]` colours for any syntax scope |
| `languages.toml` | `[extensions]` (`h = "C++"`) and `[files]` patterns (`"Jenkinsfile" = "Groovy"`) that beat the built-in choice |
| `detect.toml` | Your own rules for guessing a language from text; can add to, replace or turn off the built-in ones |
| `terminal.toml` | The program new terminals run (`shell`), its `args`, and whether bash gets Supreme's hooks (`integration`) |
| `syntaxes/` | Extra `.sublime-syntax` grammars, e.g. copied from a Sublime package |
| `state.toml` | Written by Supreme: font size, the languages you set by hand per file, and the terminal sessions |

A `theme.toml` example:

```toml
base = "Supreme Night"     # or "Dracula", "Nord", "Monokai Extended", "Blackboard.tmTheme" (a file in this folder)

[editor]
caret = "#FFD27A"

[scopes]
"comment"            = { fg = "#7D80A0", italic = true }
"string"             = "#8EF0C8"
"source.php keyword" = "#FF8A8A"
```

A rule for `string` recolours every kind of string, beating the base theme's
more specific rules. To find a scope name, put the cursor on the text and press
Ctrl+Alt+Shift+P. **Theme: …** in the palette switches `base` for you.

Terminals use the theme's background, text, caret and selection colours.

## Known limits

- UTF-8 text files only; other files refuse to open.
- Add Folder and Save As take a typed path (`~` works). There is no native
  file dialog yet.
- Open files don't come back after a restart yet (terminal sessions do).
- Find in Folder can't replace. It reads the files on disk, so unsaved changes
  aren't searched. It skips `.git`, binary files and files over 4 MB, and stops
  at 10,000 matches.
- Delete in the sidebar deletes for good; nothing goes to the Recycle Bin or
  Trash.
- With several cursors, undo (Ctrl+Z) goes back to one cursor first.
- Very large files (several MB) get slow to edit; files over 2 MB are shown
  without colours.
- Bold in themes isn't shown: the editor font has no bold style. Background
  colours of individual scopes aren't shown either.
- Themes in Sublime's newer `.sublime-color-scheme` format can't be used as a
  base; `.tmTheme` files can.
- Guessing needs at least 3 non-empty lines and only reads the first 20 KB.
- Opening WSL files from the Windows build goes through `\\wsl.localhost`,
  which is slower for big folders.
- Terminals:
  - The running command, ✓/✗ for each command and the current folder need bash
    with `integration = true`. With other shells, rows only show new output and
    the shell's own exit.
  - A program still running in a terminal when Supreme quits is stopped with it.
    On Windows this holds even when Supreme is killed (Task Manager, a crash):
    each terminal's shell and console host end with it. Programs that leave the
    terminal on purpose keep running: a tmux server (and everything in its
    panes), or a Windows app started from the shell.
  - There is no font fallback: Chinese, Japanese, Korean and emoji show as
    boxes. Box drawing, arrows and accents are fine.
  - Bold text draws in the normal weight.

## Development notes

### Logo and icons

`assets/` holds the logo: `icon.png` (the 1024 px app icon), `mark.png` (the
bubble alone) and the two wordmarks. After changing `icon.png`, run
`scripts/make-icons.sh` to regenerate the window icon (`icon-256.png`) and the
Windows exe icon (`assets/windows/`).

### How `-a` works

The open window listens on `127.0.0.1` on a random port. It writes the port
and a random token to a per-user file (`%TEMP%` on Windows, `$XDG_RUNTIME_DIR`
on Linux). `sup -a` reads that file, sends the token and paths, and exits. If
no window answers, it opens a new one.

### Screenshots

The images in `docs/images/` show a made-up project (`acme-shop`). Retake them
with a throwaway `SUPREME_CONFIG` and dummy files only.
