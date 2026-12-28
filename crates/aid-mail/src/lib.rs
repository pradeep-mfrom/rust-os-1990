//! aid-mail — Reads synced mail and writes drafts.
//!
//! Security invariants:
//! - `mbsync` fetches the mail (see `account`). This crate never talks to a mail
//!   server when the assistant uses it, and nothing in it can send mail.
//! - Everything read from a message is untrusted.

pub mod account;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mail_parser::decoders::html::html_to_text;
use mail_parser::{Message, MessageParser, PartKind};

/// Larger messages are mostly attachments; the text is at the start.
const MAX_MESSAGE: u64 = 40 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailHeader {
    pub id: String,
    pub from: String,
    pub subject: String,
    /// When it was sent, in seconds since 1970.
    pub sent: i64,
    pub date: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailMessage {
    pub header: MailHeader,
    /// Plain text without markup, scripts or styles.
    pub body_text: String,
    pub attachments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub to: String,
    pub subject: String,
    pub body: String,
    pub path: PathBuf,
}

/// One folder of mail in Maildir format, and the place for drafts.
pub struct Maildir {
    root: PathBuf,
    drafts: PathBuf,
}

impl Maildir {
    pub fn new(root: impl Into<PathBuf>, drafts: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            drafts: drafts.into(),
        }
    }

    /// Unread messages sent since `since` (seconds since 1970), newest first.
    pub fn list_unread(&self, since: i64, limit: usize) -> io::Result<Vec<MailHeader>> {
        let mut found = Vec::new();
        for path in self.files()? {
            if !is_unread(&path) {
                continue;
            }
            // One broken message should not hide the others.
            let Ok(raw) = read(&path) else { continue };
            if let Some(message) = MessageParser::default().parse(&raw) {
                let header = header(&path, &message);
                if header.sent >= since {
                    found.push(header);
                }
            }
        }
        found.sort_by_key(|header| std::cmp::Reverse(header.sent));
        found.truncate(limit);
        Ok(found)
    }

    pub fn read_message(&self, id: &str) -> io::Result<MailMessage> {
        let path = self.locate(id)?;
        let raw = read(&path)?;
        let message = parse(&raw)?;
        Ok(MailMessage {
            header: header(&path, &message),
            body_text: text(&message),
            attachments: message
                .attachments()
                .filter_map(|part| part.attachment_name().map(str::to_string))
                .collect(),
        })
    }

    /// Saves a reply for the person to check and send. Never sends anything.
    pub fn create_draft(&self, id: &str, body: &str) -> io::Result<Draft> {
        let path = self.locate(id)?;
        let raw = read(&path)?;
        let message = parse(&raw)?;
        let to = message
            .reply_to()
            .or(message.from())
            .and_then(|address| address.first())
            .and_then(|address| address.address())
            .map(one_line)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "the message has no sender"))?;
        let subject = one_line(message.subject().unwrap_or(""));
        let subject = if subject.to_ascii_lowercase().starts_with("re:") {
            subject
        } else {
            format!("Re: {subject}")
        };
        let answers = message
            .message_id()
            .map(|id| format!("In-Reply-To: <{}>\r\n", one_line(id)))
            .unwrap_or_default();

        fs::create_dir_all(&self.drafts)?;
        let path = self.drafts.join(format!("{}.eml", short_id(&path)));
        fs::write(
            &path,
            format!(
                "To: {to}\r\nSubject: {subject}\r\n{answers}X-Aid-Draft: true\r\n\
                 Content-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
            ),
        )?;
        Ok(Draft {
            to,
            subject,
            body: body.to_string(),
            path,
        })
    }

    fn files(&self) -> io::Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        for folder in ["new", "cur"] {
            match fs::read_dir(self.root.join(folder)) {
                Ok(entries) => files.extend(entries.flatten().map(|entry| entry.path()).filter(|path| path.is_file())),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(files)
    }

    /// The id only ever selects from the folder's own files, so it cannot point elsewhere.
    fn locate(&self, id: &str) -> io::Result<PathBuf> {
        self.files()?
            .into_iter()
            .find(|path| short_id(path) == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "there is no message with this id"))
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// `mbsync` puts the server's number in the file name: `1766_1.mac,U=42:2,S`.
/// That number is short enough for a small model to repeat without mistakes.
fn short_id(path: &Path) -> String {
    let name = file_name(path);
    let unique = name.split(':').next().unwrap_or(&name);
    match unique.split_once(",U=") {
        Some((_, number)) => number.split(',').next().unwrap_or(number).to_string(),
        None => unique.to_string(),
    }
}

/// The letters after `:2,` are the message's flags; S means seen.
fn is_unread(path: &Path) -> bool {
    !matches!(file_name(path).rsplit_once(":2,"), Some((_, flags)) if flags.contains('S'))
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    use io::Read;
    let mut raw = Vec::new();
    fs::File::open(path)?.take(MAX_MESSAGE).read_to_end(&mut raw)?;
    Ok(raw)
}

fn parse(raw: &[u8]) -> io::Result<Message<'_>> {
    MessageParser::default()
        .parse(raw)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "this message cannot be read"))
}

fn one_line(text: &str) -> String {
    text.replace(|c: char| c.is_control(), " ").trim().to_string()
}

