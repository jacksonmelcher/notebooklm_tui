use crate::app::{App, ChatRole, Focus, Mode};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::canvas::{Canvas, Points};
use ratatui::widgets::{Block, BorderType, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;
use tui_markdown::{from_str_with_options, Options, StyleSheet};

// ── Palette ──────────────────────────────────────────────────────────────────

const AMBER: Color = Color::Rgb(255, 176, 0);
const AMBER_DIM: Color = Color::Rgb(140, 100, 0);
const STONE: Color = Color::Rgb(120, 120, 120);
const STONE_DARK: Color = Color::Rgb(60, 60, 60);
const BONE: Color = Color::Rgb(200, 200, 200);
const VOID: Color = Color::Rgb(10, 10, 10);
const CODE_BG: Color = Color::Rgb(20, 20, 20);

// ── Markdown post-processing ─────────────────────────────────────────────────

/// Strip heading markers (`# `, `## `, etc.) and code fences from tui-markdown output.
fn clean_markdown_lines(text: Text<'_>) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    for line in text.lines {
        // Detect code fences: lines whose only text content is ```<lang> or ```
        let full_text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        let trimmed = full_text.trim();
        if trimmed == "```"
            || trimmed.starts_with("```") && !trimmed.contains(' ') && trimmed.len() < 20
        {
            // Skip code fence lines entirely
            continue;
        }

        // Detect heading markers: first span is "# ", "## ", etc.
        if let Some(first) = line.spans.first() {
            let content = first.content.as_ref();
            let is_heading_prefix = content.len() >= 2
                && content.bytes().all(|b| b == b'#' || b == b' ')
                && content.starts_with('#')
                && content.ends_with(' ');
            if is_heading_prefix && line.spans.len() > 1 {
                // Remove the heading prefix span, keep the style on the line
                let mut cleaned = Line::from(line.spans[1..].to_vec());
                cleaned.style = line.style;
                cleaned.alignment = line.alignment;
                out.push(cleaned);
                continue;
            }
        }

        out.push(line);
    }
    out
}

// ── Oracle StyleSheet for markdown rendering ─────────────────────────────────

#[derive(Debug, Clone)]
struct OracleStyleSheet;

impl StyleSheet for OracleStyleSheet {
    fn heading(&self, level: u8) -> Style {
        match level {
            1 => Style::default().fg(AMBER).add_modifier(Modifier::BOLD),
            2 => Style::default()
                .fg(AMBER)
                .add_modifier(Modifier::BOLD | Modifier::DIM),
            3 => Style::default()
                .fg(BONE)
                .add_modifier(Modifier::BOLD | Modifier::ITALIC),
            _ => Style::default().fg(STONE).add_modifier(Modifier::ITALIC),
        }
    }

    fn code(&self) -> Style {
        Style::default().fg(AMBER_DIM).bg(CODE_BG)
    }

    fn link(&self) -> Style {
        Style::default()
            .fg(AMBER)
            .add_modifier(Modifier::UNDERLINED)
    }

    fn blockquote(&self) -> Style {
        Style::default().fg(STONE).add_modifier(Modifier::ITALIC)
    }

    fn heading_meta(&self) -> Style {
        Style::default().add_modifier(Modifier::DIM)
    }

    fn metadata_block(&self) -> Style {
        Style::default().fg(STONE_DARK)
    }
}

// ── Waveform ─────────────────────────────────────────────────────────────────

const WAVEFORM_HEIGHT: u16 = 3;

/// Generate waveform sample points based on app state.
/// Returns (x, y) pairs in canvas coordinate space.
fn waveform_points(width: f64, frame: usize, mode: &Mode, is_streaming: bool) -> Vec<(f64, f64)> {
    let samples = (width * 2.0) as usize;
    if is_streaming {
        // Streaming: jittery, rapid waveform
        (0..samples)
            .map(|i| {
                let x = i as f64 * width / samples as f64;
                let t = frame as f64 * 0.2;
                let jitter = ((frame.wrapping_mul(31).wrapping_add(i * 7)) % 100) as f64 / 100.0;
                let y = (x * 0.5 + t).sin() * 0.6
                    + (x * 1.3 + t * 2.1).sin() * 0.3
                    + (jitter - 0.5) * 0.5;
                (x, y)
            })
            .collect()
    } else {
        match mode {
            Mode::Loading { .. } => {
                // Slow rolling sine for embedding
                (0..samples)
                    .map(|i| {
                        let x = i as f64 * width / samples as f64;
                        let t = frame as f64 * 0.08;
                        let y = (x * 0.3 + t).sin() * 0.8 + (x * 0.7 + t * 1.3).sin() * 0.4;
                        (x, y)
                    })
                    .collect()
            }
            _ => {
                // Idle: flatline with subtle noise
                (0..samples)
                    .map(|i| {
                        let x = i as f64 * width / samples as f64;
                        let noise =
                            ((frame.wrapping_mul(7).wrapping_add(i * 13)) % 100) as f64 / 100.0;
                        let y = (noise - 0.5) * 0.1;
                        (x, y)
                    })
                    .collect()
            }
        }
    }
}

