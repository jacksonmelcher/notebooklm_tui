use crate::app::{App, Mode};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Style};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph};
use ratatui::Frame;

const SPINNER: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

pub fn render(frame: &mut Frame, app: &App) {
    let chunks = Layout::horizontal([Constraint::Percentage(30), Constraint::Percentage(70)])
        .split(frame.area());

    let items: Vec<ListItem> = app
        .documents
        .iter()
        .map(|doc| ListItem::new(doc.name.as_str()))
        .collect();

    let sidebar = List::new(items)
        .block(Block::bordered().title("Documents"))
        .highlight_style(Style::default().bg(Color::DarkGray));
    let chat = Block::bordered().title("Chat");

    // ListState tracks which item is selected
    let mut list_state = ListState::default();
    list_state.select(Some(app.selected_index));

    match &app.mode {
        Mode::AddingDocument { input } => {
            let sidebar_chunks =
                Layout::vertical([Constraint::Min(1), Constraint::Length(3)]).split(chunks[0]);
            frame.render_stateful_widget(sidebar, sidebar_chunks[0], &mut list_state);
            let input_bar =
                Paragraph::new(input.as_str()).block(Block::bordered().title("File path:"));
            frame.render_widget(input_bar, sidebar_chunks[1]);

            // Place cursor at end of input text (+1 for border on each axis)
            frame.set_cursor_position((
                sidebar_chunks[1].x + input.len() as u16 + 1,
                sidebar_chunks[1].y + 1,
            ));
        }
        Mode::Loading { message } => {
            let sidebar_chunks =
                Layout::vertical([Constraint::Min(1), Constraint::Length(3)]).split(chunks[0]);
            frame.render_stateful_widget(sidebar, sidebar_chunks[0], &mut list_state);

            let spinner_char = SPINNER[app.spinner_frame / 5 % SPINNER.len()];
            let spinner_text = format!(" {} {}", spinner_char, message);
            let spinner_bar = Paragraph::new(spinner_text)
                .style(Style::default().fg(Color::Yellow))
                .block(Block::bordered());
            frame.render_widget(spinner_bar, sidebar_chunks[1]);
        }
        Mode::Normal => {
            frame.render_stateful_widget(sidebar, chunks[0], &mut list_state);
        }
    }
    frame.render_widget(chat, chunks[1]);
}
