use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::sync::mpsc;

use crate::{chat::ChatClient, db::Db, document::Document, embedding::EmbeddingClient, processing, search};

pub enum BackgroundResult {
    EmbeddingsReady {
        chunk_ids: Vec<String>,
        embeddings: Vec<Vec<f32>>,
    },
    EmbeddingsFailed(String),
    StreamToken(String),
    StreamDone,
    StreamFailed(String),
}

pub enum Mode {
    Normal,
    AddingDocument { input: String },
    Loading { message: String },
}

#[derive(PartialEq, Eq)]
pub enum Focus {
    Sidebar,
    Chat,
}

pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

#[derive(PartialEq, Eq)]
pub enum ChatRole {
    User,
    Assistant,
}

pub struct App {
    pub should_quit: bool,
    pub db: Db,
    pub embedding_client: Option<EmbeddingClient>,
    pub chat_client: Option<ChatClient>,
    pub documents: Vec<Document>,
    pub selected_index: usize,
    pub mode: Mode,
    pub focus: Focus,
    pub spinner_frame: usize,
    pub chat_messages: Vec<ChatMessage>,
    pub chat_input: String,
    pub chat_input_mode: bool,
    pub chat_scroll: usize,
    pub is_streaming: bool,
    bg_sender: mpsc::Sender<BackgroundResult>,
    bg_receiver: mpsc::Receiver<BackgroundResult>,
}

impl App {
    pub fn new() -> anyhow::Result<Self> {
        let db = Db::open("notebooklm.db")?;
        let documents = db.list_documents()?;
        let embedding_client = EmbeddingClient::new().ok();
        let chat_client = ChatClient::new().ok();
        if embedding_client.is_none() {
            tracing::warn!("No OPENAI_API_KEY found — embedding disabled");
        }
        if chat_client.is_none() {
            tracing::warn!("No OPENAI_API_KEY found — chat disabled");
        }

        let (bg_sender, bg_receiver) = mpsc::channel(256);

        Ok(Self {
            should_quit: false,
            db,
            documents,
            embedding_client,
            chat_client,
            selected_index: 0,
            mode: Mode::Normal,
            focus: Focus::Sidebar,
            spinner_frame: 0,
            chat_messages: Vec::new(),
            chat_input: String::new(),
            chat_input_mode: false,
            chat_scroll: 0,
            is_streaming: false,
            bg_sender,
            bg_receiver,
        })
    }

    pub fn update(&mut self, event: Event) {
        if let Event::Key(KeyEvent {
            code,
            modifiers,
            kind: KeyEventKind::Press,
            ..
        }) = event
        {
            // Ctrl+C quits from any state
            if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('c') {
                self.should_quit = true;
                return;
            }

            match &self.mode {
                Mode::Normal => self.handle_normal(code, modifiers),
                Mode::AddingDocument { .. } => self.handle_adding_document(code),
                Mode::Loading { .. } => {}
            }
        }
    }

    fn handle_normal(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        // Tab toggles focus (only in Normal mode)
        if code == KeyCode::Tab {
            self.focus = match self.focus {
                Focus::Sidebar => Focus::Chat,
                Focus::Chat => Focus::Sidebar,
            };
            return;
        }

        match self.focus {
            Focus::Sidebar => self.handle_sidebar(code),
            Focus::Chat => {
                if self.chat_input_mode {
                    self.handle_chat_input(code, modifiers);
                } else {
                    self.handle_chat_normal(code);
                }
            }
        }
    }

    fn handle_sidebar(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('a') => {
                self.mode = Mode::AddingDocument {
                    input: String::new(),
                };
            }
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

    fn handle_chat_normal(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('i') | KeyCode::Enter => {
                self.chat_input_mode = true;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                self.chat_scroll = self.chat_scroll.saturating_add(1);
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.chat_scroll = self.chat_scroll.saturating_sub(1);
            }
            KeyCode::Char('G') => {
                // Jump to bottom -- set to a large value, ui will clamp
                self.chat_scroll = usize::MAX;
            }
            _ => {}
        }
    }

