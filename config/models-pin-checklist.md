# Model Pinning Checklist (`models.toml`)

Before running `aid models verify lean` or fetching weights on the A1990, replace every `url = "TBD"` and `sha256 = "TBD"` entry in [models.toml](../models.toml) with pinned release URLs and SHA-256 checksums.

## `lean` Profile (~2.6–3.0 GB total, fits 16 GB RAM + 4 GB Radeon VRAM)
| Name | Role | Runtime | Est. Size |
| :--- | :--- | :--- | ---: |
| `qwen-tool-3b-q4_k_m` | Hot tool calling / chat / email triage | `llama.cpp` Vulkan (Radeon 4 GB) | ~2300 MB |
| `ocria-nano-1-onnx` | PDFs, tables, scans, OCR fallback | ONNX Runtime CPU (`ort`, 0 VRAM) | ~35 MB |
| `silero-vad-onnx` | Turn detection / endpointing | ONNX Runtime CPU (`ort`, 0 VRAM) | ~2 MB |
| `openwakeword-onnx` | Optional wake word (off on battery) | ONNX Runtime CPU (`ort`, 0 VRAM) | ~3 MB |
| `whisper-base-en` | Speech-to-text (on speech only) | `whisper.cpp` CPU AVX2 | ~148 MB |
| `kokoro-82m-int8-onnx` | Streamed natural TTS | ONNX Runtime CPU (`ort`, 0 VRAM) | ~120 MB |

## `full` Profile (adds ~6.9 GB optional models)
| Name | Role | Runtime | Est. Size |
| :--- | :--- | :--- | ---: |
| `qwen-heavy-7b-q4_k_m` | On-demand deeper reasoning (hybrid) | `llama.cpp` Vulkan + RAM | ~4800 MB |
| `qwen-coder-fim-3b-q4_k_m` | Fast coding autocomplete / FIM | `llama.cpp` Vulkan (Radeon 4 GB) | ~2100 MB |

Verify locally once pinned:
```bash
aid models verify lean models.toml
aid models verify full models.toml
```
