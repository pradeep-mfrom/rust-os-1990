//! Capability-gated Unix Domain Socket IPC for `aid`.
//!
//! Protocol (single-line requests, zero external deps):
//!   `<TOKEN> <CMD> [ARGS...]\n`
//! Commands:
//!   - `PING`          -> `OK PONG`
//!   - `GUARD <text>`  -> `OK <masked>` or `BLOCKED <masked>`
//!   - `TOOLS`         -> `OK <comma-separated tool names>`
//!
//! Security invariants:
//! - Unix socket created with owner-only permissions (`0600`).
//! - Missing or wrong capability token is rejected with `ERR UNAUTHORIZED`.
//! - Uses constant-time byte comparison for capability tokens.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use aid_llm::TOOL_CATALOG;
use rustguard::{PrivacyGateway, PrivacyMode};

/// Constant-time slice equality to avoid leaking capability tokens via timing.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn handle_line(expected_token: &str, gw: &mut PrivacyGateway, line: &str) -> String {
    let trimmed = line.trim();
    let Some((tok, rest)) = trimmed.split_once(' ') else {
        return "ERR BAD_REQUEST".to_string();
    };
    if !ct_eq(tok.as_bytes(), expected_token.as_bytes()) {
        return "ERR UNAUTHORIZED".to_string();
    }
    let (cmd, arg) = rest.split_once(' ').unwrap_or((rest, ""));
    match cmd {
        "PING" => "OK PONG".to_string(),
        "TOOLS" => {
            let names: Vec<&str> = TOOL_CATALOG.iter().map(|t| t.name).collect();
            format!("OK {}", names.join(","))
        }
        "GUARD" => {
            let res = gw.inspect_outbound(arg);
            if res.blocked {
                format!("BLOCKED {}", res.text)
            } else {
                format!("OK {}", res.text)
            }
        }
        _ => "ERR UNKNOWN_CMD".to_string(),
    }
}

pub fn bind_restricted_socket(path: &Path) -> io::Result<UnixListener> {
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    let listener = UnixListener::bind(path)?;
    let mut perms = std::fs::metadata(path)?.permissions();
    perms.set_mode(0o600);
    std::fs::set_permissions(path, perms)?;
    Ok(listener)
}

/// Runs the long-lived `0600` Unix Domain Socket IPC daemon loop.
pub fn serve_socket(path: &Path, expected_token: &str) -> io::Result<()> {
    let listener = bind_restricted_socket(path)?;
    let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
    for stream in listener.incoming() {
        let mut s = stream?;
        let mut line = String::new();
        let mut reader = BufReader::new(s.try_clone()?);
        if reader.read_line(&mut line)? == 0 {
            continue;
        }
        let reply = handle_line(expected_token, &mut gw, &line);
        s.write_all(reply.as_bytes())?;
        s.write_all(b"\n")?;
    }
    Ok(())
}

/// Self-test proving `0600` socket perms, token rejection, PII masking, and secret blocking.
pub fn run_selftest() -> io::Result<String> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let sock_path = std::env::temp_dir().join(format!("aid-ipc-test-{nanos}.sock"));
    let token = "cap-test-token-01";
    let listener = bind_restricted_socket(&sock_path)?;

    let mode = std::fs::metadata(&sock_path)?.permissions().mode() & 0o777;
    if mode != 0o600 {
        let _ = std::fs::remove_file(&sock_path);
        return Err(io::Error::other("socket permissions are not 0600"));
    }

    let tok_srv = token.to_string();
    let srv = std::thread::spawn(move || -> io::Result<()> {
        let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
        for _ in 0..4 {
            let (mut s, _) = listener.accept()?;
            let mut line = String::new();
            let mut reader = BufReader::new(s.try_clone()?);
            let _ = reader.read_line(&mut line)?;
            let reply = handle_line(&tok_srv, &mut gw, &line);
            s.write_all(reply.as_bytes())?;
            s.write_all(b"\n")?;
        }
        Ok(())
    });

    let send = |msg: &str| -> io::Result<String> {
        let mut c = UnixStream::connect(&sock_path)?;
        c.write_all(msg.as_bytes())?;
        c.write_all(b"\n")?;
        let mut resp = String::new();
        BufReader::new(c).read_line(&mut resp)?;
        Ok(resp.trim().to_string())
    };

    let r_bad = send("wrong-token PING")?;
    let r_ping = send(&format!("{token} PING"))?;
    let r_mask = send(&format!("{token} GUARD Mail alice@example.com"))?;
    let r_block = send(&format!("{token} GUARD key sk-testFAKEKEY0000111122223333"))?;

    let _ = srv.join();
    let _ = std::fs::remove_file(&sock_path);

    if r_bad != "ERR UNAUTHORIZED" {
        return Err(io::Error::other("failed to reject bad token"));
    }
    if r_ping != "OK PONG" {
        return Err(io::Error::other("ping failed"));
    }
    if r_mask != "OK Mail [EMAIL_001]" {
        return Err(io::Error::other("guard mask over UDS failed"));
    }
    if !r_block.starts_with("BLOCKED ") || r_block.contains("sk-testFAKEKEY") {
        return Err(io::Error::other("secret block over UDS failed"));
    }

    Ok("IPC_SELFTEST=PASS (uds_mode=0600, bad_token=401, mask=ok, secret_block=ok)".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uds_capability_ipc_selftest_passes() {
        let msg = run_selftest().unwrap();
        assert!(msg.starts_with("IPC_SELFTEST=PASS"));
    }
}
