//! Arm B: SQLite FTS5 for lexical search, stored f32 vectors scored by
//! cosine in Rust, fused with reciprocal rank fusion.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, params};

use crate::corpus::DocChunk;

pub struct SqliteArm {
    conn: Connection,
}

impl SqliteArm {
    pub fn new(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS chunks (
                id     TEXT PRIMARY KEY,
                text   TEXT NOT NULL,
                source TEXT NOT NULL
             );
             CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(id UNINDEXED, text);
             CREATE TABLE IF NOT EXISTS vectors (
                id     TEXT PRIMARY KEY,
                vector BLOB NOT NULL
             );",
        )?;
        Ok(Self { conn })
    }

    pub fn index(&mut self, chunks: &[DocChunk], vectors: &[Vec<f32>]) {
        let tx = self.conn.transaction().expect("begin");
        for (chunk, vector) in chunks.iter().zip(vectors) {
            tx.execute(
                "INSERT OR REPLACE INTO chunks (id, text, source) VALUES (?1, ?2, ?3)",
                params![chunk.id, chunk.text, chunk.source.display().to_string()],
            )
            .expect("insert chunk");
            tx.execute(
                "INSERT INTO chunks_fts (id, text) VALUES (?1, ?2)",
                params![chunk.id, chunk.text],
            )
            .expect("insert fts");
            tx.execute(
                "INSERT OR REPLACE INTO vectors (id, vector) VALUES (?1, ?2)",
                params![chunk.id, encode(vector)],
            )
            .expect("insert vector");
        }
        tx.commit().expect("commit");
    }

    pub fn search(&self, query: &str, query_vector: &[f32], top_k: usize) -> Vec<String> {
        let lexical = self.lexical(query, top_k);
        let dense = self.dense(query_vector, top_k);
        rrf(&[&lexical, &dense], top_k)
    }

    fn lexical(&self, query: &str, top_k: usize) -> Vec<String> {
        let tokens: Vec<String> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|token| !token.is_empty())
            .map(|token| format!("\"{}\"", token.to_ascii_lowercase()))
            .collect();
        if tokens.is_empty() {
            return Vec::new();
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id FROM chunks_fts
                 WHERE chunks_fts MATCH ?1
                 ORDER BY bm25(chunks_fts)
                 LIMIT ?2",
            )
            .expect("prepare fts");
        stmt.query_map(params![tokens.join(" OR "), top_k as i64], |row| {
            row.get::<_, String>(0)
        })
        .expect("query fts")
        .filter_map(Result::ok)
        .collect()
    }

    fn dense(&self, query_vector: &[f32], top_k: usize) -> Vec<String> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, vector FROM vectors")
            .expect("prepare vectors");
        let mut scored: Vec<(f32, String)> = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .expect("query vectors")
            .filter_map(Result::ok)
            .map(|(id, bytes)| (cosine(query_vector, &decode(&bytes)), id))
            .collect();
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        scored.into_iter().take(top_k).map(|(_, id)| id).collect()
    }
}

fn encode(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|value| value.to_le_bytes()).collect()
}

fn decode(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b: f32 = b.iter().map(|y| y * y).sum::<f32>().sqrt();
    if norm_a == 0.0 || norm_b == 0.0 {
        0.0
    } else {
        dot / (norm_a * norm_b)
    }
}

fn rrf(lists: &[&[String]], top_k: usize) -> Vec<String> {
    const K: f32 = 60.0;
    let mut scores: HashMap<&str, f32> = HashMap::new();
    for list in lists {
        for (rank, id) in list.iter().enumerate() {
            *scores.entry(id.as_str()).or_insert(0.0) += 1.0 / (K + rank as f32 + 1.0);
        }
    }
    let mut ranked: Vec<(&str, f32)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    ranked.into_iter().take(top_k).map(|(id, _)| id.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};

    use super::*;
    use crate::embedder::HashEmbedder;
    use ltmx_domain::Embedder;

    fn chunk(id: &str, text: &str) -> DocChunk {
        DocChunk {
            id: id.into(),
            text: text.into(),
            source: std::path::PathBuf::from(format!("/repo/.ctx/{id}.yaml")),
            occurred_at: DateTime::<Utc>::UNIX_EPOCH,
        }
    }

    #[test]
    fn fts5_is_available() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE VIRTUAL TABLE probe USING fts5(x);")
            .expect("bundled rusqlite must provide FTS5");
    }

    #[test]
    fn hybrid_search_finds_the_lexical_match() {
        let dir = tempfile::tempdir().unwrap();
        let mut arm = SqliteArm::new(dir.path().join("eval.db")).unwrap();
        let embedder = HashEmbedder::new(64);
        let chunks = [
            chunk("a", "published obfsck to crates.io"),
            chunk("b", "handoff gitignore block"),
        ];
        let vectors: Vec<Vec<f32>> = chunks
            .iter()
            .map(|chunk| embedder.embed(&chunk.text).unwrap())
            .collect();
        arm.index(&chunks, &vectors);

        let hits = arm.search("obfsck crates", &embedder.embed("obfsck crates").unwrap(), 3);

        assert_eq!(hits.first().map(String::as_str), Some("a"));
    }
}
