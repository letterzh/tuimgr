//! Rendering: a three-pane miller-column layout with a header and status bar.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph};
use ratatui::Frame;

use crate::app::{App, ClipMode, Prompt};
use crate::fs::{self, Entry, Kind};

/// Accent color used for borders and highlights.
const ACCENT: Color = Color::Rgb(137, 180, 250); // soft blue

pub fn draw(f: &mut Frame, app: &App) {
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // header (path)
            Constraint::Min(1),    // columns
            Constraint::Length(1), // status bar
        ])
        .split(f.area());

    draw_header(f, app, root[0]);
    draw_columns(f, app, root[1]);
    draw_status(f, app, root[2]);
}

fn draw_header(f: &mut Frame, app: &App, area: Rect) {
    let cwd = app.cwd.display().to_string();
    let name = app.current().map(|e| e.name.as_str()).unwrap_or("");

    let mut spans = vec![
        Span::styled(" ", Style::default()),
        Span::styled(cwd.clone(), Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
    ];
    if !cwd.ends_with('/') {
        spans.push(Span::styled("/", Style::default().fg(Color::DarkGray)));
    }
    spans.push(Span::styled(
        name,
        Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
    ));

    let header = Paragraph::new(Line::from(spans))
        .style(Style::default().bg(Color::Rgb(30, 30, 46)));
    f.render_widget(header, area);
}

fn draw_columns(f: &mut Frame, app: &App, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(20), // parent
            Constraint::Percentage(40), // current
            Constraint::Percentage(40), // preview
        ])
        .split(area);

    draw_parent(f, app, cols[0]);
    draw_current(f, app, cols[1]);
    draw_preview(f, app, cols[2]);
}

/// Left column: a read-only listing of the parent directory.
fn draw_parent(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let parent = match app.cwd.parent() {
        Some(p) => p,
        None => {
            f.render_widget(block, area);
            return;
        }
    };

    let entries = fs::read_dir(parent, app.show_hidden).unwrap_or_default();
    let here = app.cwd.file_name().map(|n| n.to_string_lossy().into_owned());
    let mut state = ListState::default();
    if let Some(name) = &here {
        state.select(entries.iter().position(|e| &e.name == name));
    }

    let items: Vec<ListItem> = entries.iter().map(|e| entry_item(e, false)).collect();
    let list = List::new(items).block(block).highlight_style(
        Style::default()
            .bg(Color::Rgb(49, 50, 68))
            .add_modifier(Modifier::BOLD),
    );
    f.render_stateful_widget(list, area, &mut state);
}

/// Middle column: the active listing with the cursor.
fn draw_current(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT));

    if app.entries.is_empty() {
        let empty = Paragraph::new(Line::from(Span::styled(
            " (empty)",
            Style::default().fg(Color::DarkGray).add_modifier(Modifier::ITALIC),
        )))
        .block(block);
        f.render_widget(empty, area);
        return;
    }

    let items: Vec<ListItem> = app.entries.iter().map(|e| entry_item(e, true)).collect();
    let mut state = ListState::default();
    state.select(Some(app.selected));

    let list = List::new(items).block(block).highlight_style(
        Style::default()
            .bg(ACCENT)
            .fg(Color::Black)
            .add_modifier(Modifier::BOLD),
    );
    f.render_stateful_widget(list, area, &mut state);
}

/// Right column: directory listing or a text peek of the selected file.
fn draw_preview(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let Some(entry) = app.current() else {
        f.render_widget(block, area);
        return;
    };

    if entry.is_dir {
        let entries = fs::read_dir(&entry.path, app.show_hidden).unwrap_or_default();
        if entries.is_empty() {
            let empty = Paragraph::new(Line::from(Span::styled(
                " (empty)",
                Style::default().fg(Color::DarkGray).add_modifier(Modifier::ITALIC),
            )))
            .block(block);
            f.render_widget(empty, area);
            return;
        }
        let items: Vec<ListItem> = entries.iter().map(|e| entry_item(e, false)).collect();
        let list = List::new(items).block(block);
        f.render_widget(list, area);
    } else {
        // Header line with permissions + size, then a text peek of the file.
        let mut text = vec![Line::from(vec![
            Span::styled(
                entry.perms_str(),
                Style::default().fg(Color::Rgb(166, 227, 161)),
            ),
            Span::styled(
                format!("  {}", entry.size_str()),
                Style::default().fg(Color::Rgb(249, 226, 175)),
            ),
        ])];
        text.push(info_line("────────"));
        text.extend(file_preview(entry, area.height.saturating_sub(4) as usize));
        let para = Paragraph::new(text).block(block);
        f.render_widget(para, area);
    }
}

