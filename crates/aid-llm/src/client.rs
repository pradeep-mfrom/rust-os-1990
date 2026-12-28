//! Talks to `llama-server` over a Unix socket and reads the streamed reply.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::TOOL_CATALOG;

/// A tool the model wants to use. The server holds the model to the tool's JSON
/// schema while it writes, but the arguments still count as untrusted.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reply {
    pub text: String,
    pub calls: Vec<ToolCall>,
}

impl Reply {
    /// The reply as the conversation has to repeat it back to the model.
    pub fn as_message(&self) -> Value {
        let calls: Vec<Value> = self
            .calls
            .iter()
            .map(|call| {
                json!({"id": call.id, "type": "function",
                       "function": {"name": call.name, "arguments": call.arguments}})
            })
            .collect();
        json!({"role": "assistant", "content": self.text, "tool_calls": calls})
    }
}

/// The tools with these names, as the model server wants them.
pub fn describe_tools(names: &[&str]) -> Vec<Value> {
    TOOL_CATALOG
        .iter()
        .filter(|tool| names.contains(&tool.name))
        .map(|tool| {
            let schema: Value = serde_json::from_str(tool.json_schema).expect("the catalog holds valid JSON");
            json!({"type": "function", "function": {
                "name": tool.name, "description": tool.description, "parameters": schema}})
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct Model {
    socket: PathBuf,
}

impl Model {
    pub fn new(socket: impl Into<PathBuf>) -> Self {
        Self { socket: socket.into() }
    }

    pub fn is_ready(&self) -> bool {
        let check = || -> io::Result<bool> {
            let mut stream = connect(&self.socket, Duration::from_secs(5))?;
            write!(stream, "GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
            let mut status = String::new();
            BufReader::new(stream).read_line(&mut status)?;
            Ok(status.contains(" 200 "))
        };
        check().unwrap_or(false)
    }

    /// The model is unloaded when nobody uses it. Connecting loads it again,
    /// which takes a moment.
    pub fn wait_until_ready(&self, limit: Duration) -> bool {
        let start = Instant::now();
        while !self.is_ready() {
            if start.elapsed() > limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        true
    }

    /// Sends a conversation that has already been through the privacy filter, and
    /// hands over the words of the reply as they arrive.
    pub fn ask(
        &self,
        messages: &[Value],
        tools: &[Value],
        on_text: &mut dyn FnMut(&str) -> io::Result<()>,
    ) -> io::Result<Reply> {
        let mut request = json!({
            "stream": true,
            "temperature": 0.3,
            "chat_template_kwargs": {"enable_thinking": false},
            "messages": messages,
        });
        if !tools.is_empty() {
            request["tools"] = json!(tools);
            request["parallel_tool_calls"] = json!(false);
        }
        let mut lines = self.post("/v1/chat/completions", &request)?;
        let mut reply = Reply::default();
        let mut line = String::new();
        loop {
            line.clear();
            if lines.read_line(&mut line)? == 0 {
                return Ok(reply);
            }
            let Some(event) = line.trim_end().strip_prefix("data: ") else {
                continue;
            };
            if event == "[DONE]" {
                return Ok(reply);
            }
            let event: Value = serde_json::from_str(event)?;
            if let Some(words) = add_delta(&mut reply, &event["choices"][0]["delta"]) {
                on_text(&words)?;
            }
        }
    }
}

impl Model {
    fn post(&self, path: &str, request: &Value) -> io::Result<Body> {
        let body = request.to_string();
        // Reading a long message can take a while before the first word comes back.
        let mut stream = connect(&self.socket, Duration::from_secs(600))?;
        write!(
            stream,
            "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )?;
        open_body(stream)
    }

    /// The meaning of each text as numbers, from an embedding model.
    pub fn embed(&self, texts: &[String]) -> io::Result<Vec<Vec<f32>>> {
        let mut answer = String::new();
        self.post("/v1/embeddings", &json!({"input": texts}))?.read_to_string(&mut answer)?;
        let answer: Value = serde_json::from_str(&answer)?;
        let vector = |entry: &Value| -> Option<Vec<f32>> {
            entry["embedding"].as_array()?.iter().map(|number| Some(number.as_f64()? as f32)).collect()
        };
        let vectors: Option<Vec<_>> = answer["data"].as_array().and_then(|data| data.iter().map(vector).collect());
        vectors
            .filter(|vectors| vectors.len() == texts.len())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "unexpected answer from the embedding model"))
    }
}

/// Adds one streamed piece to the reply and returns its text, if it has any.
fn add_delta(reply: &mut Reply, delta: &Value) -> Option<String> {
    for part in delta["tool_calls"].as_array().into_iter().flatten() {
        let index = part["index"].as_u64().unwrap_or(0) as usize;
        if index > 7 {
            continue;
        }
        if reply.calls.len() <= index {
            reply.calls.resize_with(index + 1, ToolCall::default);
        }
        let call = &mut reply.calls[index];
        if let Some(id) = part["id"].as_str() {
            call.id = id.to_string();
        }
        call.name.push_str(part["function"]["name"].as_str().unwrap_or(""));
        call.arguments.push_str(part["function"]["arguments"].as_str().unwrap_or(""));
    }
    let words = delta["content"].as_str().filter(|words| !words.is_empty())?;
    reply.text.push_str(words);
    Some(words.to_string())
}

fn connect(socket: &Path, patience: Duration) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(patience))?;
    Ok(stream)
}

type Body = BufReader<Chunked<BufReader<UnixStream>>>;

fn open_body(stream: UnixStream) -> io::Result<Body> {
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
    Ok(BufReader::new(Chunked {
        inner: reader,
        left: 0,
        state: if chunked { State::First } else { State::Plain },
    }))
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
    fn puts_streamed_pieces_together() {
        let mut reply = Reply::default();
        let mut add = |delta: Value| add_delta(&mut reply, &delta);
        assert_eq!(add(json!({"role": "assistant", "content": null})), None);
        assert_eq!(add(json!({"content": "Let me look. "})), Some("Let me look. ".into()));
        add(json!({"tool_calls": [{"index": 0, "id": "a1", "function": {"name": "mail_read", "arguments": ""}}]}));
        add(json!({"tool_calls": [{"index": 0, "function": {"arguments": "{\"id\":"}}]}));
        add(json!({"tool_calls": [{"index": 0, "function": {"arguments": "\"4\"}"}}]}));
        assert_eq!(reply.text, "Let me look. ");
        assert_eq!(reply.calls.len(), 1);
        assert_eq!(reply.calls[0].name, "mail_read");
        assert_eq!(reply.calls[0].arguments, r#"{"id":"4"}"#);
    }

    #[test]
    fn describes_only_the_tools_asked_for() {
        let tools = describe_tools(&["mail_read", "bash"]);
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["function"]["parameters"]["required"][0], "id");
    }
}
