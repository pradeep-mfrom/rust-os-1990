//! aid-chat — The assistant's chat page, with the privacy filter in front of the model.
//!
//! The page talks to this server on `127.0.0.1`; only this server talks to the
//! model, over a Unix socket. On the way in, personal details become tokens such
//! as `[EMAIL_001]` and messages with a password or key are refused. On the way
//! out, the tokens turn back into what the person typed, for their eyes only.
//!
//! Other programs can reach `127.0.0.1` too, including web pages in a browser, so
//! requests are only served for this page's own address.

mod upstream;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustguard::{PrivacyGateway, PrivacyMode};

const PAGE: &str = include_str!("page.html");
const MAX_BODY: usize = 1024 * 1024;
/// Older messages are dropped beyond this, to fit the model's memory.
const MAX_HISTORY_CHARS: usize = 16_000;
/// Between messages, and between a message's role and its text, in a request.
const SEPARATOR: char = '\u{1e}';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    pub text: String,
}

/// Reads the page's request: `u<text>` or `a<text>` for each message.
pub fn parse_messages(body: &str) -> Option<Vec<Message>> {
    let messages: Vec<Message> = body
        .split(SEPARATOR)
        .map(|part| {
            let role = match part.chars().next()? {
                'u' => Role::User,
                'a' => Role::Assistant,
                _ => return None,
            };
            Some(Message {
                role,
                text: part[1..].to_string(),
            })
        })
        .collect::<Option<_>>()?;
    matches!(messages.last(), Some(m) if m.role == Role::User).then_some(messages)
}

pub struct Filtered {
    pub messages: Vec<Message>,
    /// How many personal details in the newest message were replaced.
    pub hidden: usize,
}

/// Passes every message through the privacy filter. `None` means refused.
pub fn filter(gateway: &mut PrivacyGateway, messages: &[Message]) -> Option<Filtered> {
    let mut kept = Vec::new();
    let mut chars = 0;
    let mut hidden = 0;
    for (age, message) in messages.iter().rev().enumerate() {
        chars += message.text.chars().count();
        if age > 0 && chars > MAX_HISTORY_CHARS {
            break;
        }
        let checked = gateway.inspect_outbound(&message.text);
        if checked.blocked {
            return None;
        }
        if age == 0 {
            hidden = checked.events.len();
        }
        kept.push(Message {
            role: message.role,
            text: checked.text,
        });
    }
    kept.reverse();
    Some(Filtered {
        messages: kept,
        hidden,
    })
}

/// How much of `text` can be shown now. A token that is still being written, such
/// as `[EMAIL_0`, has to wait for its end before it can be turned back.
pub fn ready_length(text: &str) -> usize {
    match text.rfind('[') {
        Some(start) if !text[start..].contains(']') && text.len() - start < 24 => start,
        _ => text.len(),
    }
}

/// Serves the chat page on a loopback address until the process ends.
pub fn serve(address: &str, model_socket: &Path) -> io::Result<()> {
    let address: SocketAddr = address
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "address must look like 127.0.0.1:7799"))?;
    if !address.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the chat page is only served on this computer",
        ));
    }
    serve_on(TcpListener::bind(address)?, model_socket)
}

fn serve_on(listener: TcpListener, model_socket: &Path) -> io::Result<()> {
    let host = listener.local_addr()?.to_string();
    let gateway = Arc::new(Mutex::new(PrivacyGateway::new(PrivacyMode::Maximum)));
    let model_socket: Arc<PathBuf> = Arc::new(model_socket.to_path_buf());
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let (host, gateway, model_socket) = (host.clone(), gateway.clone(), model_socket.clone());
        std::thread::spawn(move || {
            // An error here means that the page went away.
            let _ = handle(stream, &host, &gateway, &model_socket);
        });
    }
    Ok(())
}

struct Request {
    method: String,
    path: String,
    host: String,
    origin: String,
    body: String,
}

