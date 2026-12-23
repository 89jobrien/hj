//! Arm A: ltmx's BM25 index, dense index, and RRF fusion.

use std::sync::Arc;

use ltmx_domain::{ActivityChunk, ActivityIndex, ChunkId, Origin, SearchParams, SourceRef};
use ltmx_lexical::LexicalIndex;
use ltmx_retrieve::{DenseIndex, HybridRetriever};

use crate::corpus::DocChunk;
use crate::embedder::HashEmbedder;

pub struct LtmxArm {
    lexical: LexicalIndex,
    dense: DenseIndex<HashEmbedder>,
}

impl LtmxArm {
    pub fn new(dimensions: usize) -> Self {
        Self {
            lexical: LexicalIndex::new(),
            dense: DenseIndex::new(HashEmbedder::new(dimensions)),
        }
    }

    pub fn index(&mut self, chunks: &[DocChunk]) {
        let ltmx_chunks: Vec<Arc<ActivityChunk>> = chunks
            .iter()
            .map(|chunk| {
                ActivityChunk::new(
                    ChunkId::new(chunk.id.clone()),
                    chunk.text.clone(),
                    Origin::Note,
                    SourceRef::file(chunk.source.display().to_string()),
                    chunk.occurred_at,
                )
                .shared()
            })
            .collect();
        self.lexical.upsert_all(&ltmx_chunks).expect("lexical upsert");
        self.dense.upsert_all(&ltmx_chunks).expect("dense upsert");
    }

    pub fn search(&self, query: &str, top_k: usize) -> Vec<String> {
        let children: [&dyn ActivityIndex; 2] = [&self.lexical, &self.dense];
        let retriever = HybridRetriever::new(children);
        retriever
            .search(query, &SearchParams::default().with_top_k(top_k))
            .expect("hybrid search")
            .into_iter()
            .map(|hit| hit.chunk.id.as_str().to_string())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};

    use super::*;

    fn chunk(id: &str, text: &str) -> DocChunk {
        DocChunk {
            id: id.into(),
            text: text.into(),
            source: std::path::PathBuf::from(format!("/repo/.ctx/{id}.yaml")),
            occurred_at: DateTime::<Utc>::UNIX_EPOCH,
        }
    }

    #[test]
    fn hybrid_search_finds_the_lexical_match() {
        let mut arm = LtmxArm::new(64);
        arm.index(&[
            chunk("a", "published obfsck to crates.io"),
            chunk("b", "handoff gitignore block"),
        ]);

        let hits = arm.search("obfsck crates", 3);

        assert_eq!(hits.first().map(String::as_str), Some("a"));
    }
}
