pub struct Document {
    pub id: String,
    pub name: String,
    pub content: String,
    pub created_at: String,
}

pub struct Chunk {
    pub content: String,
    pub document_id: String,
    pub embedding: Vec<f32>,
    pub chunk_index: usize,
}
