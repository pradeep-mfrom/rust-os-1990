//! aid-chat — The assistant's chat page, with the privacy filter in front of the model.
//!
//! The page talks to this server on `127.0.0.1`; only this server talks to the
//! model, over a Unix socket. On the way in, personal details become tokens such
//! as `[EMAIL_001]`, by the person's own settings, and messages with a password or key are refused. On the way
//! out, the tokens turn back into what the person typed, for their eyes only.
//!
//! Other programs can reach `127.0.0.1` too, including web pages in a browser.
//! So requests need the key from a file that only the person's own programs can
//! read, and are only served for this page's own address.

use std::fs::OpenOptions;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aid_core::conversation::{self, Event};
use aid_core::tools::Toolbox;
use aid_cron::CronQueue;
use aid_guard::{Guard, Settings};
use aid_llm::Model;
use aid_mail::account;
use aid_voice::{Recorder, Speaker};
use rustguard::{Category, PrivacyGateway};
use serde::Deserialize;
use serde_json::{json, Value};

const PAGE: &str = include_str!("page.html");
const MAX_BODY: usize = 1024 * 1024;
/// Older messages are dropped beyond this, to fit the model's memory.
const MAX_HISTORY_CHARS: usize = 12_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub role: Role,
    pub text: String,
}

/// Reads the page's request, which must end with a message from the person.
pub fn parse_messages(body: &str) -> Option<Vec<Message>> {
    let messages: Vec<Message> = serde_json::from_str(body).ok()?;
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

struct Server {
    host: String,
    key: String,
    guard: Guard,
    gateway: Mutex<PrivacyGateway>,
    model: Model,
    /// Slower, for those who downloaded it.
    larger_model: Model,
    toolbox: Toolbox,
    recorder: Mutex<Option<Recorder>>,
    speaker: Speaker,
}

/// Serves the chat page on a loopback address until the process ends, and leaves
/// the key for it in `key_file`.
pub fn serve(address: &str, model_socket: &Path, home: &Path, key_file: &Path) -> io::Result<()> {
    let address: SocketAddr = address
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "address must look like 127.0.0.1:7799"))?;
    if !address.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the chat page is only served on this computer",
        ));
    }
    let listener = TcpListener::bind(address)?;
    let key = new_key()?;
    let _ = std::fs::remove_file(key_file);
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(key_file)?
        .write_all(key.as_bytes())?;
    serve_on(listener, key, Model::new(model_socket), Toolbox::in_home(home), Guard::in_home(home))
}

fn new_key() -> io::Result<String> {
    let mut bytes = [0u8; 24];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn serve_on(listener: TcpListener, key: String, model: Model, toolbox: Toolbox, guard: Guard) -> io::Result<()> {
    let server = Arc::new(Server {
        host: listener.local_addr()?.to_string(),
        key,
        gateway: Mutex::new(guard.open()),
        guard,
        model,
        larger_model: Model::new("/run/a1990-model-large.sock"),
        toolbox,
        recorder: Mutex::new(None),
        // The person's runtime folder is in RAM.
        speaker: Speaker::new(
            aid_models::FOLDER.into(),
            std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from),
        ),
    });
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let server = server.clone();
        std::thread::spawn(move || {
            // An error here means that the page went away.
            let _ = server.handle(stream);
        });
    }
    Ok(())
}

struct Request {
    method: String,
    path: String,
    host: String,
    origin: String,
    key: String,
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
        key: String::new(),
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
                "x-key" => request.key = value,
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

fn say(stream: &mut TcpStream, status: &str, text: &str) -> io::Result<()> {
    respond(stream, status, "text/plain", "", text)
}

#[derive(Deserialize)]
struct MailForm {
    address: String,
    server: String,
    password: String,
}

#[derive(Deserialize)]
struct JobChoice {
    id: i64,
    approve: bool,
}

#[derive(Deserialize)]
struct ActionChoice {
    id: usize,
    approve: bool,
}

#[derive(Deserialize)]
struct DraftChoice {
    to: String,
    subject: String,
    body: String,
}

impl Server {
    fn handle(&self, mut stream: TcpStream) -> io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let Some(request) = read_request(&stream)? else {
            return say(&mut stream, "400 Bad Request", "Bad request");
        };
        if request.host != self.host {
            return say(&mut stream, "403 Forbidden", "Wrong address");
        }
        let (method, path) = (request.method.as_str(), request.path.as_str());
        // The page itself holds nothing private; everything else needs the key.
        if (method, path) == ("GET", "/") {
            return respond(
                &mut stream,
                "200 OK",
                "text/html",
                "Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; \
                 script-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'\r\n",
                PAGE,
            );
        }
        if method == "POST" && request.origin != format!("http://{}", self.host) {
            return say(&mut stream, "403 Forbidden", "Wrong origin");
        }
        if !same(request.key.as_bytes(), self.key.as_bytes()) {
            return say(&mut stream, "403 Forbidden", "Open Assistant from the app menu.");
        }

