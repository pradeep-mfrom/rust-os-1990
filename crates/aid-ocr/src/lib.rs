//! aid-ocr — CPU-only `OCRia-nano-1` (8.1M ONNX) document parsing & OCR fallback contract.
//!
//! Runs strictly on the i7 CPU (AVX2) with **0 MB Radeon VRAM** used.
//! Converts PDFs, email attachments, invoices, and unlabeled canvas regions into
//! clean structured Markdown/JSON blocks (headings, lists, paragraphs, tables).

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    Heading,
    Paragraph,
    ListItem,
    Table,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutBlock {
    pub kind: BlockKind,
    pub text: String,
    pub page: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDocument {
    pub source: String,
    pub engine: &'static str,
    pub blocks: Vec<LayoutBlock>,
}

impl ParsedDocument {
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        for b in &self.blocks {
            match b.kind {
                BlockKind::Heading => {
                    out.push_str("# ");
                    out.push_str(&b.text);
                    out.push_str("\n\n");
                }
                BlockKind::Paragraph => {
                    out.push_str(&b.text);
                    out.push_str("\n\n");
                }
                BlockKind::ListItem => {
                    out.push_str("- ");
                    out.push_str(&b.text);
                    out.push('\n');
                }
                BlockKind::Table => {
                    out.push_str(&b.text);
                    out.push_str("\n\n");
                }
            }
        }
        out.trim_end().to_string()
    }
}

#[derive(Debug, Clone)]
pub struct OcrConfig {
    pub model_dir: String,
    pub use_gpu: bool,
    pub max_pages: u32,
}

impl Default for OcrConfig {
    fn default() -> Self {
        Self {
            model_dir: "/models/ocria-nano-1".to_string(),
            use_gpu: false, // Hard invariant: keep 4 GB Radeon VRAM reserved for LLM.
            max_pages: 100,
        }
    }
}

impl OcrConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.use_gpu {
            return Err("aid-ocr must run on CPU (ONNX) with 0 MB VRAM");
        }
        if self.max_pages == 0 {
            return Err("max_pages must be >= 1");
        }
        Ok(())
    }
}

/// Pure-Rust plaintext/structured fallback parser (used before ONNX Runtime weights are loaded).
pub fn parse_plain_text(source: &str, text: &str) -> ParsedDocument {
    let mut blocks = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let (kind, clean) = if let Some(h) = line.strip_prefix("# ") {
            (BlockKind::Heading, h.trim())
        } else if let Some(li) = line.strip_prefix("- ") {
            (BlockKind::ListItem, li.trim())
        } else if line.contains('|') {
            (BlockKind::Table, line)
        } else {
            (BlockKind::Paragraph, line)
        };
        blocks.push(LayoutBlock {
            kind,
            text: clean.to_string(),
            page: 1,
        });
    }
    ParsedDocument {
        source: source.to_string(),
        engine: "ocria-nano-1-fallback",
        blocks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_cpu_only_zero_vram() {
        let mut cfg = OcrConfig::default();
        assert!(cfg.validate().is_ok());
        cfg.use_gpu = true;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn converts_structured_blocks_to_markdown() {
        let doc = parse_plain_text("invoice.pdf", "# Invoice 42\n- Item A\n| Qty | Total |\nDue Friday");
        let md = doc.to_markdown();
        assert!(md.contains("# Invoice 42"));
        assert!(md.contains("- Item A"));
        assert!(md.contains("| Qty | Total |"));
        assert!(md.contains("Due Friday"));
    }
}
