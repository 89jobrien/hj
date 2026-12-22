//! Deterministic bag-of-words embedder for repeatable evaluations.

use ltmx_domain::{EmbedError, Embedder};

/// Hashes each token into a fixed-width vector and leaves it unnormalized;
/// `DenseIndex` normalizes on write. Same text always yields the same vector,
/// so the spike runs identically in CI and on a laptop without Ollama.
pub struct HashEmbedder {
    dimensions: usize,
}

impl HashEmbedder {
    pub fn new(dimensions: usize) -> Self {
        Self { dimensions }
    }
}

impl Embedder for HashEmbedder {
    fn embed(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        let mut vector = vec![0.0f32; self.dimensions];
        for token in text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|token| !token.is_empty())
        {
            let mut hash: u64 = 14_695_981_039_346_656_037;
            for byte in token.to_ascii_lowercase().bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(1_099_511_628_211);
            }
            vector[(hash as usize) % self.dimensions] += 1.0;
        }
        Ok(vector)
    }

    fn dimensions(&self) -> usize {
        self.dimensions
    }

    fn model_id(&self) -> String {
        format!("hash-{}", self.dimensions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embeds_deterministically() {
        let embedder = HashEmbedder::new(64);

        assert_eq!(
            embedder.embed("handoff gitignore").unwrap(),
            embedder.embed("handoff gitignore").unwrap()
        );
        assert_eq!(embedder.embed("handoff gitignore").unwrap().len(), 64);
        assert_ne!(
            embedder.embed("handoff gitignore").unwrap(),
            embedder.embed("vector store").unwrap()
        );
    }
}