// ── Main render ──────────────────────────────────────────────────────────────

pub fn render(frame: &mut Frame, app: &App) {
    // Clear to void
    let area = frame.area();
    let bg = Block::default().style(Style::default().bg(VOID));
    frame.render_widget(bg, area);

    let panels =
        Layout::horizontal([Constraint::Percentage(20), Constraint::Percentage(80)]).split(area);

    render_sidebar(frame, app, panels[0]);
    render_chat(frame, app, panels[1]);
}

// ── Sidebar ──────────────────────────────────────────────────────────────────

fn render_sidebar(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Focus::Sidebar;
    let border_color = if focused { STONE } else { STONE_DARK };

    // Reserve space for waveform at bottom
    // Waveform always shown at bottom
    let sections = if matches!(app.mode, Mode::AddingDocument { .. }) {
        Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(3),
            Constraint::Length(WAVEFORM_HEIGHT),
        ])
        .split(area)
    } else if matches!(app.mode, Mode::Loading { .. }) {
        Layout::vertical([Constraint::Min(1), Constraint::Length(WAVEFORM_HEIGHT)]).split(area)
    } else {
        Layout::vertical([Constraint::Min(1), Constraint::Length(WAVEFORM_HEIGHT)]).split(area)
    };

    // ── Document list ──
    let items: Vec<ListItem> = app
        .documents
        .iter()
        .enumerate()
        .map(|(i, doc)| {
            let selected = i == app.selected_index;
            let (gutter, name_style) = if selected {
                (
                    Span::styled("▎", Style::default().fg(AMBER)),
                    Style::default().fg(BONE),
                )
            } else {
                (
                    Span::styled(" ", Style::default()),
                    Style::default().fg(STONE).add_modifier(Modifier::DIM),
                )
            };
            ListItem::new(Line::from(vec![
                gutter,
                Span::styled(&doc.name, name_style),
            ]))
        })
        .collect();

    let title_style = Style::default().fg(STONE).add_modifier(Modifier::DIM);
    let sidebar = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::QuadrantOutside)
                .border_style(Style::default().fg(border_color))
                .title(Span::styled(" Documents ", title_style)),
        )
        .highlight_style(Style::default()); // no bg highlight -- gutter handles it

    let mut list_state = ListState::default();
    list_state.select(Some(app.selected_index));

    let list_area = sections[0];

    match &app.mode {
        Mode::AddingDocument { input } => {
            frame.render_stateful_widget(sidebar, list_area, &mut list_state);

            // Input bar for file path
            let input_bar = Paragraph::new(Line::from(vec![
                Span::styled("▎", Style::default().fg(AMBER)),
                Span::styled(input.as_str(), Style::default().fg(BONE)),
            ]))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::QuadrantOutside)
                    .border_style(Style::default().fg(AMBER_DIM))
                    .title(Span::styled(
                        " path ",
                        Style::default().fg(AMBER).add_modifier(Modifier::DIM),
                    )),
            );
            frame.render_widget(input_bar, sections[1]);

            frame.set_cursor_position((
                sections[1].x + input.len() as u16 + 2, // +1 border +1 gutter
                sections[1].y + 1,
            ));

            // Waveform
            render_waveform(frame, app, sections[2]);
        }
        _ => {
            frame.render_stateful_widget(sidebar, list_area, &mut list_state);
            // Waveform
            render_waveform(frame, app, sections[1]);
        }
    }
}

// ── Waveform visualizer ──────────────────────────────────────────────────────

fn render_waveform(frame: &mut Frame, app: &App, area: Rect) {
    if area.width < 4 || area.height < 1 {
        return;
    }

    let w = area.width as f64;
    let points = waveform_points(w, app.spinner_frame, &app.mode, app.is_streaming);

    let color = if app.is_streaming {
        AMBER
    } else {
        match &app.mode {
            Mode::Loading { .. } => AMBER,
            _ => STONE_DARK,
        }
    };

    let canvas = Canvas::default()
        .block(Block::default().style(Style::default().bg(VOID)))
        .background_color(VOID)
        .x_bounds([0.0, w])
        .y_bounds([-1.5, 1.5])
        .marker(symbols::Marker::Braille)
        .paint(move |ctx| {
            let coords: Vec<(f64, f64)> = points.clone();
            ctx.draw(&Points {
                coords: &coords,
                color,
            });
        });

    frame.render_widget(canvas, area);
}

// ── Chat panel ───────────────────────────────────────────────────────────────

