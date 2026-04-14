pub struct EmbeddingClient {
    client: reqwest::Client,
    api_key: String,
}

pub fn new() -> anyhow::Result<Self> {
    let api_key = std::env::var("OPENAI_API_KEY")?;
    let client = reqwest::Client::new();
    Ok(Self { client, api_key })
}

pub async fn embed(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {}
