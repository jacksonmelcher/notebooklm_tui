use serde::{Deserialize, Serialize};

// Request body — what we send to OpenAI
#[derive(Serialize)]
struct EmbeddingRequest {
    model: String,
    input: Vec<String>,
}

// Response body — what OpenAI sends back
#[derive(Deserialize)]
struct EmbeddingResponse {
    data: Vec<EmbeddingData>,
}

#[derive(Deserialize)]
struct EmbeddingData {
    embedding: Vec<f32>,
}

#[derive(Clone)]
pub struct EmbeddingClient {
    client: reqwest::Client,
    api_key: String,
}

impl EmbeddingClient {
    pub fn new() -> anyhow::Result<Self> {
        let api_key = std::env::var("OPENAI_API_KEY")?;
        let client = reqwest::Client::new();
        tracing::info!("Embedding client initialized");
        Ok(Self { client, api_key })
    }

    pub async fn embed(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        tracing::info!("Embedding {} text chunks via OpenAI", texts.len());
        let request = EmbeddingRequest {
            model: "text-embedding-3-small".to_string(),
            input: texts.to_vec(),
        };
        let response = self
            .client
            .post("https://api.openai.com/v1/embeddings")
            .header("Authorization", format!("Bearer {}", self.api_key))
            .json(&request)
            .send()
            .await?
            .error_for_status()?
            .json::<EmbeddingResponse>()
            .await?;

        let embeddings: Vec<Vec<f32>> = response.data.into_iter().map(|d| d.embedding).collect();
        tracing::info!("Received {} embeddings (dim={})", embeddings.len(), embeddings.first().map_or(0, |e| e.len()));

        Ok(embeddings)
    }
}
