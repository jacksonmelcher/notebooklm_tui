use crate::document::Chunk;

pub struct SearchResult {
    pub content: String,
    pub document_id: String,
    pub chunk_index: usize,
    pub score: f32,
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let mag_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let mag_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();

    if mag_a == 0.0 || mag_b == 0.0 {
        return 0.0;
    }

    dot / (mag_a * mag_b)
}

pub fn search(query_embedding: &[f32], chunks: &[Chunk], top_k: usize) -> Vec<SearchResult> {
    let mut scored: Vec<SearchResult> = chunks
        .iter()
        .map(|chunk| SearchResult {
            content: chunk.content.clone(),
            document_id: chunk.document_id.clone(),
            chunk_index: chunk.chunk_index,
            score: cosine_similarity(query_embedding, &chunk.embedding),
        })
        .collect();

    // Sort descending by score
    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    scored.truncate(top_k);
    scored
}