fn header(path: &Path, message: &Message) -> MailHeader {
    let from = message.from().and_then(|address| address.first());
    let name = from.and_then(|from| from.name()).unwrap_or("");
    let address = from.and_then(|from| from.address()).unwrap_or("");
    MailHeader {
        id: short_id(path),
        from: one_line(&match name {
            "" => address.to_string(),
            name => format!("{name} <{address}>"),
        }),
        subject: one_line(message.subject().unwrap_or("")),
        sent: message.date().map_or(0, |date| date.to_timestamp()),
        date: message.date().map(|date| date.to_rfc3339()).unwrap_or_default(),
    }
}

fn text(message: &Message) -> String {
    let has_plain_text = matches!(message.text_body().next().map(|part| part.kind()), Some(PartKind::Text));
    let body = if has_plain_text {
        message.body_text(0).unwrap_or_default().into_owned()
    } else {
        sanitize_html(&message.body_html(0).unwrap_or_default())
    };
    let mut lines: Vec<&str> = body.lines().map(str::trim_end).collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_string()
}

/// Turns HTML into plain text and leaves out scripts and styles.
pub fn sanitize_html(html: &str) -> String {
    let mut kept = html.to_string();
    for tag in ["script", "style"] {
        loop {
            // Only ASCII changes case here, so positions stay the same.
            let lower = kept.to_ascii_lowercase();
            let Some(start) = lower.find(&format!("<{tag}")) else { break };
            let close = format!("</{tag}");
            let end = lower[start..].find(&close).map(|at| start + at + close.len());
            let end = end.and_then(|end| lower[end..].find('>').map(|at| end + at + 1));
            kept.replace_range(start..end.unwrap_or(kept.len()), " ");
        }
    }
    html_to_text(&kept).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mail(PathBuf);

    impl Mail {
        fn new(name: &str, messages: &[(&str, &str)]) -> (Self, Maildir) {
            let dir = std::env::temp_dir().join(format!("aid-mail-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            for (path, message) in messages {
                let path = dir.join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, message).unwrap();
            }
            let maildir = Maildir::new(&dir, dir.join("drafts"));
            (Self(dir), maildir)
        }
    }

    impl Drop for Mail {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const INVOICE: &str = "From: =?utf-8?q?Zo=C3=AB?= <zoe@example.com>\r\nSubject: =?utf-8?b?UmVjaG51bmcg4oKsNDI=?=\r\n\
        Date: Tue, 22 Dec 2026 10:00:00 +0100\r\nMessage-ID: <x1@example.com>\r\nContent-Type: text/html; charset=utf-8\r\n\
        Content-Transfer-Encoding: quoted-printable\r\n\r\n<style>p{color:red}</style><SCRIPT>alert(1)</SCRIPT>\
        <p>Total: =E2=82=AC42 &amp; thanks</p>";
    const OLD: &str = "From: bob@example.com\r\nSubject: Old\r\nDate: Mon, 1 Jun 2020 10:00:00 +0000\r\n\r\nhi";

    #[test]
    fn lists_unread_mail_newest_first() {
        let (_mail, maildir) = Mail::new(
            "list",
            &[
                ("new/1_1.mac,U=7", OLD),
                ("cur/2_1.mac,U=9:2,", INVOICE),
                ("cur/3_1.mac,U=8:2,RS", OLD),
            ],
        );
        let all = maildir.list_unread(0, 10).unwrap();
        assert_eq!(all.iter().map(|mail| mail.id.as_str()).collect::<Vec<_>>(), ["9", "7"]);
        assert_eq!(all[0].from, "Zoë <zoe@example.com>");
        assert_eq!(all[0].subject, "Rechnung €42");
        assert_eq!(maildir.list_unread(1_700_000_000, 10).unwrap().len(), 1);
        assert_eq!(maildir.list_unread(0, 1).unwrap().len(), 1);
    }

    #[test]
    fn reads_text_without_markup_or_scripts() {
        let (_mail, maildir) = Mail::new("read", &[("cur/2_1.mac,U=9:2,", INVOICE)]);
        assert_eq!(maildir.read_message("9").unwrap().body_text, "Total: €42 & thanks");
        assert!(maildir.read_message("../cur/2_1.mac").is_err());
        assert!(maildir.read_message("").is_err());
    }

    #[test]
    fn drafts_answer_the_sender_and_stay_here() {
        let (_mail, maildir) = Mail::new("draft", &[("cur/2_1.mac,U=9:2,", INVOICE)]);
        let draft = maildir.create_draft("9", "Paid today.\nBye").unwrap();
        assert_eq!(draft.to, "zoe@example.com");
        assert_eq!(draft.subject, "Re: Rechnung €42");
        let saved = fs::read_to_string(&draft.path).unwrap();
        assert!(saved.contains("In-Reply-To: <x1@example.com>\r\n"));
        assert!(saved.ends_with("\r\n\r\nPaid today.\nBye\r\n"));
    }

    #[test]
    fn an_unclosed_script_hides_nothing_else() {
        assert_eq!(sanitize_html("<p>a</p><script>evil("), "a");
        assert_eq!(sanitize_html("a<script>x</script >b"), "a b");
    }
}
