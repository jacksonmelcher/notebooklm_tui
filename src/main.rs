use std::io::stdout;

use app::App;
use tracing_subscriber::fmt::format::FmtSpan;
use crossterm::{
    event::{self, KeyboardEnhancementFlags, PushKeyboardEnhancementFlags, PopKeyboardEnhancementFlags},
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
    ExecutableCommand,
};
use ratatui::{prelude::CrosstermBackend, Terminal};

mod app;
mod chat;
mod db;
mod document;
mod embedding;
mod processing;
mod search;
mod ui;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();

    // Set up file-based logging (can't use stdout — ratatui owns it)
    let log_file = std::fs::File::create("openbooklm.log")?;
    tracing_subscriber::fmt()
        .with_writer(log_file)
        .with_max_level(tracing::Level::DEBUG)
        .with_span_events(FmtSpan::CLOSE)
        .with_ansi(false)
        .init();

    tracing::info!("Starting openbooklm");

    terminal::enable_raw_mode()?;
    stdout().execute(EnterAlternateScreen)?;
    stdout().execute(PushKeyboardEnhancementFlags(
        KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
            | KeyboardEnhancementFlags::REPORT_EVENT_TYPES,
    ))?;

    let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
    let mut app = App::new()?;

    loop {
        terminal.draw(|frame| ui::render(frame, &app))?;

        if event::poll(std::time::Duration::from_millis(16))? {
            let ev = event::read()?;
            app.update(ev);
        }

        app.tick();

        if app.should_quit {
            break;
        }
    }

    stdout().execute(PopKeyboardEnhancementFlags)?;
    stdout().execute(LeaveAlternateScreen)?;
    terminal::disable_raw_mode()?;

    Ok(())
}
