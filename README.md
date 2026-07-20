# tuimgr

A fast, good-looking terminal file manager written in Rust. Ranger/lf-style
miller-column layout, vim keybindings, and file operations built in.

```
┌ /home/you/projects ─────────────────────────────────────────────┐
│ parent   │ ▸ src              │ perms  size                       │
│  ▸ dir   │ ▸ tests            │ -rw-r--r--  1.2K                  │
│  · file  │ ◇ main.rs      1.2K │ ────────                          │
│          │ ◇ app.rs       9.8K │ //! tuimgr — a fast, ...          │
│          │ ▪ README.md    2.1K │ mod app;                          │
└──────────┴────────────────────┴───────────────────────────────────┘
 3/12  [.] [copy: main.rs]  yanked main.rs
```

## Build

```sh
cargo build --release
./target/release/tuimgr [path]
```

Run without an argument to start in the current directory, or pass a directory
to start there.

## Keys

| Key | Action |
|-----|--------|
| `j` / `k` (or ↓/↑) | move down / up |
| `g` / `G` | jump to top / bottom |
| `Ctrl-d` / `Ctrl-u` | page down / up |
| `h` / `l` (or ←/→, Enter) | parent dir / enter dir or open file |
| `~` | go to home directory |
| `.` | toggle hidden files |
| `/` | filter listing (Enter applies, Esc clears) |
| `y` / `x` | yank (copy) / cut selection |
| `p` | paste into current directory |
| `a` / `A` | create new file / new directory |
| `r` | rename selection |
| `D` | delete selection (asks for confirmation) |
| `q` / `Esc` | quit |

Files are opened with `$EDITOR` when set, otherwise the platform opener
(`xdg-open` / `open`). The TUI suspends while the child process runs and
resumes on exit.

## Notes

- Cut across filesystems falls back to copy-then-delete.
- Pasting onto an existing name appends a `_copy` suffix rather than
  overwriting.
- The preview pane shows a directory listing for folders, or a text peek
  (with a binary-content guard and a 1 MiB size cap) for files.