/// Read up to `max_lines` of a file for the preview pane, guarding against
/// binary content and huge files.
fn file_preview(entry: &Entry, max_lines: usize) -> Vec<Line<'static>> {
    use std::io::{BufRead, BufReader};

    // Avoid slurping enormous files into the preview.
    if entry.size > 1024 * 1024 {
        return vec![info_line("(file too large to preview)")];
    }

    let file = match std::fs::File::open(&entry.path) {
        Ok(f) => f,
        Err(e) => return vec![info_line(&format!("(cannot open: {e})"))],
    };

    let mut reader = BufReader::new(file);
    let mut lines = Vec::new();
    let mut buf = Vec::new();

    for _ in 0..max_lines {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {
                if buf.contains(&0) {
                    return vec![info_line("(binary file)")];
                }
                let s = String::from_utf8_lossy(&buf);
                lines.push(Line::from(s.trim_end_matches(['\n', '\r']).to_string()));
            }
            Err(_) => break,
        }
    }

    if lines.is_empty() {
        lines.push(info_line("(empty file)"));
    }
    lines
}

fn info_line(text: &str) -> Line<'static> {
    Line::from(Span::styled(
        text.to_string(),
        Style::default().fg(Color::DarkGray).add_modifier(Modifier::ITALIC),
    ))
}

/// Build a styled list row for an entry. When `detailed`, append the size.
fn entry_item(e: &Entry, detailed: bool) -> ListItem<'static> {
    let (icon, color) = decorate(e.kind);
    let name_style = Style::default().fg(color);
    let name_style = if e.is_dir {
        name_style.add_modifier(Modifier::BOLD)
    } else {
        name_style
    };

    let mut spans = vec![
        Span::styled(format!(" {icon} "), Style::default().fg(color)),
        Span::styled(e.name.clone(), name_style),
    ];

    if detailed {
        let size = e.size_str();
        spans.push(Span::styled(
            format!("  {size}"),
            Style::default().fg(Color::DarkGray),
        ));
    }

    ListItem::new(Line::from(spans))
}

/// Map an entry kind to an icon glyph and a color.
fn decorate(kind: Kind) -> (char, Color) {
    match kind {
        Kind::Dir => ('▸', Color::Rgb(137, 180, 250)),     // blue
        Kind::Symlink => ('↩', Color::Rgb(148, 226, 213)), // teal
        Kind::Exec => ('★', Color::Rgb(166, 227, 161)),    // green
        Kind::Image => ('◆', Color::Rgb(245, 194, 231)),   // pink
        Kind::Video => ('▶', Color::Rgb(203, 166, 247)),   // mauve
        Kind::Audio => ('♪', Color::Rgb(250, 179, 135)),   // peach
        Kind::Archive => ('▤', Color::Rgb(243, 139, 168)), // red
        Kind::Code => ('◇', Color::Rgb(249, 226, 175)),    // yellow
        Kind::Doc => ('▪', Color::Rgb(186, 194, 222)),     // subtext
        Kind::File => ('·', Color::Rgb(205, 214, 244)),    // text
    }
}

fn draw_status(f: &mut Frame, app: &App, area: Rect) {
    // An active prompt takes over the status line for input.
    if let Some(prompt) = &app.prompt {
        let label = match prompt {
            Prompt::NewFile => "new file: ",
            Prompt::NewDir => "new dir: ",
            Prompt::Rename => "rename: ",
            Prompt::Delete => "delete? (y/n): ",
            Prompt::Filter => "filter: ",
        };
        let line = Line::from(vec![
            Span::styled(
                format!(" {label}"),
                Style::default().fg(Color::Black).bg(Color::Rgb(250, 179, 135)),
            ),
            Span::styled(
                app.input.clone(),
                Style::default().fg(Color::White).bg(Color::Rgb(49, 50, 68)),
            ),
            Span::styled("█", Style::default().fg(ACCENT).bg(Color::Rgb(49, 50, 68))),
        ]);
        f.render_widget(
            Paragraph::new(line).style(Style::default().bg(Color::Rgb(49, 50, 68))),
            area,
        );
        return;
    }

    // Otherwise: position counter, flags, and the last message.
    let count = if app.entries.is_empty() {
        "0/0".to_string()
    } else {
        format!("{}/{}", app.selected + 1, app.entries.len())
    };

    let mut left = vec![
        Span::styled(
            format!(" {count} "),
            Style::default().fg(Color::Black).bg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
    ];

    if app.show_hidden {
        left.push(Span::styled("[.] ", Style::default().fg(Color::Rgb(166, 227, 161))));
    }
    if !app.filter.is_empty() {
        left.push(Span::styled(
            format!("[/{}] ", app.filter),
            Style::default().fg(Color::Rgb(249, 226, 175)),
        ));
    }
    if let Some((path, mode)) = &app.clipboard {
        let verb = match mode {
            ClipMode::Copy => "copy",
            ClipMode::Cut => "cut",
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        left.push(Span::styled(
            format!("[{verb}: {name}] "),
            Style::default().fg(Color::Rgb(203, 166, 247)),
        ));
    }

    left.push(Span::styled(
        app.message.clone(),
        Style::default().fg(Color::Gray),
    ));

    f.render_widget(
        Paragraph::new(Line::from(left)).style(Style::default().bg(Color::Rgb(30, 30, 46))),
        area,
    );
}