fn read_request(stream: &TcpStream) -> io::Result<Option<Request>> {
    let mut reader = BufReader::new(stream.take((MAX_BODY + 64 * 1024) as u64));
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut words = line.split_whitespace();
    let (Some(method), Some(path)) = (words.next(), words.next()) else {
        return Ok(None);
    };
    let mut request = Request {
        method: method.to_string(),
        path: path.to_string(),
        host: String::new(),
        origin: String::new(),
        body: String::new(),
    };
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 {
            return Ok(None);
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            let value = value.trim().to_string();
            match name.to_ascii_lowercase().as_str() {
                "host" => request.host = value,
                "origin" => request.origin = value,
                "content-length" => length = value.parse().unwrap_or(usize::MAX),
                _ => {}
            }
        }
    }
    if length > MAX_BODY {
        return Ok(None);
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    match String::from_utf8(body) {
        Ok(body) => Ok(Some(Request { body, ..request })),
        Err(_) => Ok(None),
    }
}

fn respond(stream: &mut TcpStream, status: &str, kind: &str, extra: &str, body: &str) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\n\
         X-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\n{extra}Connection: close\r\n\r\n{body}",
        body.len()
    )
}

fn handle(
    mut stream: TcpStream,
    host: &str,
    gateway: &Mutex<PrivacyGateway>,
    model_socket: &Path,
) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let Some(request) = read_request(&stream)? else {
        return respond(&mut stream, "400 Bad Request", "text/plain", "", "Bad request");
    };
    if request.host != host {
        return respond(&mut stream, "403 Forbidden", "text/plain", "", "Wrong address");
    }

    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/") => respond(
            &mut stream,
            "200 OK",
            "text/html",
            "Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; \
             script-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'\r\n",
            PAGE,
        ),
        ("GET", "/ready") if upstream::is_ready(model_socket) => {
            respond(&mut stream, "200 OK", "text/plain", "", "ready")
        }
        ("GET", "/ready") => respond(&mut stream, "503 Service Unavailable", "text/plain", "", "loading"),
        ("POST", "/chat") if request.origin == format!("http://{host}") => {
            chat(&mut stream, &request.body, gateway, model_socket)
        }
        ("POST", "/chat") => respond(&mut stream, "403 Forbidden", "text/plain", "", "Wrong origin"),
        _ => respond(&mut stream, "404 Not Found", "text/plain", "", "Not found"),
    }
}

fn chat(
    stream: &mut TcpStream,
    body: &str,
    gateway: &Mutex<PrivacyGateway>,
    model_socket: &Path,
) -> io::Result<()> {
    let Some(messages) = parse_messages(body) else {
        return respond(stream, "400 Bad Request", "text/plain", "", "Bad request");
    };
    let filtered = filter(&mut gateway.lock().unwrap(), &messages);
    let Some(filtered) = filtered else {
        return respond(
            stream,
            "422 Unprocessable Content",
            "text/plain",
            "",
            "This looks like it contains a password or access key, so it was not sent to the model.",
        );
    };
    let mut answer = match upstream::ask(model_socket, &filtered.messages) {
        Ok(answer) => answer,
        Err(_) => {
            return respond(
                stream,
                "503 Service Unavailable",
                "text/plain",
                "",
                "The model is not running. Close this window and open Assistant again.",
            )
        }
    };

    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nX-Hidden: {}\r\n\
         X-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        filtered.hidden
    )?;
    let mut waiting = String::new();
    while let Some(piece) = answer.next_piece()? {
        waiting.push_str(&piece);
        let ready: String = waiting.drain(..ready_length(&waiting)).collect();
        send_restored(stream, gateway, &ready)?;
    }
    send_restored(stream, gateway, &waiting)
}