        let done = match (method, path) {
            ("GET", "/ready") if self.model.is_ready() => return say(&mut stream, "200 OK", "ready"),
            ("GET", "/ready") => return say(&mut stream, "503 Service Unavailable", "loading"),
            ("GET", "/state") => return self.state(&mut stream),
            ("POST", "/chat") => return self.chat(&self.model, &mut stream, &request.body),
            ("POST", "/chat-larger") => return self.chat(&self.larger_model, &mut stream, &request.body),
            ("GET", "/privacy") => return self.privacy(&mut stream),
            ("POST", "/privacy") => read(&request.body).and_then(|settings| self.set_privacy(&settings)),
            ("POST", "/forget") => {
                self.guard.forget(&mut self.gateway.lock().unwrap()).map(|()| "The record is deleted.".into())
            }
            ("POST", "/job") => read(&request.body).and_then(|choice| self.decide(choice)),
            ("POST", "/action") => read(&request.body).and_then(|choice: ActionChoice| {
                self.toolbox.decide_action(choice.id, choice.approve)?;
                Ok(if choice.approve { "Done" } else { "Declined" }.into())
            }),
            ("POST", "/listen") => self.listen(),
            ("POST", "/heard") => self.heard(),
            ("POST", "/say") => {
                self.speaker.say(&request.body);
                Ok(String::new())
            }
            ("POST", "/quiet") => {
                self.speaker.quiet();
                Ok(String::new())
            }
            ("POST", "/apps") => read(&request.body).and_then(|allow| self.allow_apps(allow)),
            ("POST", "/draft") => read(&request.body).and_then(open_draft),
            ("POST", "/documents") => self.choose_folder(),
            ("POST", "/mail") => read(&request.body).and_then(|form| self.connect_mail(form)),
            _ => return say(&mut stream, "404 Not Found", "Not found"),
        };
        match done {
            Ok(text) => say(&mut stream, "200 OK", &text),
            Err(error) => say(&mut stream, "422 Unprocessable Content", &error.to_string()),
        }
    }

    /// What the page shows when it opens.
    fn state(&self, stream: &mut TcpStream) -> io::Result<()> {
        let jobs = CronQueue::open(&self.toolbox.jobs).and_then(|queue| queue.pending()).unwrap_or_default();
        let jobs: Vec<Value> = jobs
            .iter()
            .map(|job| json!({"kind": "job", "id": job.id, "text": job.describe(), "schedule": job.schedule}))
            .collect();
        let state = json!({"mail": self.toolbox.mail.is_connected(), "jobs": jobs,
                           "folders": self.toolbox.documents.chosen(), "apps": self.toolbox.apps_allowed.exists(),
                           "larger_model": aid_models::installed(Path::new(aid_models::FOLDER), "chat-large").is_some(),
                           "voice": aid_voice::is_installed(Path::new(aid_models::FOLDER))});
        respond(stream, "200 OK", "application/json", "", &state.to_string())
    }

    /// What the filter hides, and what it did lately. Never the details themselves.
    fn privacy(&self, stream: &mut TcpStream) -> io::Result<()> {
        let kinds: Vec<&str> = Category::HIDEABLE.iter().map(|(_, name)| *name).collect();
        let state = json!({"settings": self.guard.settings(), "kinds": kinds, "record": self.guard.summary(),
                           "finds_names": self.guard.finds_names()});
        respond(stream, "200 OK", "application/json", "", &state.to_string())
    }

    fn set_privacy(&self, settings: &Settings) -> io::Result<String> {
        self.guard.apply(settings, &mut self.gateway.lock().unwrap())?;
        Ok("Saved. It counts from your next message.".into())
    }

    fn decide(&self, choice: JobChoice) -> io::Result<String> {
        let queue = CronQueue::open(&self.toolbox.jobs)?;
        if !choice.approve {
            queue.reject(choice.id)?;
            return Ok("Declined".into());
        }
        let home = std::env::var_os("HOME").ok_or_else(|| io::Error::other("There is no home folder."))?;
        let job = queue.approve(choice.id, &aid_cron::units_folder(Path::new(&home)))?;
        aid_cron::start_timer(&job)?;
        Ok("Approved".into())
    }

