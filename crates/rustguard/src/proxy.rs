//! Minimal pure-Rust local OpenAI-compatible proxy (`127.0.0.1` only).
//!
//! - Outbound: inspects incoming JSON body through `PrivacyGateway::inspect_outbound`.
//!   Hard-blocks prohibited secrets (HTTP 403) before any request leaves the host.
//! - Inbound: scans upstream response through `PrivacyGateway::inspect_inbound`
//!   to redact unexpected PII echoes or leaked credentials.
//! - Bind policy: refuses non-loopback bind addresses.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};

use crate::{AuditEvent, PrivacyGateway};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyDecision {
    pub status_code: u16,
    pub body: String,
    pub blocked: bool,
    pub events: Vec<AuditEvent>,
}

/// Evaluates an outbound JSON prompt body and returns the sanitized body or a 403 block.
pub fn handle_outbound_body(gw: &mut PrivacyGateway, body: &str) -> ProxyDecision {
    let res = gw.inspect_outbound(body);
    if res.blocked {
        return ProxyDecision {
            status_code: 403,
            body: r#"{"error":"blocked by rustguard: prohibited secret detected"}"#.to_string(),
            blocked: true,
            events: res.events,
        };
    }
    ProxyDecision {
        status_code: 200,
        body: res.text,
        blocked: false,
        events: res.events,
    }
}

/// Evaluates an inbound model response body and redacts any unexpected PII or secret echo.
pub fn handle_inbound_body(gw: &mut PrivacyGateway, body: &str) -> ProxyDecision {
    let res = gw.inspect_inbound(body);
    ProxyDecision {
        status_code: 200,
        body: res.text,
        blocked: false,
        events: res.events,
    }
}

/// Formats an audit event as a single JSONL line (never contains raw secrets or PII).
pub fn format_audit_jsonl(ev: &AuditEvent) -> String {
    let token_json = match &ev.token {
        Some(t) => format!("\"{t}\""),
        None => "null".to_string(),
    };
    format!(
        "{{\"direction\":\"{}\",\"category\":\"{:?}\",\"action\":\"{:?}\",\"token\":{}}}",
        ev.direction, ev.category, ev.action, token_json
    )
}

/// Appends raw-secret-free JSONL audit events to disk (`0600` on Unix).
pub fn append_audit_jsonl(path: &std::path::Path, events: &[AuditEvent]) -> io::Result<()> {
    use std::fs::OpenOptions;
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    for ev in events {
        writeln!(f, "{}", format_audit_jsonl(ev))?;
    }
    Ok(())
}

/// Runs a local loopback-only dry-run inspection HTTP server (echoes masked JSON back).
/// Refuses to bind to any non-loopback address.
pub fn serve_loopback_inspector(addr: &str, gw: &mut PrivacyGateway) -> io::Result<()> {
    if !(addr.starts_with("127.0.0.1:") || addr.starts_with("[::1]:")) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "rustguard proxy refuses non-loopback bind address",
        ));
    }
    let listener = TcpListener::bind(addr)?;
    for stream in listener.incoming() {
        let mut s = stream?;
        let _ = handle_connection(&mut s, gw);
    }
    Ok(())
}

fn handle_connection(stream: &mut TcpStream, gw: &mut PrivacyGateway) -> io::Result<()> {
    let mut buf = [0u8; 16 * 1024];
    let n = stream.read(&mut buf)?;
    if n == 0 {
        return Ok(());
    }
    let req = String::from_utf8_lossy(&buf[..n]);
    let body = req
        .split_once("\r\n\r\n")
        .map(|(_, b)| b)
        .unwrap_or("");
    let decision = handle_outbound_body(gw, body);
    let reason = if decision.status_code == 403 {
        "Forbidden"
    } else {
        "OK"
    };
    let resp = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        decision.status_code,
        reason,
        decision.body.len(),
        decision.body
    );
    stream.write_all(resp.as_bytes())
}

/// Runs an in-process loopback TCP self-test proving outbound PII masking (200)
/// and secret hard-blocking (403) over a real HTTP/1.1 loopback socket.
pub fn run_selftest() -> io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;

    let server = std::thread::spawn(move || -> io::Result<()> {
        let mut gw = PrivacyGateway::new(crate::PrivacyMode::Maximum);
        for _ in 0..2 {
            let (mut s, _) = listener.accept()?;
            handle_connection(&mut s, &mut gw)?;
        }
        Ok(())
    });

    // 1. PII masking -> 200 OK with tokenized placeholders
    let r1 = send_test_post(addr, r#"{"prompt":"Mail alice@example.com SSN 123-45-6789"}"#)?;
    if !r1.starts_with("HTTP/1.1 200 OK")
        || !r1.contains("[EMAIL_001]")
        || !r1.contains("[SSN_001]")
        || r1.contains("alice@example.com")
    {
        return Err(io::Error::other("proxy selftest failed outbound masking"));
    }

    // 2. Secret leak -> 403 Forbidden
    let r2 = send_test_post(addr, r#"{"prompt":"key sk-testFAKEKEY0000111122223333"}"#)?;
    if !r2.starts_with("HTTP/1.1 403 Forbidden") || r2.contains("sk-testFAKEKEY") {
        return Err(io::Error::other("proxy selftest failed secret 403 block"));
    }

    let _ = server.join();
    Ok("PROXY_SELFTEST=PASS (loopback=127.0.0.1, mask=200, secret_block=403)".to_string())
}

fn send_test_post(addr: std::net::SocketAddr, body: &str) -> io::Result<String> {
    let mut c = TcpStream::connect(addr)?;
    let req = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    c.write_all(req.as_bytes())?;
    let mut resp = String::new();
    c.read_to_string(&mut resp)?;
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PrivacyMode;

    #[test]
    fn outbound_masks_pii_and_blocks_secrets_with_403() {
        let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
        let ok = handle_outbound_body(&mut gw, r#"{"prompt":"Mail alice@example.com"}"#);
        assert_eq!(ok.status_code, 200);
        assert!(!ok.blocked);
        assert!(ok.body.contains("[EMAIL_001]"));

        let blocked = handle_outbound_body(&mut gw, r#"{"prompt":"sk-testFAKEKEY0000111122223333"}"#);
        assert_eq!(blocked.status_code, 403);
        assert!(blocked.blocked);
        assert!(!blocked.body.contains("sk-testFAKEKEY"));
    }

    #[test]
    fn inbound_redacts_echoed_pii_and_audit_jsonl_has_no_raw_secret() {
        let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
        let res = handle_inbound_body(&mut gw, r#"{"reply":"SSN is 123-45-6789"}"#);
        assert_eq!(res.status_code, 200);
        assert!(res.body.contains("[REDACTED_SSN]"));
        assert!(!res.body.contains("123-45-6789"));

        let line = format_audit_jsonl(&res.events[0]);
        assert!(line.contains("\"direction\":\"inbound\""));
        assert!(!line.contains("123-45-6789"));
    }

    #[test]
    fn refuses_non_loopback_bind() {
        let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
        assert!(serve_loopback_inspector("0.0.0.0:8080", &mut gw).is_err());
    }

    #[test]
    fn appends_audit_jsonl_without_raw_secrets() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("rustguard-audit-{nanos}.jsonl"));
        let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
        let out = handle_outbound_body(&mut gw, "SSN 123-45-6789");
        append_audit_jsonl(&p, &out.events).unwrap();
        let contents = std::fs::read_to_string(&p).unwrap();
        assert!(contents.contains("\"category\":\"Ssn\""));
        assert!(!contents.contains("123-45-6789"));
        let _ = std::fs::remove_file(&p);
    }
}
