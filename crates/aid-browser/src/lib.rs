//! aid-browser — Reads web pages for the assistant through `moli`, a headless
//! browser written in Rust.
//!
//! Security invariants:
//! - `moli` runs as a system service of its own (config/nixos/web-reader.nix): a
//!   throwaway user, a throwaway profile, no access to home folders, and no route
//!   to this computer or the home network. It shares nothing with Firefox.
//! - This crate only hands an address over a Unix socket and reads text back.
//! - The text is untrusted.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

/// Far more than the model can read at once.
const MAX_PAGE: u64 = 400_000;

/// Fetches a public page as Markdown.
pub fn fetch(socket: &Path, url: &str) -> io::Result<String> {
    validate_url(url, false).map_err(io::Error::other)?;
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(Duration::from_secs(90)))?;
    writeln!(stream, "{}", url.trim())?;
    let mut page = Vec::new();
    stream.take(MAX_PAGE).read_to_end(&mut page)?;
    let page = String::from_utf8_lossy(&page).trim().to_string();
    if page.is_empty() {
        return Err(io::Error::other("The page could not be opened."));
    }
    Ok(page)
}

pub fn validate_url(url: &str, allow_private_lan: bool) -> Result<(), &'static str> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        r
    } else {
        return Err("rejected: only http:// and https:// URLs are allowed");
    };
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("rejected: an address has no spaces");
    }
    let host = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    if host.contains('@') || host.starts_with('[') {
        return Err("rejected: name the site by its host name");
    }
    let host = host.split(':').next().unwrap_or("");
    if host.is_empty() {
        return Err("rejected: empty host");
    }
    if !allow_private_lan && is_private_host(host) {
        return Err("rejected: loopback/private LAN host blocked by SSRF policy");
    }
    Ok(())
}

fn is_private_host(host: &str) -> bool {
    host == "localhost"
        || host == "0.0.0.0"
        || host.starts_with("127.")
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("169.254.")
        || host.ends_with(".local")
        || is_172_private(host)
}

fn is_172_private(host: &str) -> bool {
    let mut parts = host.split('.');
    if parts.next() != Some("172") {
        return false;
    }
    if let Some(second) = parts.next().and_then(|s| s.parse::<u8>().ok()) {
        return (16..=31).contains(&second);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_dangerous_schemes_and_ssrf_targets() {
        assert!(validate_url("https://example.com/docs", false).is_ok());
        assert!(validate_url("file:///etc/passwd", false).is_err());
        assert!(validate_url("javascript:alert(1)", false).is_err());
        assert!(validate_url("http://127.0.0.1:11434/v1", false).is_err());
        assert!(validate_url("http://192.168.1.10/admin", false).is_err());
        assert!(validate_url("http://172.16.0.5/", false).is_err());
        assert!(validate_url("http://service.kiri.local/", false).is_err());
        assert!(validate_url("http://[::1]/", false).is_err());
        assert!(validate_url("https://example.com@127.0.0.1/", false).is_err());
        assert!(validate_url("https://example.com/\nfile:///etc/passwd", false).is_err());
    }
}
