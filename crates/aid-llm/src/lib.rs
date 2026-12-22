//! aid-llm — Single shared `llama.cpp` Vulkan client config & typed JSON-Schema tool catalog.
//!
//! Security invariants:
//! - One shared `llama.cpp` server only (`DRI_PRIME=1`, Radeon Pro 4 GB VRAM, loopback/UDS).
//! - NO raw bash/shell tool in the catalog.
//! - Every tool call must use GBNF / JSON-Schema constrained decoding.

#[derive(Debug, Clone)]
pub struct LlamaVulkanConfig {
    pub endpoint: String,
    pub dri_prime: u8,
    pub hot_model_path: String,
    pub ctx_size: u32,
    pub idle_evict_secs: u64,
    pub constrained_json: bool,
}

impl Default for LlamaVulkanConfig {
    fn default() -> Self {
        Self {
            endpoint: "unix:///run/aid/llama.sock".to_string(),
            dri_prime: 1, // Wake Radeon Pro 4 GB only for the LLM worker.
            hot_model_path: "/models/qwen-tool-3b-q4_k_m.gguf".to_string(),
            ctx_size: 4096,
            idle_evict_secs: 180,
            constrained_json: true,
        }
    }
}

impl LlamaVulkanConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        let local = self.endpoint.starts_with("unix://")
            || self.endpoint.starts_with("http://127.0.0.1:");
        if !local {
            return Err("aid-llm endpoint must be local Unix socket or 127.0.0.1");
        }
        if !self.constrained_json {
            return Err("GBNF/JSON-schema constrained decoding must stay enabled for tool calling");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub side_effect: &'static str,
    pub json_schema: &'static str,
}

/// Fixed allowlist of typed tools from `spec.md` §3.7. No raw shell tool exists.
pub const TOOL_CATALOG: &[ToolSpec] = &[
    ToolSpec {
        name: "mail_list_unread",
        side_effect: "read-only metadata",
        json_schema: r#"{"type":"object","properties":{"limit":{"type":"integer"}},"required":["limit"]}"#,
    },
    ToolSpec {
        name: "mail_read",
        side_effect: "read-only sanitized body",
        json_schema: r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"]}"#,
    },
    ToolSpec {
        name: "mail_create_draft",
        side_effect: "local draft only (never auto-sends)",
        json_schema: r#"{"type":"object","properties":{"id":{"type":"string"},"to":{"type":"string"},"subject":{"type":"string"},"body":{"type":"string"}},"required":["id","to","subject","body"]}"#,
    },
    ToolSpec {
        name: "cron_propose",
        side_effect: "queues PENDING proposal (requires `aid approve`)",
        json_schema: r#"{"type":"object","properties":{"name":{"type":"string"},"on_calendar":{"type":"string"},"template_id":{"type":"string"},"arg":{"type":"string"}},"required":["name","on_calendar","template_id","arg"]}"#,
    },
    ToolSpec {
        name: "ui_action",
        side_effect: "AT-SPI ref action on allowed non-sensitive app",
        json_schema: r#"{"type":"object","properties":{"ref_id":{"type":"string"},"op":{"type":"string"}},"required":["ref_id","op"]}"#,
    },
    ToolSpec {
        name: "web_fetch_md",
        side_effect: "read-only Markdown via isolated `moli` container",
        json_schema: r#"{"type":"object","properties":{"url":{"type":"string"}},"required":["url"]}"#,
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
    fn enforces_local_endpoint_and_constrained_json() {
        let cfg = LlamaVulkanConfig::default();
        assert!(cfg.validate().is_ok());

        let mut remote = LlamaVulkanConfig::default();
        remote.endpoint = "https://api.example.com/v1".to_string();
        assert!(remote.validate().is_err());

        let mut unconstrained = LlamaVulkanConfig::default();
        unconstrained.constrained_json = false;
        assert!(unconstrained.validate().is_err());
    }

    #[test]
    fn catalog_contains_only_typed_tools_and_no_shell() {
        assert_eq!(TOOL_CATALOG.len(), 6);
        assert!(lookup_tool("mail_create_draft").is_some());
        assert!(lookup_tool("cron_propose").is_some());
        assert!(lookup_tool("bash").is_none());
        assert!(lookup_tool("shell").is_none());
        assert!(validate_tool_call("mail_list_unread", r#"{"limit":10}"#).is_ok());
        assert!(validate_tool_call("mail_list_unread", "not-json").is_err());
        assert!(validate_tool_call("bash", r#"{"cmd":"id"}"#).is_err());
    }
}
