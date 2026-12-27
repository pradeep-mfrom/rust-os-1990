//! Talks to `llama-server` over its Unix socket and reads the streamed answer.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use crate::{Message, Role};

const INSTRUCTIONS: &str = "You are a helpful assistant running offline on the person's own laptop. \
Answer briefly and plainly. You cannot open files, use the internet or do things on the computer. \
Words in square brackets such as [EMAIL_001] stand for private details: use them unchanged, brackets included. \
If you are not sure about something, say so.";

pub struct Answer {
    body: BufReader<Chunked<BufReader<UnixStream>>>,
}

pub fn is_ready(socket: &Path) -> bool {
    let check = || -> io::Result<bool> {
        let mut stream = connect(socket, Duration::from_secs(5))?;
        write!(stream, "GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
        let mut status = String::new();
        BufReader::new(stream).read_line(&mut status)?;
        Ok(status.contains(" 200 "))
    };
    check().unwrap_or(false)
}

/// Sends the (already filtered) conversation to the model.
pub fn ask(socket: &Path, messages: &[Message]) -> io::Result<Answer> {
    let mut body = format!(
        "{{\"stream\":true,\"chat_template_kwargs\":{{\"enable_thinking\":false}},\
         \"messages\":[{{\"role\":\"system\",\"content\":{}}}",
        json_string(INSTRUCTIONS)
    );
    for message in messages {
        let role = match message.role {
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        body.push_str(&format!(
            ",{{\"role\":\"{role}\",\"content\":{}}}",
            json_string(&message.text)
        ));
    }
    body.push_str("]}");

    // Reading a long message can take a while before the first word comes back.
    let mut stream = connect(socket, Duration::from_secs(600))?;
    write!(
        stream,
        "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    if !line.contains(" 200 ") {
        return Err(io::Error::other(format!("the model answered {}", line.trim())));
    }
    let mut chunked = false;
    loop {
        line.clear();
        reader.read_line(&mut line)?;
        let header = line.trim_end().to_ascii_lowercase();
        if header.is_empty() {
            break;
        }
        chunked |= header.starts_with("transfer-encoding:") && header.contains("chunked");
    }
    Ok(Answer {
        body: BufReader::new(Chunked {
            inner: reader,
            left: 0,
            state: if chunked { State::First } else { State::Plain },
        }),
    })
}

fn connect(socket: &Path, patience: Duration) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(patience))?;
    Ok(stream)
}

impl Answer {
    /// The next words of the answer, or `None` at the end.
    pub fn next_piece(&mut self) -> io::Result<Option<String>> {
        let mut line = String::new();
        loop {
            line.clear();
            if self.body.read_line(&mut line)? == 0 {
                return Ok(None);
            }
            let Some(event) = line.trim_end().strip_prefix("data: ") else {
                continue;
            };
            if event == "[DONE]" {
                return Ok(None);
            }
            if let Some(piece) = content(event) {
                return Ok(Some(piece));
            }
        }
    }
}

/// The text in one streamed event: the string after `"content":`.
fn content(event: &str) -> Option<String> {
    let key = "\"content\":";
    let rest = event[event.find(key)? + key.len()..].trim_start();
    let mut chars = rest.strip_prefix('"')?.chars();
    let mut text = String::new();
    let mut utf16 = Vec::new();
    loop {
        let character = chars.next()?;
        let escape = if character == '\\' { chars.next()? } else { ' ' };
        if escape == 'u' {
            let code: String = chars.by_ref().take(4).collect();
            utf16.push(u16::from_str_radix(&code, 16).ok()?);
            continue;
        }
        // Emoji come as two \u escapes, so they are decoded together.
        text.push_str(&String::from_utf16_lossy(&utf16));
        utf16.clear();
        match (character, escape) {
            ('"', _) => return Some(text),
            ('\\', 'n') => text.push('\n'),
            ('\\', 't') => text.push('\t'),
            ('\\', 'r') => text.push('\r'),
            ('\\', 'b') => text.push('\u{8}'),
            ('\\', 'f') => text.push('\u{c}'),
            ('\\', other) => text.push(other),
            (other, _) => text.push(other),
        }
    }
}

fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

enum State {
    /// The body is not chunked; it ends when the connection does.
    Plain,
    First,
    Next,
    End,
}

/// Undoes HTTP's chunked encoding.
struct Chunked<R> {
    inner: R,
    left: usize,
    state: State,
}

impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            let mut line = String::new();
            match self.state {
                State::Plain => return self.inner.read(buffer),
                State::End => return Ok(0),
                State::First => self.state = State::Next,
                State::Next => {
                    self.inner.read_line(&mut line)?; // the line end after a chunk
                    line.clear();
                }
            }
            self.inner.read_line(&mut line)?;
            let size = line.trim_end().split(';').next().unwrap_or("");
            self.left = usize::from_str_radix(size, 16)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "broken chunk"))?;
            if self.left == 0 {
                self.state = State::End;
                return Ok(0);
            }
        }
        let wanted = buffer.len().min(self.left);
        let read = self.inner.read(&mut buffer[..wanted])?;
        if read == 0 && wanted > 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= read;
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_escaped_text() {
        assert_eq!(
            content(r#"{"delta":{"content":"a \"b\"\n\\ \ud83d\ude00\u00e9!"}}"#).unwrap(),
            "a \"b\"\n\\ \u{1f600}\u{e9}!"
        );
        assert_eq!(content(r#"{"delta":{"content":null}}"#), None);
        assert_eq!(content(r#"{"delta":{}}"#), None);
        assert_eq!(content(r#"{"delta":{"content":"cut"#), None);
    }

    #[test]
    fn writes_escaped_text() {
        assert_eq!(json_string("a\"\\\n\u{1}é"), "\"a\\\"\\\\\\n\\u0001é\"");
    }
}
