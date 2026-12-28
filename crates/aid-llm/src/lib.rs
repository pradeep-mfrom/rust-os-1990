//! aid-llm — Talks to the shared `llama.cpp` server and lists the typed tools the model may use.
//!
//! Security invariants:
//! - The model is only reached over a Unix socket on this computer.
//! - NO raw bash/shell tool in the catalog.
//! - Every tool call must use GBNF / JSON-Schema constrained decoding.

mod client;

pub use client::{describe_tools, Model, Reply, ToolCall};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: &'static str,
    /// What the tool is for, in words for the model.
    pub description: &'static str,
    pub side_effect: &'static str,
    pub json_schema: &'static str,
}

/// Fixed allowlist of typed tools from `spec.md` §3.7, and the search of §3.4. No raw shell tool exists.
pub const TOOL_CATALOG: &[ToolSpec] = &[
    ToolSpec {
        name: "mail_list_unread",
        description: "Lists the person's unread email: id, sender, subject and date.",
        side_effect: "read-only metadata",
        json_schema: r#"{"type":"object","properties":{"since_hours":{"type":"integer","minimum":1,"maximum":720,"description":"How far back to look. 168 (a week), unless the person names a time."},"limit":{"type":"integer","minimum":1,"maximum":20}},"required":["since_hours","limit"],"additionalProperties":false}"#,
    },
    ToolSpec {
        name: "mail_read",
        description: "Reads one email. Use an id from mail_list_unread.",
        side_effect: "read-only sanitized body",
        json_schema: r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}"#,
    },
    ToolSpec {
        name: "mail_create_draft",
        description: "Writes a draft reply to one email. The person checks and sends it; you cannot send.",
        side_effect: "local draft only (never auto-sends)",
        json_schema: r#"{"type":"object","properties":{"id":{"type":"string","description":"The email this replies to"},"body":{"type":"string","description":"The full text of the reply"}},"required":["id","body"],"additionalProperties":false}"#,
    },
    ToolSpec {
        name: "cron_propose",
        description: "Suggests a reminder or a repeating job. It only starts after the person approves it.",
        side_effect: "queues PENDING proposal (requires `aid approve`)",
        json_schema: r#"{"type":"object","properties":{"name":{"type":"string","pattern":"^[a-z0-9-]{1,40}$","description":"Short name such as call-mum"},"schedule":{"type":"string","maxLength":60,"description":"systemd calendar time. Once: 2026-12-31 17:00:00. Daily: *-*-* 08:30:00. Weekly: Mon *-*-* 09:00:00"},"template_id":{"type":"string","enum":["reminder_notify","daily_mail_digest","backup_home","git_repo_status"]},"params":{"type":"string","maxLength":160,"description":"The reminder's text, or the folder for git_repo_status, or empty"}},"required":["name","schedule","template_id","params"],"additionalProperties":false}"#,
    },
    ToolSpec {
        name: "ui_look",
        description: "Reads an open window of another app and gives each control a ref such as r3. With an empty name it lists the open windows.",
        side_effect: "read-only, never password managers, terminals or private windows",
        json_schema: r#"{"type":"object","properties":{"window":{"type":"string","maxLength":80,"description":"Part of the window's title or app name"}},"required":["window"],"additionalProperties":false}"#,
    },
    ToolSpec {
        name: "ui_action",
        description: "Suggests to press, focus or fill in one control of the window that ui_look read last. The person has to approve it.",
        side_effect: "one control in an allowed app, after the person's click",
        json_schema: r#"{"type":"object","properties":{"ref_id":{"type":"string","description":"From ui_look, such as r3"},"op":{"type":"string","enum":["press","focus","type_text"]},"text":{"type":"string","maxLength":2000,"description":"What to write, for type_text; otherwise empty"}},"required":["ref_id","op","text"],"additionalProperties":false}"#,
    },
    ToolSpec {
        name: "search_documents",
        description: "Searches the documents in the folders the person chose. Returns passages with their file names. Name the file in your answer.",
        side_effect: "read-only, chosen folders only",
        json_schema: r#"{"type":"object","properties":{"query":{"type":"string","maxLength":200,"description":"What to look for, in a few words"}},"required":["query"],"additionalProperties":false}"#,
    },
    ToolSpec {
        name: "web_fetch_md",
        description: "Reads a web page whose address the person gave in this chat.",
        side_effect: "read-only Markdown via isolated `moli` container",
        json_schema: r#"{"type":"object","properties":{"url":{"type":"string"}},"required":["url"],"additionalProperties":false}"#,
    },
];

pub fn lookup_tool(name: &str) -> Option<&'static ToolSpec> {
    TOOL_CATALOG.iter().find(|t| t.name == name)
}

/// Validates that a requested tool call is allowlisted and carries a non-empty JSON object.
pub fn validate_tool_call(name: &str, json_args: &str) -> Result<&'static ToolSpec, &'static str> {
    let spec = lookup_tool(name).ok_or("rejected: tool is not in allowlist")?;
    let trimmed = json_args.trim();
    if !(trimmed.starts_with('{') && trimmed.ends_with('}')) {
        return Err("rejected: tool arguments must be a JSON object");
    }
    Ok(spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_contains_only_typed_tools_and_no_shell() {
        assert_eq!(TOOL_CATALOG.len(), 8);
        assert!(lookup_tool("mail_create_draft").is_some());
        assert!(lookup_tool("cron_propose").is_some());
        assert!(lookup_tool("bash").is_none());
        assert!(lookup_tool("shell").is_none());
        assert!(validate_tool_call("mail_list_unread", r#"{"limit":10}"#).is_ok());
        assert!(validate_tool_call("mail_list_unread", "not-json").is_err());
        assert!(validate_tool_call("bash", r#"{"cmd":"id"}"#).is_err());
    }
}
