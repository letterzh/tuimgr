# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Commands

- Build (dev): `cargo build`
- Build (release): `cargo build --release` — LTO + stripped, produces `target/release/tuimgr`
- Run: `cargo run -- [path]` or `./target/release/tuimgr [path]`
- Test: `cargo test`
- Single test: `cargo test <name>` (e.g. `cargo test navigation_reload_and_filter`)
- Lint: `cargo clippy` (kept warning-clean)

## Architecture

A ratatui/crossterm TUI file manager. Three modules with a strict separation
between state and rendering:

- `src/fs.rs` — pure filesystem model. `Entry` (name, path, kind, size, unix
  mode) and `read_dir` (sorted dirs-first, case-insensitive, honors a
  `show_hidden` flag). `Kind` classification by dir/symlink/exec/extension
  drives icons and colors in the UI. No ratatui or app state here.
- `src/app.rs` — all mutable state (`App`) and every action: navigation,
  clipboard (`ClipMode` copy/cut), and file ops (create/rename/delete/paste).
  `Prompt` enumerates the modal input states. `App` never touches ratatui or
  reads key events — it exposes methods the event loop calls. File-op helpers
  (`copy_recursive`, `unique_dest`, `remove_path`) and all unit tests live at
  the bottom of this file.
- `src/ui.rs` — pure rendering. `draw` takes `&App` immutably and paints the
  header / three miller columns (parent, current, preview) / status bar. Reads
  no input and mutates nothing.
- `src/main.rs` — terminal setup/teardown, the event loop, and key dispatch
  (`handle_normal_key` vs `handle_prompt_key` depending on `app.prompt`).
  `open_file` suspends the TUI to run `$EDITOR`/platform opener, then re-enters
  the alternate screen.

Key data-flow rule: input → `main.rs` mutates `App` → `ui.rs` renders `App`.
Keep `App` free of rendering concerns and `ui.rs` free of state mutation.

## Conventions

- The preview pane calls `fs::read_dir` on the highlighted directory every
  frame — cheap for now, but note it if adding heavier per-frame work.
- Unix-specific fields/methods (`mode`, `perms_str`, exec classification) are
  behind `#[cfg(unix)]` with non-unix fallbacks; preserve both arms.
- Tests use unique temp dirs under `std::env::temp_dir()` and clean up after
  themselves; there is no test framework beyond `cargo test`.
- Icons are plain Unicode (not nerd-font glyphs) so they render in any terminal.
