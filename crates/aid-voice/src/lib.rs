//! aid-voice — Local CPU-only voice pipeline configuration & state machine.
//!
//! Pipeline (0 MB Radeon VRAM, ~250–350 MB RAM total):
//! - Trigger: Push-to-Talk hotkey (default) or `openWakeWord` (~2 MB ONNX, opt-in)
//! - Turn detection: `Silero VAD` (~2 MB ONNX — speech vs. silence only, not wake word)
//! - STT: `whisper.cpp` (`tiny.en` / `base.en`, ~75–150 MB RAM, AVX2)
//! - TTS: `Kokoro-82M` (`INT8` ONNX, ~90–160 MB RAM, streamed) / `Piper` battery fallback
//! - Audio ring buffers strictly inside `/run/aid/scratch` (`tmpfs`, never written to SSD).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerMode {
    PushToTalk,
    WakeWord,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TtsEngine {
    Kokoro82mInt8,
    PiperFallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceState {
    Idle,
    Listening,
    Transcribing,
    Thinking,
    Speaking,
}

#[derive(Debug, Clone)]
pub struct VoiceConfig {
    pub trigger: TriggerMode,
    pub tts: TtsEngine,
    pub scratch_dir: String,
    pub use_gpu: bool,
    pub pre_roll_ms: u32,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            trigger: TriggerMode::PushToTalk,
            tts: TtsEngine::Kokoro82mInt8,
            scratch_dir: "/run/aid/scratch/voice".to_string(),
            use_gpu: false,
            pre_roll_ms: 500,
        }
    }
}

impl VoiceConfig {
    /// Applies A1990 battery-saver policy (unplugged or <40% battery).
    pub fn battery_saver(mut self) -> Self {
        self.trigger = TriggerMode::PushToTalk;
        self.tts = TtsEngine::PiperFallback;
        self
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.use_gpu {
            return Err("aid-voice must run on CPU to preserve 4 GB Radeon VRAM for LLM");
        }
        if !self.scratch_dir.starts_with("/run/aid/scratch") {
            return Err("voice audio buffers must stay inside /run/aid/scratch tmpfs");
        }
        Ok(())
    }
}

/// Splits a reply into sentences so Kokoro-82M can stream audio with low latency.
pub fn split_sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        cur.push(ch);
        if matches!(ch, '.' | '!' | '?') {
            let trimmed = cur.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
            cur.clear();
        }
    }
    let tail = cur.trim();
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_cpu_and_tmpfs_scratch() {
        let cfg = VoiceConfig::default();
        assert!(cfg.validate().is_ok());

        let mut bad = VoiceConfig::default();
        bad.scratch_dir = "/home/user/audio".to_string();
        assert!(bad.validate().is_err());

        let mut bad_gpu = VoiceConfig::default();
        bad_gpu.use_gpu = true;
        assert!(bad_gpu.validate().is_err());
    }

    #[test]
    fn battery_saver_disables_wakeword_and_uses_piper() {
        let cfg = VoiceConfig {
            trigger: TriggerMode::WakeWord,
            ..VoiceConfig::default()
        }
        .battery_saver();
        assert_eq!(cfg.trigger, TriggerMode::PushToTalk);
        assert_eq!(cfg.tts, TtsEngine::PiperFallback);
    }

    #[test]
    fn splits_sentences_for_streaming_tts() {
        let s = split_sentences("Hello! Checking mail now. Done");
        assert_eq!(s, vec!["Hello!", "Checking mail now.", "Done"]);
    }
}
