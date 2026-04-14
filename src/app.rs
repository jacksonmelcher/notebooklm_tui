use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind};

use crate::{db::Db, document::Document, processing};

pub enum Mode {
    Normal,
    AddingDocument { input: String },
}

pub struct App {
    pub should_quit: bool,
    pub db: Db,
    pub documents: Vec<Document>,
    pub selected_index: usize,
    pub mode: Mode,
}

impl App {
    pub fn new() -> anyhow::Result<Self> {
        let db = Db::open("notebooklm.db")?;
        let documents = db.list_documents()?;

        Ok(Self {
            should_quit: false,
            db,
            documents,
            selected_index: 0,
            mode: Mode::Normal,
        })
    }

    pub fn update(&mut self, event: Event) {
        if let Event::Key(KeyEvent {
            code,
            kind: KeyEventKind::Press,
            ..
        }) = event
        {
            match &self.mode {
                Mode::Normal => self.handle_normal(code),
                Mode::AddingDocument { .. } => self.handle_adding_document(code),
            }
        }
    }

    fn handle_normal(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('a') => {
                self.mode = Mode::AddingDocument {
                    input: String::new(),
                };
            }
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Char('j') | KeyCode::Down => {
                if !self.documents.is_empty() {
                    self.selected_index = (self.selected_index + 1).min(self.documents.len() - 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if self.selected_index > 0 {
                    self.selected_index -= 1;
                }
            }
            KeyCode::Char('d') => {
                if let Some(doc) = self.documents.get(self.selected_index) {
                    let id = doc.id.clone();
                    let _ = self.db.delete_document(&id);
                    self.refresh_documents();
                }
            }
            _ => {}
        }
    }

    fn handle_adding_document(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char(c) => {
                if let Mode::AddingDocument { input } = &mut self.mode {
                    input.push(c);
                }
            }
            KeyCode::Backspace => {
                if let Mode::AddingDocument { input } = &mut self.mode {
                    input.pop();
                }
            }
            KeyCode::Enter => {
                if let Mode::AddingDocument { input } = &self.mode {
                    let input = input.clone();
                    match processing::read_document(&input) {
                        Ok((name, content)) => {
                            let chunks = processing::chunk_text(&content, 1000, 200);
                            if let Ok(id) = self.db.add_document(&name, &content) {
                                let _ = self.db.add_chunks(&id, &chunks);
                            }
                            self.refresh_documents();
                        }
                        Err(_) => {
                            // TODO: show error in UI
                        }
                    }
                }
                self.mode = Mode::Normal;
            }
            KeyCode::Esc => {
                self.mode = Mode::Normal;
            }
            _ => {}
        }
    }

    fn refresh_documents(&mut self) {
        if let Ok(docs) = self.db.list_documents() {
            self.documents = docs;
            if self.selected_index >= self.documents.len() && !self.documents.is_empty() {
                self.selected_index = self.documents.len() - 1;
            }
        }
    }
}