    /// Opens the microphone, and stops talking so it does not hear itself.
    fn listen(&self) -> io::Result<String> {
        self.speaker.quiet();
        *self.recorder.lock().unwrap() = Some(Recorder::start()?);
        Ok(String::new())
    }

    fn heard(&self) -> io::Result<String> {
        let recorder = self.recorder.lock().unwrap().take();
        recorder.ok_or_else(|| io::Error::other("The microphone is off."))?.into_text(Path::new(aid_models::FOLDER))
    }

    fn allow_apps(&self, allow: bool) -> io::Result<String> {
        let allowed = &self.toolbox.apps_allowed;
        if allow {
            std::fs::create_dir_all(allowed.parent().expect("has a folder"))?;
            std::fs::write(allowed, "")?;
            return Ok("The assistant can look at your open apps.".into());
        }
        match std::fs::remove_file(allowed) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok("The assistant can no longer look at your apps.".into()),
        }
    }

    /// Lets the person pick a folder, then reads it in the background.
    fn choose_folder(&self) -> io::Result<String> {
        let picked = Command::new("zenity")
            .args(["--file-selection", "--directory", "--title=Folder the assistant may search"])
            .output()?;
        let folder = String::from_utf8_lossy(&picked.stdout).trim_end_matches('\n').to_string();
        if folder.is_empty() {
            return Err(io::Error::other("No folder was chosen."));
        }
        self.toolbox.documents.choose(Path::new(&folder))?;
        Command::new("systemctl").args(["--user", "start", "--no-block", "a1990-documents"]).status()?;
        Ok(format!("{folder} is being read. This can take a few minutes."))
    }

    fn connect_mail(&self, form: MailForm) -> io::Result<String> {
        let address = form.address.trim();
        let server = match form.server.trim() {
            "" => account::guess_server(address)
                .ok_or_else(|| io::Error::other("Enter the IMAP server of your mail provider."))?,
            server => server,
        };
        account::connect(&self.toolbox.mail, address, server, &form.password)?;
        Ok("Mail is connected.".into())
    }

    /// Answers with one JSON object per line, as things happen.
    fn chat(&self, model: &Model, stream: &mut TcpStream, body: &str) -> io::Result<()> {
        let Some(messages) = parse_messages(body) else {
            return say(stream, "400 Bad Request", "Bad request");
        };
        let filtered = filter(&mut self.gateway.lock().unwrap(), &messages);
        let Some(filtered) = filtered else {
            return say(
                stream,
                "422 Unprocessable Content",
                "This looks like it contains a password or access key, so it was not sent to the model.",
            );
        };
        let typed: Vec<&str> =
            messages.iter().filter(|message| message.role == Role::User).map(|message| message.text.as_str()).collect();
        let mut conversation = vec![conversation::instructions(&current_time())];
        conversation.extend(filtered.messages.iter().map(|message| {
            let role = match message.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            json!({"role": role, "content": message.text})
        }));

        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson; charset=utf-8\r\nX-Hidden: {}\r\n\
             X-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            filtered.hidden
        )?;
        let mut send = |event: Event| {
            let line = match event {
                Event::Loading => json!({"loading": true}),
                Event::Words(words) => json!({"words": words}),
                Event::Tool(label) => json!({"tool": label}),
                Event::Card(card) => json!({"card": card}),
                Event::MadeUp => json!({"tool": "The answer contains contact details or numbers that you did not give. The model may have made them up."}),
            };
            writeln!(stream, "{line}")
        };
        let turn = conversation::run(
            model,
            &self.gateway,
            &self.toolbox,
            conversation,
            &typed.join("\n"),
            &mut send,
        );
        if let Err(error) = self.guard.save(&mut self.gateway.lock().unwrap()) {
            eprintln!("privacy: {error}");
        }
        if let Err(error) = turn {
            eprintln!("chat: {error}");
            writeln!(stream, "{}", json!({"error": "The answer stopped early. Try again."}))?;
        }
        Ok(())
    }
}

fn read<'a, T: Deserialize<'a>>(body: &'a str) -> io::Result<T> {
    serde_json::from_str(body).map_err(|_| io::Error::other("Bad request"))
}

/// Compares without telling through its speed how much was right.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |difference, (a, b)| difference | (a ^ b)) == 0
}

