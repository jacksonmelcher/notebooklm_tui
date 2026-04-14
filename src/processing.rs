use std::path::Path;

pub fn read_document(path: &str) -> anyhow::Result<(String, String)> {
    let path = Path::new(path.trim());
    let name = path
        .file_name()
        .ok_or(anyhow::anyhow!("no filename"))?
        .to_string_lossy()
        .to_string();
    tracing::debug!("Reading file: {:?}", path);
    let content = match path.extension().and_then(|e| e.to_str()) {
        Some("txt") | Some("md") => std::fs::read_to_string(path)?,
        ext => {
            tracing::error!("Unsupported file extension: {:?}", ext);
            anyhow::bail!("unsupported file type (use .txt or .md)");
        }
    };
    tracing::debug!("Read {} chars from {}", content.len(), name);
    Ok((name, content))
}

pub fn chunk_text(text: &str, chunk_size: usize, overlap: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= chunk_size {
        return vec![text.to_string()];
    }
    let step = chunk_size - overlap;
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let end = (start + chunk_size).min(chars.len());
        let chunk: String = chars[start..end].iter().collect();
        chunks.push(chunk);
        start += step;
    }
    chunks
}
