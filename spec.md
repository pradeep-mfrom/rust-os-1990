# A1990 Rust-First Local-Only AI OS — System Specification & Build Plan

**Target Machine:** MacBook Pro A1990 (2018/2019 15-inch)  
**Design Goals:** Fast, cool-running, zero-telemetry, 100% local-only AI, memory-safe Rust core, safe autonomous tooling.

---

## 1. Hardware Target & Constraints

| Component | Spec | Architectural Implication |
| :--- | :--- | :--- |
| **CPU** | Intel Core i7 (6-core Coffee Lake, AVX2) | No AVX-512, no NPU; all ONNX/STT/TTS/OCR workloads tuned for AVX2 CPU execution. |
| **RAM** | 16 GB DDR4 (soldered, non-upgradeable) | OS idle target **~1.2 GB**. Single shared model daemon; no duplicate runtimes (e.g., no Python/Ollama alongside `llama.cpp`). Use `zram` (`zstd`). |
| **iGPU** | Intel UHD Graphics 630 | Default desktop GPU to minimize power draw, heat, and fan noise. |
| **dGPU** | AMD Radeon Pro 555X / 560X (4 GB GDDR5, Polaris) | Woken **on demand** (`DRI_PRIME=1`) via **Vulkan** (`llama.cpp -DGGML_VULKAN=1`) — far more reliable than legacy ROCm on Polaris. Dedicated to a **single 3B–4B text/tool LLM**. |
| **Storage** | 500 GB Apple NVMe SSD | Managed via `t2linux` drivers, LUKS2 encryption, and `tmpfs` scratch buffers to avoid SSD wear and secret persistence. |
| **Security Chip** | Apple T2 | Requires `linux-t2` kernel patches (`apple-bce`, NVMe, Wi-Fi, audio, Touch Bar). Fan curves managed with `t2fanrd`. |

---

## 2. Full Stack Architecture

