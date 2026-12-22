//! aid-ui — Zero-screenshot `AT-SPI` accessibility tree model & blocked-app policy.
//!
//! Converts native desktop widgets into compact semantic JSON-like nodes with
//! stable `ref` IDs so the 3B–4B text-only LLM never needs PNG screenshots or
//! fragile pixel `(x, y)` guessing.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiNode {
    pub ref_id: String,
    pub role: String,
    pub label: String,
    pub interactive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiOp {
    Click,
    Focus,
    TypeText,
    ScrollDown,
    ScrollUp,
}

/// Apps the AI is strictly forbidden from reading via AT-SPI or controlling.
const BLOCKED_APPS: &[&str] = &[
    "bitwarden",
    "keepassxc",
    "1password",
    "pinentry",
    "seahorse",
    "private browsing",
    "incognito",
];

pub fn is_app_blocked(app_name: &str, window_title: &str) -> bool {
    let app = app_name.to_ascii_lowercase();
    let title = window_title.to_ascii_lowercase();
    BLOCKED_APPS
        .iter()
        .any(|pat| app.contains(pat) || title.contains(pat))
}

/// Validates an `AT-SPI` action request against the sensitive-app blocklist and known refs.
pub fn validate_ui_action(
    app_name: &str,
    window_title: &str,
    nodes: &[UiNode],
    ref_id: &str,
    _op: UiOp,
) -> Result<(), &'static str> {
    if is_app_blocked(app_name, window_title) {
        return Err("blocked by policy: sensitive or private window excluded from UI actions");
    }
    let found = nodes.iter().find(|n| n.ref_id == ref_id);
    match found {
        Some(n) if n.interactive => Ok(()),
        Some(_) => Err("rejected: target node is not interactive"),
        None => Err("rejected: unknown ref_id"),
    }
}

/// Formats visible interactive nodes into a tiny prompt-friendly listing.
pub fn render_compact_tree(app_name: &str, window_title: &str, nodes: &[UiNode]) -> Result<String, &'static str> {
    if is_app_blocked(app_name, window_title) {
        return Err("blocked by policy: sensitive or private window excluded from AT-SPI");
    }
    let mut out = format!("app={app_name} title={window_title}\n");
    for n in nodes {
        if n.interactive || !n.label.is_empty() {
            out.push_str(&format!("[{}] {}: {}\n", n.ref_id, n.role, n.label));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_password_managers_and_private_windows() {
        assert!(is_app_blocked("KeePassXC", "Vault"));
        assert!(is_app_blocked("LibreWolf", "LibreWolf — Private Browsing"));
        assert!(is_app_blocked("pinentry-gtk", "Enter passphrase"));
        assert!(!is_app_blocked("Helix", "main.rs"));
    }

    #[test]
    fn renders_compact_ref_tree_for_allowed_app() {
        let nodes = vec![
            UiNode { ref_id: "r1".into(), role: "button".into(), label: "Save".into(), interactive: true },
            UiNode { ref_id: "r2".into(), role: "text".into(), label: "Draft".into(), interactive: true },
        ];
        let rendered = render_compact_tree("Notes", "Daily", &nodes).unwrap();
        assert!(rendered.contains("[r1] button: Save"));
        assert!(rendered.contains("[r2] text: Draft"));
        assert!(validate_ui_action("Notes", "Daily", &nodes, "r1", UiOp::Click).is_ok());
        assert!(validate_ui_action("Notes", "Daily", &nodes, "r999", UiOp::Click).is_err());
        assert!(validate_ui_action("KeePassXC", "Vault", &nodes, "r1", UiOp::Click).is_err());
    }
}
