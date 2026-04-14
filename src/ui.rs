use crate::app::{App, ChatRole, Focus, Mode};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

const SPINNER: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

pub fn render(frame: &mut Frame, app: &App) {
    let chunks = Layout::horizontal([Constraint::Percentage(30), Constraint::Percentage(70)])
        .split(frame.area());

    render_sidebar(frame, app, chunks[0]);
    render_chat(frame, app, chunks[1]);
}

fn render_sidebar(frame: &mut Frame, app: &App, area: ratatui::layout::Rect) {
    let items: Vec<ListItem> = app
        .documents
        .iter()
        .map(|doc| ListItem::new(doc.name.as_str()))
        .collect();

    let sidebar = List::new(items)
        .block(Block::bordered().title("Documents"))
        .highlight_style(Style::default().bg(Color::DarkGray));

    let mut list_state = ListState::default();
    list_state.select(Some(app.selected_index));

    match &app.mode {
        Mode::AddingDocument { input } => {
            let sidebar_chunks =
                Layout::vertical([Constraint::Min(1), Constraint::Length(3)]).split(area);
            frame.render_stateful_widget(sidebar, sidebar_chunks[0], &mut list_state);
            let input_bar =
                Paragraph::new(input.as_str()).block(Block::bordered().title("File path:"));
            frame.render_widget(input_bar, sidebar_chunks[1]);

            frame.set_cursor_position((
                sidebar_chunks[1].x + input.len() as u16 + 1,
                sidebar_chunks[1].y + 1,
            ));
        }
        Mode::Loading { message } => {
            let sidebar_chunks =
                Layout::vertical([Constraint::Min(1), Constraint::Length(3)]).split(area);
            frame.render_stateful_widget(sidebar, sidebar_chunks[0], &mut list_state);

            let spinner_char = SPINNER[app.spinner_frame / 5 % SPINNER.len()];
            let spinner_text = format!(" {} {}", spinner_char, message);
            let spinner_bar = Paragraph::new(spinner_text)
                .style(Style::default().fg(Color::Yellow))
                .block(Block::bordered());
            frame.render_widget(spinner_bar, sidebar_chunks[1]);
        }
        Mode::Normal => {
            frame.render_stateful_widget(sidebar, area, &mut list_state);
        }
    }
}

fn render_chat(frame: &mut Frame, app: &App, area: ratatui::layout::Rect) {
    // Calculate input height: auto-grow from 1 to 5 lines
    let input_line_count = app.chat_input.lines().count().max(1).min(5);
    let input_height = input_line_count as u16 + 2; // +2 for border

    let chat_chunks =
        Layout::vertical([Constraint::Min(1), Constraint::Length(input_height)]).split(area);

    // -- Message history --
    render_chat_messages(frame, app, chat_chunks[0]);

    // -- Input area --
    render_chat_input(frame, app, chat_chunks[1]);
}

fn render_chat_messages(frame: &mut Frame, app: &App, area: ratatui::layout::Rect) {
    let mut lines: Vec<Line> = Vec::new();

    for msg in &app.chat_messages {
        match msg.role {
            ChatRole::User => {
                lines.push(Line::from(Span::styled(
                    "you",
                    Style::default()
                        .fg(Color::DarkGray)
                        .add_modifier(Modifier::DIM),
                )));
                for line in msg.content.lines() {
                    lines.push(Line::from(Span::styled(
                        format!("  {}", line),
                        Style::default().fg(Color::White),
                    )));
                }
                lines.push(Line::from(""));
            }
            ChatRole::Assistant => {
                lines.push(Line::from(Span::styled(
                    "oracle",
                    Style::default()
                        .fg(Color::DarkGray)
                        .add_modifier(Modifier::DIM),
                )));
                for line in msg.content.lines() {
                    lines.push(Line::from(Span::styled(
                        format!("  {}", line),
                        Style::default().fg(Color::Gray),
                    )));
                }
                lines.push(Line::from(""));
            }
        }
    }

    let text = Text::from(lines);
    let total_lines = text.height();
    let visible_height = area.height as usize;

    // Clamp scroll: if MAX, jump to bottom
    let max_scroll = total_lines.saturating_sub(visible_height);
    let scroll = if app.chat_scroll == usize::MAX {
        max_scroll
    } else {
        app.chat_scroll.min(max_scroll)
    };

    let messages = Paragraph::new(text)
        .wrap(Wrap { trim: false })
        .scroll((scroll as u16, 0))
        .block(Block::bordered().title("Chat"));

    frame.render_widget(messages, area);
}

fn render_chat_input(frame: &mut Frame, app: &App, area: ratatui::layout::Rect) {
    let display_text = if app.chat_input.is_empty() && !app.chat_input_mode {
        Text::from(Span::styled(
            "ask...",
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::DIM),
        ))
    } else {
        Text::from(app.chat_input.as_str())
    };

    let input_style = if app.chat_input_mode {
        Style::default().fg(Color::White)
    } else {
        Style::default().fg(Color::Gray)
    };

    let input = Paragraph::new(display_text)
        .style(input_style)
        .block(Block::bordered());

    frame.render_widget(input, area);

    // Place cursor when in input mode
    if app.chat_input_mode && app.focus == Focus::Chat {
        let last_line = app.chat_input.lines().last().unwrap_or("");
        let cursor_y = app.chat_input.lines().count().max(1) - 1;
        frame.set_cursor_position((
            area.x + last_line.len() as u16 + 1,
            area.y + cursor_y as u16 + 1,
        ));
    }
}
