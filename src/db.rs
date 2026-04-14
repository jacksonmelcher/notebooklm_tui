use rusqlite::{params, Connection};

use crate::document::{Chunk, Document};

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open(path: &str) -> anyhow::Result<Self> {
        let conn = Connection::open(path)?;

        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS documents (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                content TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS document_chunks (
                id TEXT PRIMARY KEY,
                document_id TEXT NOT NULL REFERENCES documents(id),
                content TEXT NOT NULL,
                embedding TEXT,
                chunk_index INTEGER NOT NULL
            );",
        )?;

        tracing::info!("Database opened at {}", path);
        Ok(Self { conn })
    }

    pub fn add_document(&self, name: &str, content: &str) -> anyhow::Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let now = chrono::Local::now().to_rfc3339();

        self.conn.execute(
            "INSERT INTO documents (id, name, content, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, name, content, now],
        )?;

        Ok(id)
    }

    pub fn list_documents(&self) -> anyhow::Result<Vec<Document>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, content, created_at FROM documents")?;

        let docs = stmt
            .query_map([], |row| {
                Ok(Document {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    content: row.get(2)?,
                    created_at: row.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(docs)
    }

    pub fn add_chunks(&self, document_id: &str, chunks: &[String]) -> anyhow::Result<Vec<String>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut ids = Vec::new();

        for (index, chunk) in chunks.iter().enumerate() {
            let id = uuid::Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO document_chunks (id, document_id, content, embedding, chunk_index) 
             VALUES (?1, ?2, ?3, NULL, ?4)",
                params![id, document_id, chunk, index as i64],
            )?;
            ids.push(id)
        }
        tx.commit()?;

        Ok(ids)
    }

    pub fn set_chunk_embeddings(
        &self,
        chunk_ids: &[String],
        embeddings: &[Vec<f32>],
    ) -> anyhow::Result<()> {
        let tx = self.conn.unchecked_transaction()?;

        for (id, embedding) in chunk_ids.iter().zip(embeddings.iter()) {
            let json = serde_json::to_string(embedding)?;
            tx.execute(
                "UPDATE document_chunks SET embedding = ?1 WHERE id = ?2",
                params![json, id],
            )?;
        }
        tx.commit()?;

        Ok(())
    }

    pub fn get_chunks_with_embeddings(&self) -> anyhow::Result<Vec<Chunk>> {
        let mut stmt = self.conn.prepare(
            "SELECT content, document_id, embedding, chunk_index 
             FROM document_chunks WHERE embedding IS NOT NULL",
        )?;

        let chunks: Vec<Chunk> = stmt
            .query_map([], |row| {
                let embedding_json: String = row.get(2)?;
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    embedding_json,
                    row.get::<_, i64>(3)? as usize,
                ))
            })?
            .filter_map(|row| {
                let (content, document_id, embedding_json, chunk_index) = row.ok()?;
                let embedding: Vec<f32> = serde_json::from_str(&embedding_json).ok()?;
                Some(Chunk {
                    content,
                    document_id,
                    embedding,
                    chunk_index,
                })
            })
            .collect();

        tracing::debug!("Loaded {} chunks with embeddings", chunks.len());
        Ok(chunks)
    }

    pub fn delete_document(&self, id: &str) -> anyhow::Result<()> {
        self.conn.execute(
            "DELETE FROM document_chunks WHERE document_id = ?1",
            params![id],
        )?;
        self.conn
            .execute("DELETE FROM documents WHERE id = ?1", params![id])?;
        tracing::info!("Deleted document {} and its chunks", id);
        Ok(())
    }
}
