//! aid-mail — Safe local Maildir interface for untrusted email triage.
//!
//! Security invariants:
//! - Deterministic sync (mbsync / IMAP helper) happens OUTSIDE this crate and LLM sandbox.
//! - Provides only read-only listing/reading and draft-only creation.
//! - Never holds email credentials and NEVER auto-sends email.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailHeader {
    pub id: String,
    pub from: String,
    pub subject: String,
    pub date: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailMessage {
    pub header: MailHeader,
    /// HTML-stripped, script/style-removed plain text body (still untrusted input).
    pub body_text: String,
}

pub struct Maildir {
    root: PathBuf,
}

impl Maildir {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Lists unread messages in `<root>/new` (headers only, deterministic order).
    pub fn list_unread(&self, limit: usize) -> io::Result<Vec<MailHeader>> {
        let new_dir = self.root.join("new");
        if !new_dir.exists() {
            return Ok(Vec::new());
        }
        let mut entries: Vec<_> = fs::read_dir(&new_dir)?
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_file())
            .collect();
        entries.sort_by_key(|e| e.file_name());

        let mut out = Vec::new();
        for entry in entries.into_iter().take(limit) {
            let id = entry.file_name().to_string_lossy().to_string();
            let raw = fs::read_to_string(entry.path())?;
            out.push(parse_headers(&id, &raw));
        }
        Ok(out)
    }

    /// Reads a single message by ID (rejecting path traversal).
    pub fn read_message(&self, id: &str) -> io::Result<MailMessage> {
        validate_id(id)?;
        let path = self.locate(id)?;
        let raw = fs::read_to_string(path)?;
        let header = parse_headers(id, &raw);
        let body_raw = split_headers_body(&raw).1;
        Ok(MailMessage {
            header,
            body_text: sanitize_html(body_raw),
        })
    }

    /// Writes a reply draft to `<root>/Drafts/new/`. Never sends email.
    pub fn create_draft(&self, reply_to_id: &str, to: &str, subject: &str, body: &str) -> io::Result<PathBuf> {
        validate_id(reply_to_id)?;
        let drafts_dir = self.root.join("Drafts").join("new");
        fs::create_dir_all(&drafts_dir)?;
        let safe_to = to.replace(['\r', '\n'], "");
        let safe_subject = subject.replace(['\r', '\n'], "");
        let filename = format!("draft-{reply_to_id}.eml");
        let path = drafts_dir.join(filename);
        let content = format!(
            "To: {safe_to}\r\nSubject: Re: {safe_subject}\r\nIn-Reply-To: <{reply_to_id}>\r\nX-Aid-Draft: true\r\n\r\n{body}\r\n"
        );
        fs::write(&path, content)?;
        Ok(path)
    }

    fn locate(&self, id: &str) -> io::Result<PathBuf> {
        for sub in ["new", "cur"] {
            let p = self.root.join(sub).join(id);
            if p.is_file() {
                return Ok(p);
            }
        }
        Err(io::Error::new(io::ErrorKind::NotFound, "message not found"))
    }
}

fn validate_id(id: &str) -> io::Result<()> {
    if id.is_empty() || id.contains('/') || id.contains('\\') || id.contains("..") {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid message id"));
    }
    Ok(())
}

fn split_headers_body(raw: &str) -> (&str, &str) {
    if let Some(i) = raw.find("\r\n\r\n") {
        (&raw[..i], &raw[i + 4..])
    } else if let Some(i) = raw.find("\n\n") {
        (&raw[..i], &raw[i + 2..])
    } else {
        (raw, "")
    }
}

fn parse_headers(id: &str, raw: &str) -> MailHeader {
    let hdr = split_headers_body(raw).0;
    let mut from = String::new();
    let mut subject = String::new();
    let mut date = String::new();
    for line in hdr.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("from:") {
            let _ = v;
            from = line[5..].trim().to_string();
        } else if lower.starts_with("subject:") {
            subject = line[8..].trim().to_string();
        } else if lower.starts_with("date:") {
            date = line[5..].trim().to_string();
        }
    }
    MailHeader {
        id: id.to_string(),
        from,
        subject,
        date,
    }
}

/// Minimal HTML/script/style stripper for safer LLM ingestion.
pub fn sanitize_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    let mut skip_block: Option<&'static str> = None;
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if let Some(end_tag) = skip_block {
            if let Some(pos) = lower[i..].find(end_tag) {
                i += pos + end_tag.len();
                skip_block = None;
                continue;
            }
            break;
        }
        if bytes[i] == b'<' {
            if lower[i..].starts_with("<script") {
                skip_block = Some("</script>");
                continue;
            }
            if lower[i..].starts_with("<style") {
                skip_block = Some("</style>");
                continue;
            }
            in_tag = true;
            i += 1;
            continue;
        }
        if bytes[i] == b'>' && in_tag {
            in_tag = false;
            out.push(' ');
            i += 1;
            continue;
        }
        if !in_tag {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        } else {
            i += 1;
        }
    }

    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[allow(dead_code)]
fn _is_safe_root(p: &Path) -> bool {
    p.is_absolute()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_maildir() -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("aid-mail-test-{nanos}"));
        fs::create_dir_all(dir.join("new")).unwrap();
        dir
    }

    #[test]
    fn lists_reads_sanitizes_and_creates_draft_only() {
        let dir = temp_maildir();
        let msg = "From: alice@example.com\r\nSubject: Invoice\r\nDate: Mon, 22 Dec 2026\r\n\r\n<html><style>body{color:red}</style><script>alert(1)</script><p>Hello <b>world</b></p></html>";
        fs::write(dir.join("new").join("001.eml"), msg).unwrap();

        let md = Maildir::new(&dir);
        let list = md.list_unread(10).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].from, "alice@example.com");
        assert_eq!(list[0].subject, "Invoice");

        let read = md.read_message("001.eml").unwrap();
        assert_eq!(read.body_text, "Hello world");
        assert!(!read.body_text.contains("alert(1)"));

        let draft = md.create_draft("001.eml", "alice@example.com", "Invoice", "Received, thanks!").unwrap();
        assert!(draft.is_file());
        let draft_txt = fs::read_to_string(draft).unwrap();
        assert!(draft_txt.contains("X-Aid-Draft: true"));

        assert!(md.read_message("../secret").is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