```text
┌─────────────────────────────────────────────────────────────────────────┐
│  Desktop & Human Apps                                                   │
│  • Wayland Compositor: `niri` (Rust)                                    │
│  • Editors & Shell: `Helix` / `Zed`, `ripgrep`, `fd`, `bat`, `starship` │
│  • Human Browser: `LibreWolf` / hardened Firefox (personal profile)     │
│  • Dev Containers: `kiri` (~15 MB Rust daemon; `podman` fallback)       │
│  • Optional Visual Fallback: `Freefall` (loopback-only, on-demand)      │
└───────────────────────────────┬─────────────────────────────────────────┘
                                │ Unix Domain Socket (scoped capability tokens)
┌───────────────────────────────▼─────────────────────────────────────────┐
│  `aid` — Single Shared Pure-Rust AI Daemon                              │
│                                                                         │
│  ┌─ `rustguard` — Personal Data Firewall (Two-Way Privacy Gateway) ──┐  │
│  │  • Outbound: detect → mask/tokenize → block secrets → audit log   │  │
│  │  • Inbound:  scan replies for PII/secret leaks & unauth restore   │  │
│  │  • Engine:   Rust regex/validators + tiny CPU ONNX NER (~20–60MB) │  │
│  │  • Vault:    encrypted local token map (SQLCipher/`rage`+`oo7`)   │  │
│  │  • Graph:    local Personal Data Graph (quasi-identifier risk)    │  │
│  │  • Modes:    Maximum Privacy / Balanced / Custom (Rust owns rule) │  │
│  └───────────────────────────────────────────────────────────────────┘  │
│                                                                         │
│  ┌─ CPU / ONNX Workers (Rust `ort`, 0 MB VRAM) ──────────────────────┐  │
│  │  • `openWakeWord` (~2 MB ONNX) [opt-in] / Push-to-Talk [default]  │  │
│  │  • `Silero VAD`   (~2 MB ONNX) turn detection / endpointing       │  │
│  │  • `whisper.cpp`  (`tiny`/`base`, ~75–150 MB) STT on speech only  │  │
│  │  • `Kokoro-82M`   (`INT8`, ~90–160 MB) streamed TTS (`Piper` alt) │  │
│  │  • `OCRia-nano-1` (8.1M ONNX) PDFs, tables, scans, OCR fallback   │  │
│  │  • `AT-SPI` bridge             UI tree → JSON `ref` IDs (no PNGs) │  │
│  │  • `tantivy` + `sqlite-vec`    local full-text + vector RAG       │  │
│  └───────────────────────────────────────────────────────────────────┘  │
│                                                                         │
│  ┌─ GPU Inference Worker (Vulkan, Radeon Pro 4 GB VRAM) ─────────────┐  │
│  │  • Single `llama.cpp` server (`DRI_PRIME=1`, UDS / loopback)      │  │
│  │  • Hot tier: 3B–4B `Q4_K_M` text/tool (~2.2–2.8 GB VRAM)          │  │
│  │  • On-demand tier: 7B–8B `Q4_K_M` hybrid (~4.8 GB, idle-evicted)  │  │
│  │  • GBNF / JSON-Schema constrained decoding for all tool calls     │  │
│  └───────────────────────────────────────────────────────────────────┘  │
│                                                                         │
│  ┌─ Policy, Typed Tools & Approval Queue (NO raw bash tool) ─────────┐  │
│  │  • Mail: `mail_list_unread`, `mail_read`, `mail_create_draft`     │  │
│  │  • Cron: `cron_propose(template_id, schedule, params)` → PENDING  │  │
│  │  • UI:   `ui_action(ref_id, op)` [blocked apps excluded]          │  │
│  │  • Web:  `web_fetch_md(url)` → isolated `moli` container (read)   │  │
│  │  • Gate: `aid approve <id>` → `systemd --user` `.timer`/`.service`│  │
│  └───────────────────────────────────────────────────────────────────┘  │
├─────────────────────────────────────────────────────────────────────────┤
│  Isolated Networked Helpers (OUTSIDE `aid` LLM no-net sandbox)          │
│  • `mbsync` / Rust IMAP fetcher → encrypted local Maildir               │
│  • `moli` (Rust headless browser, ephemeral `tmpfs` profile in `kiri`)  │
│  • `restic` encrypted backups → external USB / local NAS                │
├─────────────────────────────────────────────────────────────────────────┤
│  Security & Privacy Boundary (`aid-sandbox` in Rust)                    │
│  • `CLONE_NEWNET` (zero network for LLM, OCR, STT, TTS, AT-SPI)        │
│  • `Landlock` + `seccomp` (RO `/models`, zero ambient `/home`/secrets)  │
│  • `nftables` default-deny outbound egress for `aid` system user        │
│  • `/run/aid/scratch` mounted as `tmpfs` (RAM-only audio & temp state)  │
│  • Secrets: `oo7` (Rust keyring) + `rage` (Rust `age` encryption)       │
├─────────────────────────────────────────────────────────────────────────┤
│  Rust Userspace Core                                                    │
│  • `uutils/coreutils`, `sudo-rs`, `ntpd-rs`, minimal `systemd` units    │
├─────────────────────────────────────────────────────────────────────────┤
│  Minimal Linux Kernel + `t2linux` Patches                               │
│  • `apple-bce`, NVMe, Wi-Fi, audio DSP (`EasyEffects`), `tiny-dfr`      │
│  • `thermald`, `auto-cpufreq`, `t2fanrd` (smooth fan curve)             │
│  • `zram` (`zstd` ~8 GB compressed swap)                                │
├─────────────────────────────────────────────────────────────────────────┤
│  Boot & Disk: Unified Kernel Image (UKI) + LUKS2 Encrypted 500 GB NVMe  │
└─────────────────────────────────────────────────────────────────────────┘
```

---

## 3. Component Specification