    fn handle_chat_input(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        match code {
            KeyCode::Enter if modifiers.contains(KeyModifiers::SHIFT) => {
                // Shift+Enter: newline
                self.chat_input.push('\n');
            }
            KeyCode::Enter => {
                // Enter: send message
                let input = self.chat_input.trim().to_string();
                if !input.is_empty() && !self.is_streaming {
                    if input == "/clear" {
                        self.chat_messages.clear();
                    } else {
                        self.chat_messages.push(ChatMessage {
                            role: ChatRole::User,
                            content: input.clone(),
                        });
                        self.send_chat_query(&input);
                    }
                    self.chat_input.clear();
                    self.chat_scroll = usize::MAX;
                }
            }
            KeyCode::Char(c) => {
                self.chat_input.push(c);
            }
            KeyCode::Backspace => {
                self.chat_input.pop();
            }
            KeyCode::Esc => {
                self.chat_input_mode = false;
            }
            _ => {}
        }
    }

    fn send_chat_query(&mut self, query: &str) {
        let Some(chat_client) = &self.chat_client else {
            tracing::error!("No chat client available");
            self.chat_messages.push(ChatMessage {
                role: ChatRole::Assistant,
                content: "no API key configured".to_string(),
            });
            return;
        };

        // RAG: embed query -> search -> build context
        let embedding_client = self.embedding_client.clone();
        let chat_client = chat_client.clone();
        let sender = self.bg_sender.clone();
        let query = query.to_string();

        // Build conversation history for the API
        let history: Vec<crate::chat::ChatMessage> = self
            .chat_messages
            .iter()
            .filter_map(|m| {
                let role = match m.role {
                    ChatRole::User => "user",
                    ChatRole::Assistant => "assistant",
                };
                Some(crate::chat::ChatMessage {
                    role: role.to_string(),
                    content: m.content.clone(),
                })
            })
            .collect();

        // Load chunks from DB for search
        let chunks = self.db.get_chunks_with_embeddings().unwrap_or_default();

        self.is_streaming = true;

        // Add empty assistant message that will be filled by streaming tokens
        self.chat_messages.push(ChatMessage {
            role: ChatRole::Assistant,
            content: String::new(),
        });

        tokio::spawn(async move {
            // Step 1: embed the query
            let context_chunks = if let Some(emb_client) = embedding_client {
                match emb_client.embed(&[query.clone()]).await {
                    Ok(embeddings) => {
                        if let Some(query_emb) = embeddings.first() {
                            let results = search::search(query_emb, &chunks, 5);
                            tracing::info!(
                                "RAG search returned {} results (top score: {:.3})",
                                results.len(),
                                results.first().map_or(0.0, |r| r.score)
                            );
                            results.into_iter().map(|r| r.content).collect::<Vec<_>>()
                        } else {
                            Vec::new()
                        }
                    }
                    Err(e) => {
                        tracing::error!("Query embedding failed: {:?}", e);
                        Vec::new()
                    }
                }
            } else {
                tracing::warn!("No embedding client — skipping RAG search");
                Vec::new()
            };

            // Step 2: build messages with context
            // Don't include the last message in history -- it's the user query we just added
            let history_for_api: Vec<crate::chat::ChatMessage> = history
                .iter()
                .rev()
                .skip(1) // skip the user query we're about to send
                .rev()
                .cloned()
                .collect();
            let messages =
                ChatClient::build_messages(&context_chunks, &history_for_api, &query);

            // Step 3: stream completion
            chat_client.stream_completion(messages, sender).await;
        });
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

    pub fn tick(&mut self) {
        self.spinner_frame = self.spinner_frame.wrapping_add(1);

        // Drain all available results this frame
        while let Ok(result) = self.bg_receiver.try_recv() {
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
                BackgroundResult::StreamToken(token) => {
                    // Append token to the last assistant message
                    if let Some(msg) = self.chat_messages.last_mut() {
                        if msg.role == ChatRole::Assistant {
                            msg.content.push_str(&token);
                            self.chat_scroll = usize::MAX;
                        }
                    }
                }
                BackgroundResult::StreamDone => {
                    tracing::info!("Stream complete");
                    self.is_streaming = false;
                }
                BackgroundResult::StreamFailed(err) => {
                    tracing::error!("Stream failed: {}", err);
                    // Put error in the assistant message
                    if let Some(msg) = self.chat_messages.last_mut() {
                        if msg.role == ChatRole::Assistant {
                            msg.content = format!("error: {}", err);
                        }
                    }
                    self.is_streaming = false;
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
