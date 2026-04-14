use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind};
use tokio::sync::mpsc;

use crate::{db::Db, document::Document, embedding::EmbeddingClient, processing};

pub enum BackgroundResult {
    EmbeddingsReady {
        chunk_ids: Vec<String>,
        embeddings: Vec<Vec<f32>>,
    },
    EmbeddingsFailed(String),
}

pub enum Mode {
    Normal,
    AddingDocument { input: String },
    Loading { message: String },
}

pub struct App {
    pub should_quit: bool,
    pub db: Db,
    pub embedding_client: Option<EmbeddingClient>,
    pub documents: Vec<Document>,
    pub selected_index: usize,
    pub mode: Mode,
    pub spinner_frame: usize,
    bg_sender: mpsc::Sender<BackgroundResult>,
    bg_receiver: mpsc::Receiver<BackgroundResult>,
}

impl App {
    pub fn new() -> anyhow::Result<Self> {
        let db = Db::open("notebooklm.db")?;
        let documents = db.list_documents()?;
        let embedding_client = EmbeddingClient::new().ok();
        if embedding_client.is_none() {
            tracing::warn!("No OPENAI_API_KEY found — embedding disabled");
        }

        let (bg_sender, bg_receiver) = mpsc::channel(8);

        Ok(Self {
            should_quit: false,
            db,
            documents,
            embedding_client,
            selected_index: 0,
            mode: Mode::Normal,
            spinner_frame: 0,
            bg_sender,
            bg_receiver,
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
                Mode::Loading { .. } => self.handle_loading(code),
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
                                            let client = client.clone();
                                            let sender = self.bg_sender.clone();
                                            tokio::spawn(async move {
                                                let result = match client.embed(&chunks).await {
                                                    Ok(embeddings) => {
                                                        tracing::info!("Embedding complete");
                                                        BackgroundResult::EmbeddingsReady {
                                                            chunk_ids,
                                                            embeddings,
                                                        }
                                                    }
                                                    Err(e) => {
                                                        tracing::error!("Embedding failed: {:?}", e);
                                                        BackgroundResult::EmbeddingsFailed(
                                                            e.to_string(),
                                                        )
                                                    }
                                                };
                                                let _ = sender.send(result).await;
                                            });
                                            self.mode = Mode::Loading {
                                                message: "Embedding chunks...".to_string(),
                                            };
                                        } else {
                                            tracing::warn!(
                                                "No embedding client — skipping embeddings"
                                            );
                                            self.mode = Mode::Normal;
                                        }
                                    }
                                    Err(e) => {
                                        tracing::error!("Failed to store chunks: {:?}", e);
                                        self.mode = Mode::Normal;
                                    }
                                },
                                Err(e) => {
                                    tracing::error!("Failed to add document: {:?}", e);
                                    self.mode = Mode::Normal;
                                }
                            }
                            self.refresh_documents();
                        }
                        Err(e) => {
                            tracing::error!("Failed to read document: {:?}", e);
                            self.mode = Mode::Normal;
                        }
                    }
                } else {
                    self.mode = Mode::Normal;
                }
            }
            KeyCode::Esc => {
                self.mode = Mode::Normal;
            }
            _ => {}
        }
    }

    fn handle_loading(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('q') => self.should_quit = true,
            _ => {}
        }
    }

    pub fn tick(&mut self) {
        self.spinner_frame = self.spinner_frame.wrapping_add(1);

        if let Ok(result) = self.bg_receiver.try_recv() {
            match result {
                BackgroundResult::EmbeddingsReady {
                    chunk_ids,
                    embeddings,
                } => {
                    match self.db.set_chunk_embeddings(&chunk_ids, &embeddings) {
                        Ok(_) => tracing::info!("Embeddings stored successfully"),
                        Err(e) => tracing::error!("Failed to store embeddings: {:?}", e),
                    }
                    self.mode = Mode::Normal;
                }
                BackgroundResult::EmbeddingsFailed(err) => {
                    tracing::error!("Embedding failed: {}", err);
                    self.mode = Mode::Normal;
                }
            }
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