### 3.1 Base OS, Boot & Hardware Layer
* **Recommended base:** **NixOS** (declarative, reproducible, atomic rollback generations) *or* **minimal Arch Linux** (with Btrfs + Snapper snapshots and `linux-t2` packages).
* **Boot:** Unified Kernel Image (UKI) with LUKS2 full-disk encryption (sitting above T2's hardware NVMe controller).
* **Memory:** `zram` using `zstd` compression (~8 GB virtual swap) to cushion model-loading spikes and avoid SSD wear.
* **GPU policy:**
  * Desktop session locked to **Intel UHD 630** (`DRI_PRIME=0`).
  * Only the `aid` inference worker sets `DRI_PRIME=1` (Vulkan device index for Radeon Pro 4 GB).
  * When idle past TTL (2–5 min), `llama.cpp` exits so the Radeon powers down completely.
* **Thermals & Battery:**
  * `thermald` + `auto-cpufreq` (or `power-profiles-daemon`) to tame Coffee Lake turbo throttling.
  * `t2fanrd` for proactive, quiet T2 fan curves.
  * **Battery saver trigger** (unplugged or <40%): keep dGPU asleep, disable `openWakeWord`, optionally switch TTS from `Kokoro-82M` to `Piper`.

### 3.2 Rust Userspace Core & Daily Coding Tools
* **System utilities:** `uutils/coreutils`, `sudo-rs`, `ntpd-rs`, `ripgrep`, `fd`, `bat`, `starship`.
* **Compositor:** `niri` (scrollable Wayland compositor written in Rust, ~100–250 MB RAM idle).
* **Editors:** `Helix` or `Zed` (Rust-native, low RAM) or `Neovim`.
* **Container runtime:** **`kiri`** (`libracoder/kiri`)
  * Rust daemon (~15 MB RAM), native Linux kernel execution (zero VM overhead), Docker CLI/Compose/`buildx` compatible, `*.kiri.local` auto-HTTPS.
  * **Policy:** Keep `kiri share` (public tunneling) disabled for anything touching private data or local AI endpoints.
  * **Fallback:** Rootless `podman` for strict rootless edge cases.

### 3.3 Browsers (Strict Separation)
* **Human Browser:** `LibreWolf` (or hardened Firefox) with zero telemetry, clean daily profile, and personal logins/banking/email.
* **Agentic Browser:** **`moli`** (`lexmount/moli`)
  * Structure-first Rust headless engine (skips continuous layout/paint/GPU rendering).
  * Outputs clean **Markdown, JSON, or compact semantic text trees** directly into the 3B–4B LLM's context.
  * Supports **CDP**, **WebDriver Classic**, and **WebDriver BiDi**.
  * Runs inside an **isolated, ephemeral `kiri` container** (or separate restricted user) with a blank **`tmpfs` profile**—**never** shares cookies or sessions with `LibreWolf`.
  * Returned text is treated as **untrusted input** (prompt-injection safe).

### 3.4 Display Control & Local OCR (Zero-Screenshot First)
* **Live Desktop Control:** **`AT-SPI`** accessibility tree (same pattern as `agent-desktop` / `computer-use-linux`).
  * Converts visible app widgets into compact JSON with semantic `ref` IDs.
  * Agent acts by `ref` ID instead of guessing `(x, y)` pixels.
  * **Hard blocklist:** Exclude password managers, SSH prompts, banking tabs, and private browser windows from `AT-SPI` queries.
* **Document Parsing & OCR Fallback:** **`OCRia-nano-1`** (LlamaIndex, 8.1M params, distilled from 4B teacher).
  * Runs **CPU-only via ONNX** (`ort` in Rust or LiteParse CLI/WASM) — **0 MB VRAM**.
  * Speed: ~426 ms/page on a single CPU core.
  * Preserves headings, lists, headers/footers, and complex tables as clean Markdown/JSON.
  * Used for PDFs, email attachments, invoices, scans, RAG ingestion, and unlabeled/canvas UI fallback.
* **Optional Visual Fallback:** **`Freefall`** (`walidboulanouar/freefall`) launched **on demand only**, pointed to `127.0.0.1` (no cloud APIs), closed immediately after use. (Note: VLMs like `qwen2.5vl:3b/7b` are slow on 4 GB Polaris VRAM; prefer `AT-SPI` + `OCRia-nano-1`.)

### 3.5 Local Voice Pipeline (CPU ONNX, 0 MB VRAM)
All audio ring buffers live in `/run/aid/scratch` (`tmpfs`, never written to SSD).

| Stage | Engine | Footprint | Notes |
| :--- | :--- | :--- | :--- |
| **Trigger** | Push-to-Talk hotkey *(default)* or `openWakeWord` *(opt-in)* | ~2 MB ONNX | PTT saves battery and avoids always-on mic listening. |
| **Turn Detection** | `Silero VAD` | ~2 MB ONNX | Detects speech vs. silence only (<1–2% CPU, ~1–2 ms/chunk). Not a wake-word detector. |
| **STT** | `whisper.cpp` (`tiny.en` / `base.en`) | ~75–150 MB RAM | Runs on i7 AVX2 only when speech is detected. |
| **Brain** | `aid` → 3B–4B LLM | Radeon 4 GB VRAM | Processes transcript and returns reply or typed tool calls. |
| **TTS** | `Kokoro-82M` (`INT8` ONNX) | ~90–160 MB RAM | Faster than real-time on AVX2; stream sentence-by-sentence. (`Piper` ~20–60 MB battery fallback.) |

### 3.6 Local LLM Runtime & Tool Calling
* **Engine:** Single shared `llama.cpp` server compiled with `-DGGML_VULKAN=1`, bound to Unix domain socket or `127.0.0.1` only.
* **Model Tiers:**
  * **Hot Tool/Chat Tier:** 3B–4B `Q4_K_M` (~2.2–2.8 GB VRAM, 100% resident on Radeon 4 GB while active). Example: `Qwen2.5-3B-Instruct` / `Qwen3-4B`.
  * **On-Demand Heavy Tier:** 7B–8B `Q4_K_M` (~4.8 GB total, hybrid VRAM + CPU RAM, evicted immediately after idle timeout). Example: `Qwen2.5-7B-Instruct`.
  * **Coding FIM Tier (optional swap):** 1.5B–3B code model for fast inline autocomplete in `Helix`/`Zed`/`Neovim`.
* **Reliability:** Every tool call uses **GBNF / JSON-Schema constrained decoding** so even a 3B–4B model is mathematically guaranteed to emit valid JSON matching Rust structs.
* **Post-Install Model Bootstrap (Lean ISO):**
  * Heavy GGUF/ONNX weights are **never baked into the base OS/ISO** (keeps the install image **~1.5–4 GB**).
  * After first boot, a dedicated **one-time fetcher helper** (outside `aid-sandbox`) pulls pinned weights into `/models` with resumable downloads and **SHA-256 checksum verification**:
    * `aid models fetch --profile lean` — tiny ONNX stack (`openWakeWord`, `Silero VAD`, `OCRia-nano-1`, CPU NER) + `whisper.cpp` `base.en` + `Kokoro-82M` `INT8` + embedder + hot **3B–4B `Q4_K_M` LLM** (~3–4 GB total).
    * `aid models fetch --profile full` — adds optional **7B–8B `Q4_K_M`**, coding **1.5B–3B FIM**, and `Piper` fallback (~10–12 GB total).
  * Once fetched, `/models` is mounted **read-only** for `aid-sandbox`; swapping to newer models only updates the manifest + checksum (no OS rebuild).

### 3.7 Email Triage, Cron Automation & Local RAG
* **Email pipeline (no credentials in LLM):**
  1. `systemd --user` timer triggers every 15–30 min.
  2. Deterministic IMAP sync (`mbsync` or Rust IMAP fetcher, credentials from `oo7`) pulls mail into encrypted local Maildir.
  3. **If 0 new emails:** exit immediately (Radeon stays asleep).
  4. **If new mail exists:** wake `aid` → `OCRia-nano-1` parses attachments → sandboxed LLM summarizes, drafts replies (never auto-sends), and queues proposed cron tasks → model unloads immediately.
* **Typed Rust Tool Allowlist (NO raw bash tool):**
  * `mail_list_unread(since_hours, limit)` — read-only metadata
  * `mail_read(id)` — read-only sanitized body
  * `mail_create_draft(id, body)` — saves local draft only
  * `cron_propose(name, schedule, template_id, params)` — writes to SQLite `PENDING` queue
  * `ui_action(ref_id, op)` — allowed non-sensitive desktop apps only
  * `web_fetch_md(url)` — read-only fetch via isolated `moli` container
* **Approval Gate:**
  * User reviews desktop notification and runs `aid approve <id>` (or rejects with `aid reject <id>`).
  * Approved jobs generate clean **`systemd --user` `.timer` + `.service` units** from allowlisted templates:
    * `daily_mail_digest`
    * `backup_home` (`restic`)
    * `git_repo_status`
    * `reminder_notify`
* **Local Search / RAG:**
  * `tantivy` (pure-Rust full-text search) + `sqlite-vec` (embedded vector index) + small CPU embedder (22M–110M, ~100–300 MB RAM).
  * Watches **only opted-in directories**. Automatic retention TTLs for ephemeral indexes.

### 3.8 `rustguard` — Personal Data Firewall (Two-Way AI Privacy Gateway)
A core, independent Rust security service sitting between **every application / data source** and **every AI model** (local *and* any explicitly allowed external API).  
*(CLI/binary named `rustguard` / `pdfw` to avoid colliding with `.pdf` documents.)*

* **Two-Way Inspection:**
  * **Outbound:** Detect sensitive entities → replace with deterministic/CSPRNG placeholders (`[EMAIL_001]`, `[PHONE_001]`, `[SSN_001]`, `[PASSPORT_001]`) → **hard-block** prohibited secrets (passwords, private keys, API tokens) → log privacy audit event (category + token + destination + decision — **never** the raw secret).
  * **Inbound:** Scan every AI response before it reaches apps to catch echoed PII, generated credentials/secrets, and **unauthorized re-identification**.
* **A1990-Tuned Hybrid Detection (0 MB Extra VRAM):**
  * **Tier 1 (Deterministic, Rust, sub-ms):** Regex + checksum/format validators (Luhn for cards, SSN, passport, phone, email, IBAN, AWS/GitHub/API keys, JWTs, paths).
  * **Tier 2 (Contextual NER, CPU ONNX, ~20–60 MB RAM):** Lightweight local NER model via `ort` for person names, addresses, orgs, and ambiguous entities — **0 MB VRAM**.
  * **Tier 3 (Optional Ambiguity Check):** Do **not** run a separate 2B VRAM model alongside the 3B–4B tool model. Reuse the existing local LLM *only* for contextual tie-breaking if needed—**the Rust policy engine always has final authority**, never the AI.
* **Encrypted Token Vault & Local Re-identification:**
  * Original-to-token mappings live in a separate encrypted local database (SQLCipher or `rage`-encrypted vault, keys in `oo7`).
  * **Hard boundary:** The LLM sandbox (`aid-sandbox`) has **zero access** to the vault.
  * When an app genuinely requires the original value (e.g., submitting an authorized form), `rustguard` prompts for explicit user approval before restoring locally.
* **Personal Data Graph (Local & Encrypted):**
  * Tracks relationships between entities (e.g., *Name ↔ Email ↔ Account ↔ Service ↔ App access*) so combinations of seemingly harmless quasi-identifiers trigger elevated sensitivity rules.
* **Protected Data Categories (plus custom rules):**
  * Personal identity (name, DOB), Government ID (SSN, passport, driver's license), Contact (email, phone, address), Financial (card, bank account), Authentication (passwords, API keys, tokens), Healthcare, Business confidential (source code, internal docs), Location (GPS, home/work).
* **Privacy Profiles:**
  * **Maximum Privacy:** Mask all PII; hard-block secrets/credentials; fail closed if `rustguard` is down.
  * **Balanced:** Mask high-risk IDs/secrets; allow harmless context for local-only models.
  * **Custom:** Per-app, per-provider, and per-category Rust policy rules.
* **Honest Interception Strategy (No Fake MITM):**
  * Primary path: Local **OpenAI-compatible proxy** / Unix socket integrated by `aid`, `moli`, coding tools, and browser extension.
  * Enforcement: `nftables` + fail-closed policy for protected apps. (Does not rely on transparent HTTPS MITM, which breaks on pinned certificates.)
* **Local Privacy Dashboard (Rust):** Shows live outbound/inbound inspection status, blocked/masked counts, audit history, and one-click approval for authorized re-identification.

### 3.9 Secrets, Backups & Rollbacks
* **Secrets:** `oo7` (pure-Rust Secret Service keyring) for runtime tokens + `rage` (pure-Rust `age`) for encrypted dotfiles/keys.
* **OS Rollbacks:** NixOS generations (or Btrfs + Snapper snapshots) on boot menu.
* **Backups:** `restic` (encrypted, deduplicated, incremental) to external USB drive or local NAS via `systemd --user` timer.
  * *Include:* configs, Maildir, notes, repos, SQLite pending/index metadata.
  * *Exclude:* `tmpfs` scratch, rebuildable caches, downloadable GGUF/ONNX weights.

---

## 4. Security & Privacy Model (Non-Negotiable Invariants)

1. **Zero network for AI inference:** `aid`'s LLM, OCR, STT, TTS, and `AT-SPI` workers run inside `CLONE_NEWNET` (no network interface) backed by `nftables` default-deny egress for the `aid` system user.
2. **No ambient filesystem access:** `Landlock` + `seccomp` enforced in Rust prior to exec. Workers get read-only `/models` and zero access to `/home`, `~/.local/share/keyrings`, `~/.config/age`, or `~/.ssh`.
3. **Indirect prompt-injection containment:** Emails, `moli` web pages, OCR output, and `AT-SPI` text are **untrusted data**. Because there is no shell tool, no auto-send mail tool, and no unapproved cron writer, hostile text cannot execute arbitrary code or exfiltrate data.
4. **RAM-only ephemeral buffers:** Audio captures, transient transcripts, and scratch context stay in `/run/aid/scratch` (`tmpfs`).
5. **Strict browser isolation:** `LibreWolf` (real identity) and `moli` (ephemeral headless agent) never share profiles or cookies.
6. **Public exposure off by default:** `kiri share` disabled for private services; zero OS telemetry.
7. **Rust policy always overrides AI:** `rustguard` masks, blocks, and audits deterministically even if any AI model is wrong, unavailable, or manipulated; protected apps fail closed.
8. **Strict vault separation:** Token→value mappings in `rustguard`'s encrypted vault are never readable by `aid-llm`, `moli`, or the security-monitoring service.

---

## 5. Resource Budgets (A1990)

### 16 GB System RAM (Active Workstation Split)
| Subsystem | Allocation |
| :--- | :--- |
| Minimal `linux-t2` + `niri` Wayland + daemons | **~1.2 GB** |
| `kiri` daemon (idle) | **~0.02 GB** |
| Voice stack (`openWakeWord` + `Silero VAD` + `whisper.cpp` + `Kokoro-82M`) | **~0.25–0.35 GB** |
| `OCRia-nano-1` + `rustguard` (regex + CPU NER) + `tantivy` + `sqlite-vec` + `aid` core | **~0.35–0.60 GB** |
| `LibreWolf`, `Helix`/`Zed`, terminal, dev servers | **~6.0–8.0 GB** |
| Headroom / page cache / occasional 7B hybrid spill | **~5.0–8.0 GB** |

### 4 GB Radeon Pro VRAM (Vulkan)
| Subsystem | Allocation |
| :--- | :--- |
| 3B–4B `Q4_K_M` LLM (tool calling, chat, triage) | **~2.2–2.8 GB** |
| KV cache + Vulkan scratch headroom | **~1.0–1.5 GB** |
| *Idle / battery mode* | **0 GB** (dGPU asleep) |

### 500 GB NVMe SSD
| Subsystem | Allocation |
| :--- | :--- |
| Minimal OS + UKI + recovery snapshots | **~25 GB** |
| Shared model cache (GGUF + ONNX weights, downloaded post-install) | **~3–4 GB (`lean`) / ~10–12 GB (`full`)** |
| Encrypted Maildir + `tantivy` + `sqlite-vec` | **~10 GB** |
| User files, code repos, `kiri` dev containers | **~440–450 GB** |

---

## 6. Rust Cargo Workspace Layout (`aid`)

```text
aid/
├── Cargo.toml
├── crates/
│   ├── aid-core/      # Unix socket IPC server, capability tokens, model TTL scheduler
│   ├── aid-sandbox/   # Landlock + seccomp + CLONE_NEWNET process launcher
│   ├── rustguard/     # Personal Data Firewall: PII detector, vault, graph, proxy, audit
│   ├── aid-llm/       # llama.cpp Vulkan client + GBNF/JSON-schema tool registry
│   ├── aid-voice/     # PipeWire + openWakeWord + Silero VAD + whisper.cpp + Kokoro-82M (ort)
│   ├── aid-ocr/       # OCRia-nano-1 ONNX wrapper (ort) → structured Markdown/JSON
│   ├── aid-ui/        # AT-SPI accessibility bridge + blocked-app policy
│   ├── aid-browser/   # IPC client to isolated `moli` container (read-only Markdown)
│   ├── aid-mail/      # Maildir reader, HTML sanitizer, draft writer (no auto-send)
│   ├── aid-cron/      # SQLite pending queue, `aid approve`/`reject`, systemd --user writer
│   └── aid-index/     # tantivy + sqlite-vec incremental indexer for opted-in dirs
├── config/
│   ├── nixos/         # flake.nix, linux-t2, LUKS2, zram, niri, kiri, nftables, oo7, restic
│   └── systemd/       # mail sync timer, idle eviction, restic backup timer
└── spec.md
```

---

## 7. Phased Build Plan

### Phase 0 — Hardware Prep & Backups (Pre-Install)
* Back up existing macOS data and verify external drive / NAS access for `restic`.
* Decide dual-boot vs. wipe (keep a small macOS partition temporarily if you want an easy Apple firmware update path for T2).
* **Exit Criteria:** Recovery USB ready, `t2linux` ISO/NixOS flake prepared, current data backed up.

### Phase 1 — Minimal Linux + T2 Foundation
* Install NixOS (or minimal Arch) with `linux-t2` kernel, UKI, LUKS2 full-disk encryption, and `zram` (`zstd`).
* Configure Wi-Fi firmware, `apple-bce` keyboard/trackpad, `tiny-dfr` Touch Bar, and PipeWire audio + `EasyEffects` speaker DSP profile.
* Install `thermald`, `auto-cpufreq`, and `t2fanrd`.
* Pin desktop session to **Intel UHD 630** (`DRI_PRIME=0`).
* **Exit Criteria:** Clean encrypted boot, working Wi-Fi/audio/mic/trackpad, idle sleep works cleanly, Radeon Pro sleeps when idle.

### Phase 2 — Rust Userspace, Browsers & Dev Environment
* Install `niri`, `uutils/coreutils`, `sudo-rs`, `ntpd-rs`, `ripgrep`, `fd`, `bat`, `starship`, and `Helix`/`Zed`.
* Install **`kiri`** (disable `kiri share`) and verify `docker ps` / Compose against a sample dev container; confirm ~15 MB idle RAM.
* Install **`LibreWolf`** (hardened daily profile).
* Configure **`oo7`**, **`rage`**, and **`restic`** + initial snapshot test.
* **Exit Criteria:** Total idle OS + Wayland RAM **≤ 1.4 GB**; encrypted backup & OS rollback tested end-to-end.

### Phase 3 — Local Vulkan Inference Check & Model Bootstrap
* Build `llama.cpp` with `-DGGML_VULKAN=1`.
* Create pinned `models.toml` manifest with SHA-256 checksums and run `aid models fetch --profile lean` post-install (outside `aid-sandbox`, writing to `/models`).
* Benchmark tokens/sec with `DRI_PRIME=1`, confirm 100% VRAM residency for 3B–4B, test JSON-schema/GBNF constrained output, and verify GPU drops back to low-power state after process exit.
* **Exit Criteria:** Checksum-verified weights in read-only `/models`, stable Vulkan inference inside 4 GB VRAM, valid JSON tool calls, clean power-down on exit.

### Phase 4 — `aid` Core Daemon & Sandbox (`aid-core`, `aid-sandbox`, `aid-llm`)
* Scaffold Cargo workspace with Unix domain socket IPC and capability tokens.
* Implement `aid-sandbox` (`CLONE_NEWNET` + `Landlock` + `seccomp` + `/run/aid/scratch` `tmpfs`).
* Add `nftables` default-deny outbound rules for the `aid` system user.
* Implement lazy model loading + idle TTL eviction (2–5 min).
* **Exit Criteria:** Verified that a test child inside `aid-sandbox` **cannot** open a network socket, read `~/.ssh`, or access `~/.local/share/keyrings`.

### Phase 5 — `rustguard` Personal Data Firewall (`rustguard`)
* Build deterministic Rust PII detector (email, phone, SSN, passport, credit cards/Luhn, API keys, JWTs, bank numbers) + custom rule loader.
* Add encrypted local token vault (keys via `oo7`) with CSPRNG/typed placeholders (`[EMAIL_001]`, `[SSN_001]`, etc.) and explicit user-approval re-identification.
* Build outbound local OpenAI-compatible proxy + inbound response scanner + privacy audit log (never logging raw secrets).
* Add lightweight CPU ONNX NER (~20–60 MB, 0 VRAM) for contextual names/addresses/orgs.
* Add local encrypted Personal Data Graph for quasi-identifier risk detection + minimal Rust dashboard/CLI (`rustguard status`, `rustguard audit`).
* Wire fail-closed policy so protected apps refuse to bypass `rustguard` if unavailable.
* **Exit Criteria:** Sending a prompt with email, phone, SSN, passport, and API key masks PII to tokens, hard-blocks the API key, catches echoed secrets on inbound responses, and keeps the token vault unreachable from `aid-sandbox`.

### Phase 6 — Email, Typed Tools & Approval-Gated Cron (`aid-mail`, `aid-cron`)
* Configure `mbsync`/Rust IMAP sync into encrypted Maildir with credentials stored in `oo7`.
* Build SQLite `PENDING` approval queue and CLI (`aid pending`, `aid approve <id>`, `aid reject <id>`).
* Implement allowlisted `systemd --user` timer templates (`daily_mail_digest`, `backup_home`, `git_repo_status`, `reminder_notify`).
* Wire deterministic 15–30 min timer that only wakes `aid` when new mail arrives.
* **Exit Criteria:** Hostile test email containing prompt-injection text can at worst produce a draft or `PENDING` proposal—never execute a command or send mail.

### Phase 7 — Document OCR & Local RAG (`aid-ocr`, `aid-index`)
* Integrate **`OCRia-nano-1`** ONNX weights via Rust `ort` (or LiteParse wrapper) on CPU.
* Build incremental watcher over opted-in folders feeding Markdown into `tantivy` + `sqlite-vec`.
* Connect PDF/invoice email attachments through `aid-ocr` before triage.
* **Exit Criteria:** Scanned PDF/table parses accurately to Markdown on CPU with **0 MB VRAM** used and appears in hybrid search.

### Phase 8 — Zero-Screenshot UI & Agentic Web (`aid-ui`, `aid-browser`)
* Build **`aid-ui`** using `AT-SPI` to emit semantic JSON `ref` IDs + hard blocklist for password managers/private windows.
* Run **`moli`** inside an ephemeral `kiri` container (`tmpfs` profile) exposing read-only Markdown fetch to `aid-browser`.
* Optional: add on-demand loopback launcher for `Freefall` if visual-only apps are ever needed.
* **Exit Criteria:** 3B–4B text LLM can click a button in a test app by `ref` ID and summarize a live webpage via `moli` with zero screenshots and zero shared cookies.

### Phase 9 — Local Voice Pipeline (`aid-voice`)
* Add Push-to-Talk hotkey (default) + optional `openWakeWord` toggle (off on battery saver).
* Wire PipeWire RAM ring buffer → `Silero VAD` → `whisper.cpp` (`tiny.en`/`base.en`) → `aid` → streamed `Kokoro-82M` (`INT8` ONNX) with `Piper` battery fallback.
* **Exit Criteria:** End-to-end voice command triggers a local tool call and speaks the response naturally with **~250–350 MB RAM** voice overhead and **0 MB VRAM** used by audio models.

---

## 8. Key Open Questions / Knobs to Tune During Build
* **Base distro choice:** NixOS (best reproducibility/rollbacks) vs. minimal Arch + Btrfs (simpler ad-hoc tweaking of `t2linux` / `ort` builds).
* **Exact 3B–4B model:** Benchmark the latest quantized 3B–4B instruct/tool-calling models (e.g., Qwen3-4B vs. Qwen2.5-3B) specifically on GBNF JSON tool-calling accuracy + A1990 Vulkan tok/s.
* **T2 internal mic quality:** Verify under PipeWire in Phase 1; add a PipeWire DSP filter chain (or external USB/headset mic) if gain/noise floor needs tuning.
