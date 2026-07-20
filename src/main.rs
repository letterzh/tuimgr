//! tuimgr — a fast, good-looking terminal file manager.
//!
//! Layout is a ranger/lf-style three-pane miller-column view. Keys are
//! vim-flavored; see `help_text` or the README for the full list.

mod app;
mod fs;
mod ui;

use std::io;
use std::path::PathBuf;
use std::process::Command;

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::prelude::CrosstermBackend;
use ratatui::Terminal;

use app::{App, ClipMode, Prompt};

fn main() -> io::Result<()> {
    let start = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let start = start.canonicalize().unwrap_or(start);

    let mut app = App::new(start)?;
    let mut terminal = setup_terminal()?;

    let result = run(&mut terminal, &mut app);

    restore_terminal(&mut terminal)?;
    result
}

type Tty = Terminal<CrosstermBackend<io::Stdout>>;

fn setup_terminal() -> io::Result<Tty> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    Terminal::new(CrosstermBackend::new(stdout))
}

fn restore_terminal(terminal: &mut Tty) -> io::Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()
}

fn run(terminal: &mut Tty, app: &mut App) -> io::Result<()> {
    while !app.should_quit {
        terminal.draw(|f| ui::draw(f, app))?;

        let Event::Key(key) = event::read()? else {
            continue;
        };
        // crossterm reports press and release on some platforms; act on press.
        if key.kind == KeyEventKind::Release {
            continue;
        }

        if app.prompt.is_some() {
            handle_prompt_key(app, key.code);
        } else {
            handle_normal_key(terminal, app, key.code, key.modifiers)?;
        }
    }
    Ok(())
}

/// Key handling while an input prompt is active.
fn handle_prompt_key(app: &mut App, code: KeyCode) {
    match code {
        KeyCode::Esc => {
            app.prompt = None;
            app.input.clear();
        }
        KeyCode::Enter => {
            let input = std::mem::take(&mut app.input);
            match app.prompt.take() {
                Some(Prompt::NewFile) => app.create_file(input.trim()),
                Some(Prompt::NewDir) => app.create_dir(input.trim()),
                Some(Prompt::Rename) => app.rename_selected(input.trim()),
                Some(Prompt::Filter) => {
                    app.filter = input.trim().to_string();
                    app.selected = 0;
                    app.reload();
                }
                // Delete confirmation is handled on the `y` char below, but
                // Enter cancels it cleanly.
                Some(Prompt::Delete) | None => {}
            }
        }
        KeyCode::Char(c) => {
            // Delete is a yes/no confirmation, not free text.
            if matches!(app.prompt, Some(Prompt::Delete)) {
                if c == 'y' || c == 'Y' {
                    app.delete_selected();
                }
                app.prompt = None;
                app.input.clear();
            } else {
                app.input.push(c);
            }
        }
        KeyCode::Backspace => {
            app.input.pop();
        }
        _ => {}
    }
}

/// Key handling in normal navigation mode.
fn handle_normal_key(
    terminal: &mut Tty,
    app: &mut App,
    code: KeyCode,
    mods: KeyModifiers,
) -> io::Result<()> {
    match code {
        KeyCode::Char('q') | KeyCode::Esc => app.should_quit = true,

        // movement
        KeyCode::Char('j') | KeyCode::Down => app.move_down(),
        KeyCode::Char('k') | KeyCode::Up => app.move_up(),
        KeyCode::Char('g') | KeyCode::Home => app.move_top(),
        KeyCode::Char('G') | KeyCode::End => app.move_bottom(),
        KeyCode::Char('d') if mods.contains(KeyModifiers::CONTROL) => app.page(10),
        KeyCode::Char('u') if mods.contains(KeyModifiers::CONTROL) => app.page(-10),
        KeyCode::PageDown => app.page(10),
        KeyCode::PageUp => app.page(-10),

        // directory traversal
        KeyCode::Char('h') | KeyCode::Left => app.go_parent(),
        KeyCode::Char('l') | KeyCode::Right | KeyCode::Enter => {
            if let Some(file) = app.enter() {
                open_file(terminal, app, &file)?;
            }
        }
        KeyCode::Char('~') => app.go_home(),

        // view toggles
        KeyCode::Char('.') => app.toggle_hidden(),
        KeyCode::Char('/') => {
            app.prompt = Some(Prompt::Filter);
            app.input = app.filter.clone();
        }

        // clipboard / file operations
        KeyCode::Char('y') => app.yank(ClipMode::Copy),
        KeyCode::Char('x') => app.yank(ClipMode::Cut),
        KeyCode::Char('p') => app.paste(),
        KeyCode::Char('a') => {
            app.prompt = Some(Prompt::NewFile);
            app.input.clear();
        }
        KeyCode::Char('A') => {
            app.prompt = Some(Prompt::NewDir);
            app.input.clear();
        }
        KeyCode::Char('r') => {
            if let Some(cur) = app.current() {
                app.input = cur.name.clone();
                app.prompt = Some(Prompt::Rename);
            }
        }
        KeyCode::Char('D') if app.current().is_some() => {
            app.prompt = Some(Prompt::Delete);
            app.input.clear();
        }

        _ => {}
    }
    Ok(())
}

/// Open a file with `$EDITOR` (falling back to a sensible opener), suspending
/// the TUI while the child process runs.
fn open_file(terminal: &mut Tty, app: &mut App, path: &std::path::Path) -> io::Result<()> {
    restore_terminal(terminal)?;

    let status = if let Some(editor) = std::env::var_os("EDITOR") {
        Command::new(editor).arg(path).status()
    } else {
        // Best-effort platform opener.
        #[cfg(target_os = "macos")]
        {
            Command::new("open").arg(path).status()
        }
        #[cfg(not(target_os = "macos"))]
        {
            Command::new("xdg-open").arg(path).status()
        }
    };

    if let Err(e) = status {
        app.message = format!("open failed: {e}");
    }

    // Re-enter the alternate screen and force a full redraw.
    enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen)?;
    terminal.clear()?;
    Ok(())
}