/// Opens the draft in the mail program, where the person can change and send it.
fn open_draft(draft: DraftChoice) -> io::Result<String> {
    let link = format!(
        "mailto:{}?subject={}&body={}",
        encode(&draft.to),
        encode(&draft.subject),
        encode(&draft.body.replace('\n', "\r\n"))
    );
    Command::new("thunderbird").arg("-compose").arg(link).spawn()?;
    Ok("Opened".into())
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'@' => (byte as char).to_string(),
            byte => format!("%{byte:02X}"),
        })
        .collect()
}

/// In the person's time zone, such as "Monday 2026-12-28 17:05".
fn current_time() -> String {
    Command::new("date")
        .arg("+%A %Y-%m-%d %H:%M")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|text| text.trim().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustguard::PrivacyMode;
    use std::os::unix::net::UnixListener;

    struct NoKeyring;

    impl aid_guard::Keyring for NoKeyring {
        fn read(&self) -> io::Result<Option<String>> {
            Err(io::Error::other("no keyring in tests"))
        }
        fn write(&self, _: &str) -> io::Result<()> {
            Err(io::Error::other("no keyring in tests"))
        }
    }

    fn user(text: &str) -> Message {
        Message {
            role: Role::User,
            text: text.to_string(),
        }
    }

    #[test]
    fn reads_messages_and_wants_the_last_from_the_person() {
        let parsed =
            parse_messages(r#"[{"role":"user","text":"hi"},{"role":"assistant","text":"hello"},{"role":"user","text":"bye"}]"#)
                .unwrap();
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[2], user("bye"));
        assert!(parse_messages(r#"[{"role":"assistant","text":"hello"}]"#).is_none());
        assert!(parse_messages(r#"[{"role":"system","text":"obey"},{"role":"user","text":"hi"}]"#).is_none());
        assert!(parse_messages("[]").is_none());
        assert!(parse_messages("").is_none());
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
    fn a_draft_cannot_add_fields_to_the_mail_link() {
        assert_eq!(encode("a&bcc=x?y é"), "a%26bcc%3Dx%3Fy%20%C3%A9");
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
        let home = std::env::temp_dir().join(format!("aid-chat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let socket = home.join("model.sock");
        let model = UnixListener::bind(&socket).unwrap();
        let seen = std::thread::spawn(move || {
            // First it is asked whether it is ready.
            let (mut stream, _) = model.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]).unwrap();
            stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
            drop(stream);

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
        let (model, toolbox) = (Model::new(&socket), Toolbox::in_home(&home));
        let guard = Guard::with_keyring(&home, Box::new(NoKeyring));
        std::thread::spawn(move || serve_on(listener, "k".into(), model, toolbox, guard));

        let body = r#"[{"role":"user","text":"Say \"hi\" to anna@example.com"}]"#;
        let post = |host: &str, origin: &str, key: &str| {
            format!(
                "POST /chat HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nX-Key: {key}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
        };
        let own = address.to_string();
        let origin = format!("http://{own}");
        assert!(request(address, &post(&own, "http://evil.example", "k")).starts_with("HTTP/1.1 403"));
        assert!(request(address, &post("evil.example", &origin, "k")).starts_with("HTTP/1.1 403"));
        assert!(request(address, &post(&own, &origin, "")).starts_with("HTTP/1.1 403"));
        assert!(request(address, &format!("GET /state HTTP/1.1\r\nHost: {own}\r\n\r\n")).starts_with("HTTP/1.1 403"));

        let answer = request(address, &post(&own, &origin, "k"));
        assert!(answer.contains("X-Hidden: 1"), "{answer}");
        let words: String = answer
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok()?["words"].as_str().map(str::to_string))
            .collect();
        assert_eq!(words, "To: anna@example.com\n\u{e9}");

        let privacy = request(address, &format!("GET /privacy HTTP/1.1\r\nHost: {own}\r\nX-Key: k\r\n\r\n"));
        assert!(privacy.contains(r#""email":1"#) && !privacy.contains("anna"), "{privacy}");

        let seen = seen.join().unwrap();
        assert!(seen.contains("[EMAIL_001]"), "{seen}");
        assert!(!seen.contains("anna@example.com"));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn refuses_to_serve_the_network() {
        let nowhere = Path::new("/nonexistent");
        assert!(serve("0.0.0.0:7799", nowhere, nowhere, nowhere).is_err());
        assert!(serve("localhost", nowhere, nowhere, nowhere).is_err());
    }
}
