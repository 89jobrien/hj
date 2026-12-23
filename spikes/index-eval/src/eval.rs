//! Runs one query set against both arms and scores recall and latency.

use std::time::Instant;

use ltmx_domain::Embedder;
use serde::Deserialize;

use crate::corpus::DocChunk;
use crate::embedder::HashEmbedder;
use crate::hjlib_arm::SqliteArm;
use crate::ltmx_arm::LtmxArm;

#[derive(Debug, Deserialize)]
pub struct QuerySet {
    #[serde(default)]
    pub query: Vec<GoldQuery>,
}

#[derive(Debug, Deserialize)]
pub struct GoldQuery {
    pub text: String,
    pub expect: String,
}

#[derive(Debug)]
pub struct Row {
    pub query: String,
    pub expect: String,
    pub ltmx_hits: Vec<String>,
    pub sqlite_hits: Vec<String>,
    pub ltmx_micros: u128,
    pub sqlite_micros: u128,
}

/// Top-k recall per arm: fraction of queries whose expected file name
/// appears in the first `k` results.
pub fn recall(rows: &[Row], k: usize) -> (f64, f64) {
    let total = rows.len().max(1) as f64;
    let ltmx = rows
        .iter()
        .filter(|row| row.ltmx_hits.iter().take(k).any(|id| id.contains(&row.expect)))
        .count() as f64;
    let sqlite = rows
        .iter()
        .filter(|row| row.sqlite_hits.iter().take(k).any(|id| id.contains(&row.expect)))
        .count() as f64;
    (ltmx / total, sqlite / total)
}

pub fn run(chunks: &[DocChunk], queries: &QuerySet, top_k: usize) -> Vec<Row> {
    let embedder = HashEmbedder::new(64);
    let mut ltmx = LtmxArm::new(64);
    ltmx.index(chunks);

    let dir = tempfile::tempdir().expect("temp dir");
    let mut sqlite = SqliteArm::new(dir.path().join("eval.db")).expect("open sqlite arm");
    let vectors: Vec<Vec<f32>> = chunks
        .iter()
        .map(|chunk| embedder.embed(&chunk.text).expect("embed"))
        .collect();
    sqlite.index(chunks, &vectors);

    queries
        .query
        .iter()
        .map(|query| {
            let started = Instant::now();
            let ltmx_hits = ltmx.search(&query.text, top_k);
            let ltmx_micros = started.elapsed().as_micros();

            let query_vector = embedder.embed(&query.text).expect("embed query");
            let started = Instant::now();
            let sqlite_hits = sqlite.search(&query.text, &query_vector, top_k);
            let sqlite_micros = started.elapsed().as_micros();

            Row {
                query: query.text.clone(),
                expect: query.expect.clone(),
                ltmx_hits,
                sqlite_hits,
                ltmx_micros,
                sqlite_micros,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn fixture() -> (Vec<DocChunk>, QuerySet) {
        let chunks = crate::corpus::load(Path::new("tests/fixtures"));
        let queries = QuerySet {
            query: vec![GoldQuery {
                text: "shipped loader".into(),
                expect: "HANDOFF.demo.demo.yaml".into(),
            }],
        };
        (chunks, queries)
    }

    #[test]
    fn eval_is_deterministic() {
        let (chunks, queries) = fixture();

        let first = run(&chunks, &queries, 3);
        let second = run(&chunks, &queries, 3);

        assert_eq!(first[0].ltmx_hits, second[0].ltmx_hits);
        assert_eq!(first[0].sqlite_hits, second[0].sqlite_hits);
    }
}
