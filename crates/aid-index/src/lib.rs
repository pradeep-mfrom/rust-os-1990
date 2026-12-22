//! aid-index — Local opted-in hybrid search (full-text + vector similarity).
//!
//! Security invariants:
//! - Indexes ONLY explicitly opted-in folders (never ambient `/home`, `~/.ssh`, keyrings).
//! - Stores retention TTLs so ephemeral entries expire cleanly.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct IndexConfig {
    pub allowed_roots: Vec<PathBuf>,
    pub retention_days: u32,
}

impl IndexConfig {
    pub fn new(allowed_roots: Vec<PathBuf>, retention_days: u32) -> Self {
        Self {
            allowed_roots,
            retention_days,
        }
    }

    pub fn is_opted_in(&self, path: &Path) -> bool {
        let s = path.to_string_lossy();
        if s.contains(".ssh") || s.contains("keyrings") || s.contains(".config/age") || s.contains("rustguard") {
            return false;
        }
        self.allowed_roots.iter().any(|root| path.starts_with(root))
    }
}

#[derive(Debug, Clone)]
pub struct IndexedDoc {
    pub path: PathBuf,
    pub text: String,
    pub embedding: Vec<f32>,
    pub updated_at_secs: u64,
}

#[derive(Debug, Default)]
pub struct LocalIndex {
    docs: HashMap<PathBuf, IndexedDoc>,
}

impl LocalIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert(&mut self, cfg: &IndexConfig, doc: IndexedDoc) -> Result<(), &'static str> {
        if !cfg.is_opted_in(&doc.path) {
            return Err("rejected: path is not in opted-in index roots");
        }
        self.docs.insert(doc.path.clone(), doc);
        Ok(())
    }

    /// Removes documents older than `cfg.retention_days` (spec.md §3.7 retention TTL).
    pub fn prune_expired(&mut self, cfg: &IndexConfig, now_secs: u64) -> usize {
        let max_age = (cfg.retention_days as u64) * 86_400;
        let before = self.docs.len();
        self.docs.retain(|_, doc| now_secs.saturating_sub(doc.updated_at_secs) <= max_age);
        before - self.docs.len()
    }

    /// Hybrid keyword + cosine similarity search (normalized simple ranking).
    pub fn search(&self, query: &str, query_vec: &[f32], limit: usize) -> Vec<(&Path, f32)> {
        let q_terms: Vec<String> = query
            .to_ascii_lowercase()
            .split_whitespace()
            .map(|t| t.to_string())
            .collect();

        let mut scored: Vec<(&Path, f32)> = self
            .docs
            .values()
            .map(|doc| {
                let lower = doc.text.to_ascii_lowercase();
                let hits = q_terms.iter().filter(|t| lower.contains(t.as_str())).count() as f32;
                let kw_score = if q_terms.is_empty() {
                    0.0
                } else {
                    hits / q_terms.len() as f32
                };
                let vec_score = cosine(&doc.embedding, query_vec);
                (doc.path.as_path(), kw_score * 0.5 + vec_score * 0.5)
            })
            .collect();

        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        scored.truncate(limit);
        scored
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom == 0.0 { 0.0 } else { dot / denom }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_opted_in_roots_and_blocks_secrets() {
        let cfg = IndexConfig::new(vec![PathBuf::from("/home/u/Notes")], 30);
        let mut idx = LocalIndex::new();
        assert!(idx.upsert(&cfg, IndexedDoc {
            path: PathBuf::from("/home/u/Notes/a.md"),
            text: "Rust OS design".into(),
            embedding: vec![1.0, 0.0],
            updated_at_secs: 1000,
        }).is_ok());
        assert!(idx.upsert(&cfg, IndexedDoc {
            path: PathBuf::from("/home/u/.ssh/id_ed25519"),
            text: "secret".into(),
            embedding: vec![0.0, 1.0],
            updated_at_secs: 1000,
        }).is_err());
        assert!(idx.upsert(&cfg, IndexedDoc {
            path: PathBuf::from("/home/u/Downloads/other.pdf"),
            text: "unopted".into(),
            embedding: vec![0.5, 0.5],
            updated_at_secs: 1000,
        }).is_err());

        let hits = idx.search("rust", &[1.0, 0.0], 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, Path::new("/home/u/Notes/a.md"));

        // After 31 days (> retention_days = 30), expired entry is pruned.
        let pruned = idx.prune_expired(&cfg, 1000 + 31 * 86_400);
        assert_eq!(pruned, 1);
        assert!(idx.search("rust", &[1.0, 0.0], 5).is_empty());
    }
}
