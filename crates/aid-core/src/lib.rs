//! aid-core — Core daemon policies, model TTL scheduler, and privacy-routed requests.

pub mod conversation;
pub mod ipc;
pub mod pipeline;
pub mod tools;

use rustguard::{PrivacyGateway, PrivacyMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelTier {
    /// 3B–4B Q4_K_M resident in 4 GB Radeon Pro VRAM via Vulkan.
    HotTool3b,
    /// 7B–8B Q4_K_M hybrid (VRAM + RAM), evicted aggressively after idle TTL.
    Heavy7b,
}

#[derive(Debug, Clone)]
pub struct SchedulerConfig {
    pub idle_evict_secs: u64,
    pub max_vram_mb: u32,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            idle_evict_secs: 180,
            max_vram_mb: 3900,
        }
    }
}

/// Every prompt passes through `rustguard` before reaching any model runtime.
pub fn prepare_prompt(gateway: &mut PrivacyGateway, raw_prompt: &str) -> Result<String, &'static str> {
    let checked = gateway.inspect_outbound(raw_prompt);
    if checked.blocked {
        return Err("blocked by rustguard: prohibited secret detected");
    }
    Ok(checked.text)
}

pub fn default_gateway() -> PrivacyGateway {
    PrivacyGateway::new(PrivacyMode::Maximum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_prompt_masks_and_blocks_secrets() {
        let mut gw = default_gateway();
        let ok = prepare_prompt(&mut gw, "Draft note for dev@example.com").unwrap();
        assert_eq!(ok, "Draft note for [EMAIL_001]");

        let err = prepare_prompt(&mut gw, "Token ghp_FAKE0000111122223333");
        assert!(err.is_err());
    }
}