fn render_chat(frame: &mut Frame, app: &App, area: Rect) {
    // Auto-grow input: 1 to 5 lines, +1 for the gutter line itself (no border)
    let raw_lines = if app.chat_input.is_empty() {
        1
    } else {
        app.chat_input.lines().count().max(1)
    };
    let input_height = (raw_lines as u16).min(5) + 1; // +1 padding row above text

    let sections =
        Layout::vertical([Constraint::Min(1), Constraint::Length(input_height)]).split(area);

    render_chat_messages(frame, app, sections[0]);
    render_chat_input(frame, app, sections[1]);
}

// ── Chat messages ────────────────────────────────────────────────────────────

fn render_chat_messages(frame: &mut Frame, app: &App, area: Rect) {
    let chat_width = area.width as usize;
    let mut lines: Vec<Line> = Vec::new();

    if app.chat_messages.is_empty() {
        // Empty state -- subtle prompt
        lines.push(Line::from(""));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "ask the oracle",
            Style::default()
                .fg(STONE_DARK)
                .add_modifier(Modifier::ITALIC),
        )));
    } else {
        for msg in &app.chat_messages {
            match msg.role {
                ChatRole::User => {
                    // Thin rule
                    let rule_width = chat_width.saturating_sub(4).min(40);
                    let rule: String = "─".repeat(rule_width);
                    lines.push(
                        Line::from(Span::styled(rule, Style::default().fg(STONE_DARK)))
                            .alignment(Alignment::Right),
                    );

                    // Label
                    lines.push(
                        Line::from(Span::styled(
                            "you ",
                            Style::default()
                                .fg(STONE)
                                .add_modifier(Modifier::DIM | Modifier::ITALIC),
                        ))
                        .alignment(Alignment::Right),
                    );

                    // Content -- right-aligned, dim
                    for line in msg.content.lines() {
                        lines.push(
                            Line::from(Span::styled(
                                format!("{} ", line),
                                Style::default().fg(STONE),
                            ))
                            .alignment(Alignment::Right),
                        );
                    }
                    lines.push(Line::from(""));
                }
                ChatRole::Assistant => {
                    // Parse markdown, clean up markers, prepend amber gutter
                    let options = Options::new(OracleStyleSheet);
                    let styled = from_str_with_options(&msg.content, &options);
                    let cleaned = clean_markdown_lines(styled);
                    for md_line in cleaned {
                        let mut spans = vec![Span::styled("▎ ", Style::default().fg(AMBER))];
                        spans.extend(md_line.spans);
                        let mut final_line = Line::from(spans);
                        final_line.style = md_line.style;
                        lines.push(final_line);
                    }
                    lines.push(Line::from(""));
                }
            }
        }
    }

    let text = Text::from(lines);
    let total_lines = text.height();
    let visible_height = area.height as usize;

    let max_scroll = total_lines.saturating_sub(visible_height);
    let scroll = if app.chat_scroll == usize::MAX {
        max_scroll
    } else {
        app.chat_scroll.min(max_scroll)
    };

    // No border -- open space
    let messages = Paragraph::new(text)
        .wrap(Wrap { trim: false })
        .scroll((scroll as u16, 0))
        .style(Style::default().bg(VOID));

    frame.render_widget(messages, area);
}

// ── Chat input ───────────────────────────────────────────────────────────────

fn render_chat_input(frame: &mut Frame, app: &App, area: Rect) {
    let active = app.chat_input_mode && app.focus == Focus::Chat;
    let gutter_color = if active { AMBER } else { STONE_DARK };

    let mut input_lines: Vec<Line> = Vec::new();

    if app.chat_input.is_empty() && !active {
        // Placeholder
        input_lines.push(Line::from(vec![
            Span::styled("▎ ", Style::default().fg(gutter_color)),
            Span::styled(
                "ask...",
                Style::default()
                    .fg(STONE_DARK)
                    .add_modifier(Modifier::DIM | Modifier::ITALIC),
            ),
        ]));
    } else {
        let content = if app.chat_input.is_empty() {
            // Active but empty -- just show gutter + cursor position
            vec![""]
        } else {
            app.chat_input.lines().collect()
        };

        for line in &content {
            input_lines.push(Line::from(vec![
                Span::styled("▎ ", Style::default().fg(gutter_color)),
                Span::styled(
                    line.to_string(),
                    Style::default().fg(if active { BONE } else { STONE }),
                ),
            ]));
        }
    }

    let input = Paragraph::new(Text::from(input_lines)).style(Style::default().bg(VOID));

    frame.render_widget(input, area);

    // Cursor
    if active {
        let last_line = app.chat_input.lines().last().unwrap_or("");
        let cursor_y = app.chat_input.lines().count().max(1) - 1;
        frame.set_cursor_position((
            area.x + last_line.len() as u16 + 2, // +2 for "▎ " gutter
            area.y + cursor_y as u16,
        ));
    }
}
