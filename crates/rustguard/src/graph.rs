//! Local-only Personal Data Graph for detecting risky combinations of entities.
//!
//! Example: an email alone or a service name alone may look low risk,
//! but linking `(EMAIL_001 -> ACCOUNT_001 -> BANK_SERVICE)` raises the
//! combined risk level for outbound disclosure decisions.

use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RiskLevel {
    Low,
    Elevated,
    High,
}

#[derive(Debug, Default)]
pub struct PersonalDataGraph {
    edges: HashMap<String, HashSet<String>>,
}

impl PersonalDataGraph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records an undirected association between two tokenized entity IDs (never raw secrets).
    pub fn link(&mut self, a: &str, b: &str) {
        self.edges.entry(a.to_string()).or_default().insert(b.to_string());
        self.edges.entry(b.to_string()).or_default().insert(a.to_string());
    }

    pub fn related(&self, entity: &str) -> Vec<&str> {
        self.edges
            .get(entity)
            .map(|s| {
                let mut v: Vec<&str> = s.iter().map(|x| x.as_str()).collect();
                v.sort_unstable();
                v
            })
            .unwrap_or_default()
    }

    /// Scores risk when multiple tokens appear together in one outbound payload.
    pub fn assess_combination(&self, tokens: &[&str]) -> RiskLevel {
        if tokens.len() <= 1 {
            return RiskLevel::Low;
        }
        let mut linked_pairs = 0usize;
        for i in 0..tokens.len() {
            if let Some(neighbors) = self.edges.get(tokens[i]) {
                for j in (i + 1)..tokens.len() {
                    if neighbors.contains(tokens[j]) {
                        linked_pairs += 1;
                    }
                }
            }
        }
        match linked_pairs {
            0 => RiskLevel::Low,
            1 => RiskLevel::Elevated,
            _ => RiskLevel::High,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elevates_risk_for_linked_quasi_identifiers() {
        let mut g = PersonalDataGraph::new();
        g.link("[PERSON_001]", "[EMAIL_001]");
        g.link("[EMAIL_001]", "[ACCT_001]");

        assert_eq!(g.assess_combination(&["[EMAIL_001]"]), RiskLevel::Low);
        assert_eq!(
            g.assess_combination(&["[PERSON_001]", "[EMAIL_001]"]),
            RiskLevel::Elevated
        );
        assert_eq!(
            g.assess_combination(&["[PERSON_001]", "[EMAIL_001]", "[ACCT_001]"]),
            RiskLevel::High
        );
    }
}
