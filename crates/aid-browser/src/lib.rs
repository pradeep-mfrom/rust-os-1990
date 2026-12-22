//! aid-browser — Safe IPC contract for `moli` (Rust structure-first headless browser).
//!
//! Security invariants:
//! - Runs `moli` inside a separate ephemeral `kiri` container with a `tmpfs` profile.
//! - NEVER shares cookies, history, or sessions with the human `LibreWolf` browser.
//! - Allows only `https://` and `http://` public URLs (rejects `file://`, `javascript:`,
//!   and loopback/private LAN addresses by default to prevent SSRF).
//! - Output Markdown is untrusted external input.

#[derive(Debug, Clone)]
pub struct MoliConfig {
    pub profile_tmpfs: String,
    pub share_human_cookies: bool,
    pub container_runtime: &'static str,
    pub allow_private_lan: bool,
}

impl Default for MoliConfig {
    fn default() -> Self {
        Self {
            profile_tmpfs: "/tmp/moli-ephemeral".to_string(),
            share_human_cookies: false,
            container_runtime: "kiri",
            allow_private_lan: false,
        }
    }
}

impl MoliConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.share_human_cookies {
            return Err("moli must never share cookies/sessions with LibreWolf");
        }
        Ok(())
    }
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
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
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
        || host == "::1"
        || host.starts_with("[::1]")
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
    fn refuses_shared_cookies_with_human_browser() {
        let mut cfg = MoliConfig::default();
        assert!(cfg.validate().is_ok());
        cfg.share_human_cookies = true;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn blocks_dangerous_schemes_and_ssrf_targets() {
        assert!(validate_url("https://example.com/docs", false).is_ok());
        assert!(validate_url("file:///etc/passwd", false).is_err());
        assert!(validate_url("javascript:alert(1)", false).is_err());
        assert!(validate_url("http://127.0.0.1:11434/v1", false).is_err());
        assert!(validate_url("http://192.168.1.10/admin", false).is_err());
        assert!(validate_url("http://172.16.0.5/", false).is_err());
        assert!(validate_url("http://service.kiri.local/", false).is_err());
    }
}
