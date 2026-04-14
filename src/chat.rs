use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::app::BackgroundResult;

const MODEL: &str = "gpt-5.4-mini-2026-03-17";
const CHAT_URL: &str = "https://api.openai.com/v1/chat/completions";

#[derive(Serialize, Clone)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Serialize)]
struct ChatRequest {
    model: String,
    messages: Vec<ChatMessage>,
    stream: bool,
}

// SSE response types -- only the fields we need
#[derive(Deserialize)]
struct StreamChunk {
    choices: Vec<StreamChoice>,
}

#[derive(Deserialize)]
struct StreamChoice {
    delta: StreamDelta,
}

#[derive(Deserialize)]
struct StreamDelta {
    content: Option<String>,
}

#[derive(Clone)]
pub struct ChatClient {
    client: reqwest::Client,
    api_key: String,
}

impl ChatClient {
    pub fn new() -> anyhow::Result<Self> {
        let api_key = std::env::var("OPENAI_API_KEY")?;
        let client = reqwest::Client::new();
        tracing::info!("Chat client initialized (model: {})", MODEL);
        Ok(Self { client, api_key })
    }

    /// Build the system prompt with RAG context chunks.
    pub fn build_messages(
        context_chunks: &[String],
        history: &[ChatMessage],
        user_query: &str,
    ) -> Vec<ChatMessage> {
        let mut messages = Vec::new();

        // System prompt with context
        let mut system = String::from(
            "You are the oracle — a knowledge system embedded in a terminal interface called openbooklm. \
             Users add documents to their notebook and consult you about their contents.\n\n\
             Answer questions strictly from the provided document context. Be direct and concise — \
             your responses are rendered in a terminal. Use markdown formatting (bold, italic, \
             lists, headings, code blocks) when it aids clarity.\n\n\
             If the context doesn't contain relevant information, say so plainly and suggest what \
             kinds of documents the user could add to help answer their question. Do not answer \
             from general knowledge.\n\n\
             If someone refers to \"the oracle,\" that's you.\n\n"
        );

        if !context_chunks.is_empty() {
            system.push_str("--- DOCUMENT CONTEXT ---\n");
            for (i, chunk) in context_chunks.iter().enumerate() {
                system.push_str(&format!("\n[{}]\n{}\n", i + 1, chunk));
            }
            system.push_str("\n--- END CONTEXT ---\n");
        } else {
            system.push_str("No document context is available. Tell the user you have no documents to draw from and suggest they add relevant documents to their notebook.\n");
        }

        messages.push(ChatMessage {
            role: "system".to_string(),
            content: system,
        });

        // Conversation history
        for msg in history {
            messages.push(msg.clone());
        }

        // Current user query
        messages.push(ChatMessage {
            role: "user".to_string(),
            content: user_query.to_string(),
        });

        messages
    }

    /// Stream a chat completion, sending tokens back via the mpsc channel.
    pub async fn stream_completion(
        &self,
        messages: Vec<ChatMessage>,
        sender: mpsc::Sender<BackgroundResult>,
    ) {
        let request = ChatRequest {
            model: MODEL.to_string(),
            messages,
            stream: true,
        };

        let response = match self
            .client
            .post(CHAT_URL)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .json(&request)
            .send()
            .await
        {
            Ok(r) => {
                if !r.status().is_success() {
                    let status = r.status();
                    let body = r.text().await.unwrap_or_default();
                    tracing::error!("Chat API error {}: {}", status, body);
                    let _ = sender
                        .send(BackgroundResult::StreamFailed(format!(
                            "API error {}: {}",
                            status, body
                        )))
                        .await;
                    return;
                }
                r
            }
            Err(e) => {
                tracing::error!("Chat request failed: {:?}", e);
                let _ = sender
                    .send(BackgroundResult::StreamFailed(e.to_string()))
                    .await;
                return;
            }
        };

        // Parse SSE stream
        let mut stream = response.bytes_stream();
        let mut buffer = String::new();

        while let Some(chunk) = stream.next().await {
            let bytes = match chunk {
                Ok(b) => b,
                Err(e) => {
                    tracing::error!("Stream read error: {:?}", e);
                    let _ = sender
                        .send(BackgroundResult::StreamFailed(e.to_string()))
                        .await;
                    return;
                }
            };

            let text = String::from_utf8_lossy(&bytes);
            buffer.push_str(&text);

            // Process complete SSE lines from the buffer
            while let Some(newline_pos) = buffer.find('\n') {
                let line = buffer[..newline_pos].trim().to_string();
                buffer = buffer[newline_pos + 1..].to_string();

                if line.is_empty() {
                    continue;
                }

                if line == "data: [DONE]" {
                    let _ = sender.send(BackgroundResult::StreamDone).await;
                    return;
                }

                if let Some(json_str) = line.strip_prefix("data: ") {
                    match serde_json::from_str::<StreamChunk>(json_str) {
                        Ok(chunk) => {
                            if let Some(choice) = chunk.choices.first() {
                                if let Some(content) = &choice.delta.content {
                                    if !content.is_empty() {
                                        let _ = sender
                                            .send(BackgroundResult::StreamToken(content.clone()))
                                            .await;
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            tracing::debug!("Skipping unparseable SSE chunk: {} ({})", json_str, e);
                        }
                    }
                }
            }
        }

        // Stream ended without [DONE] -- still mark done
        let _ = sender.send(BackgroundResult::StreamDone).await;
    }
}