fn send_restored(stream: &mut TcpStream, gateway: &Mutex<PrivacyGateway>, text: &str) -> io::Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    // Approved: it goes back to the person who typed it, on this screen only.
    let restored = gateway.lock().unwrap().restore_local(text, true);
    stream.write_all(restored.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    fn user(text: &str) -> Message {
        Message {
            role: Role::User,
            text: text.to_string(),
        }
    }

    #[test]
    fn reads_messages_and_wants_the_last_from_the_person() {
        let parsed = parse_messages("uhi\u{1e}ahello\u{1e}ubye").unwrap();
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[1].role, Role::Assistant);
        assert_eq!(parsed[2], user("bye"));
        assert!(parse_messages("uhi\u{1e}ahello").is_none());
        assert!(parse_messages("").is_none());
        assert!(parse_messages("\u{e9}x").is_none());
    }

    #[test]
    fn hides_personal_details_and_refuses_keys() {
        let mut gateway = PrivacyGateway::new(PrivacyMode::Maximum);
        let filtered = filter(&mut gateway, &[user("Write to\nanna@example.com")]).unwrap();
        assert_eq!(filtered.messages[0].text, "Write to\n[EMAIL_001]");
        assert_eq!(filtered.hidden, 1);
        assert!(filter(&mut gateway, &[user("sk-testFAKEKEY0000111122223333")]).is_none());
    }

    #[test]
    fn drops_old_messages_but_never_the_newest() {
        let mut gateway = PrivacyGateway::new(PrivacyMode::Maximum);
        let long = "a".repeat(MAX_HISTORY_CHARS + 1);
        let filtered = filter(&mut gateway, &[user("old"), user(&long)]).unwrap();
        assert_eq!(filtered.messages.len(), 1);
        assert_eq!(filtered.messages[0].text, long);
    }

    #[test]
    fn waits_for_a_token_to_finish() {
        assert_eq!(ready_length("Mail [EMAIL_0"), 5);
        assert_eq!(ready_length("Mail [EMAIL_001] now"), 20);
        assert_eq!(ready_length("no tokens"), 9);
        let list = "[a very long bracket that is no token at all";
        assert_eq!(ready_length(list), list.len());
    }

    fn request(address: SocketAddr, text: &str) -> String {
        let mut stream = TcpStream::connect(address).unwrap();
        stream.write_all(text.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    /// The whole way: page, filter, a stand-in model, and back.
    #[test]
    fn the_model_never_sees_the_address_but_the_person_does() {
        let socket = std::env::temp_dir().join(format!("aid-chat-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let model = UnixListener::bind(&socket).unwrap();
        let seen = std::thread::spawn(move || {
            let (mut stream, _) = model.accept().unwrap();
            let mut seen = Vec::new();
            let mut buffer = [0; 4096];
            while !seen.ends_with(b"}") {
                let n = stream.read(&mut buffer).unwrap();
                seen.extend_from_slice(&buffer[..n]);
            }
            // The token arrives in two pieces, in chunks that split the lines.
            let events = "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":null}}]}\n\n\
                          data: {\"choices\":[{\"delta\":{\"content\":\"To: [EMA\"}}]}\n\n\
                          data: {\"choices\":[{\"delta\":{\"content\":\"IL_001]\\n\\u00e9\"}}]}\n\n\
                          data: [DONE]\n\n";
            let mut answer = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            for chunk in events.as_bytes().chunks(50) {
                write!(answer, "{:x}\r\n", chunk.len()).unwrap();
                answer.extend_from_slice(chunk);
                answer.extend_from_slice(b"\r\n");
            }
            answer.extend_from_slice(b"0\r\n\r\n");
            // In one go: the reader may hang up as soon as it has seen [DONE].
            stream.write_all(&answer).unwrap();
            String::from_utf8(seen).unwrap()
        });

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let path = socket.clone();
        std::thread::spawn(move || serve_on(listener, &path));

        let body = "uSay \"hi\" to anna@example.com";
        let post = |host: &str, origin: &str| {
            format!(
                "POST /chat HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
        };
        let own = address.to_string();
        assert!(request(address, &post(&own, "http://evil.example")).starts_with("HTTP/1.1 403"));
        assert!(request(address, &post("evil.example", &format!("http://{own}"))).starts_with("HTTP/1.1 403"));

        let answer = request(address, &post(&own, &format!("http://{own}")));
        assert!(answer.contains("X-Hidden: 1"), "{answer}");
        assert!(answer.ends_with("To: anna@example.com\n\u{e9}"), "{answer}");

        let seen = seen.join().unwrap();
        assert!(seen.contains("Say \\\"hi\\\" to [EMAIL_001]"), "{seen}");
        assert!(!seen.contains("anna@example.com"));
        let _ = std::fs::remove_file(&socket);
    }

    #[test]
    fn refuses_to_serve_the_network() {
        assert!(serve("0.0.0.0:7799", Path::new("/nonexistent")).is_err());
        assert!(serve("localhost", Path::new("/nonexistent")).is_err());
    }
}
