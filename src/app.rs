use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind};

use crate::{db::Db, document::Document, embedding::EmbeddingClient, processing};

pub enum Mode {
    Normal,
    AddingDocument { input: String },
}

pub struct App {
    pub should_quit: bool,
    pub db: Db,
    pub embedding_client: Option<EmbeddingClient>,
    pub documents: Vec<Document>,
    pub selected_index: usize,
    pub mode: Mode,
}

impl App {
    pub fn new() -> anyhow::Result<Self> {
        let db = Db::open("notebooklm.db")?;
        let documents = db.list_documents()?;
        let embedding_client = EmbeddingClient::new().ok();
        if embedding_client.is_none() {
            tracing::warn!("No OPENAI_API_KEY found — embedding disabled");
        }

        Ok(Self {
            should_quit: false,
            db,
            documents,
            embedding_client,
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
                    tracing::info!("Deleting document: {} ({})", doc.name, id);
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
                    tracing::info!("Adding document from path: {}", input);
                    match processing::read_document(&input) {
                        Ok((name, content)) => {
                            tracing::info!("Read file '{}' ({} chars)", name, content.len());
                            let chunks = processing::chunk_text(&content, 1000, 200);
                            tracing::info!("Split into {} chunks", chunks.len());
                            match self.db.add_document(&name, &content) {
                                Ok(id) => match self.db.add_chunks(&id, &chunks) {
                                    Ok(chunk_ids) => {
                                        tracing::info!("Stored {} chunks in DB", chunk_ids.len());
                                        if let Some(client) = &self.embedding_client {
                                            let rt = tokio::runtime::Handle::current();
                                            match tokio::task::block_in_place(|| {
                                                rt.block_on(client.embed(&chunks))
                                            }) {
                                                Ok(embeddings) => {
                                                    let _ = self.db.set_chunk_embeddings(
                                                        &chunk_ids,
                                                        &embeddings,
                                                    );
                                                    tracing::info!(
                                                        "Embeddings stored successfully"
                                                    );
                                                }
                                                Err(e) => {
                                                    tracing::error!("Embedding failed: {:?}", e);
                                                }
                                            }
                                        } else {
                                            tracing::warn!(
                                                "No embedding client — skipping embeddings"
                                            );
                                        }
                                    }
                                    Err(e) => tracing::error!("Failed to store chunks: {:?}", e),
                                },
                                Err(e) => tracing::error!("Failed to add document: {:?}", e),
                            }
                            self.refresh_documents();
                        }
                        Err(e) => {
                            tracing::error!("Failed to read document: {:?}", e);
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
