# A1990 Rust-First Local-Only AI OS

A fast, zero-telemetry, **local-only AI operating system architecture and pure-Rust runtime suite** engineered specifically for the **MacBook Pro A1990** (Intel Core i7 6-core AVX2, 16 GB RAM, Intel UHD 630 + AMD Radeon Pro 4 GB GDDR5 Polaris, 500 GB NVMe, Apple T2).

> **Core philosophy:** Linux handles hardware (`t2linux`). Everything above it is lean, memory-safe **Rust**. AI models have **zero network access**, **no raw bash tool**, and **no ambient access to personal files or secrets**. The Rust policy engine—never an AI model—always has final authority.

---

## Current Status (Verified vs. Pending Hardware)

| Area | Status |
| :--- | :--- |
| **Rust workspace (15 crates)** | Unit tests for every crate, run by `cargo test` and by each build of the system. `rustguard` itself has no external dependencies |
| **Live QEMU Boot (`7.3.4-2-t2-noble`)** | Boots in **2.33s** (`EXIT_CODE: 0`) |
| **Live Kernel Sandbox (`aid-sandbox`)** | **`SANDBOX_SELFTEST=PASS`** (`5 namespaces`, `NO_NEW_PRIVS`, `seccomp-bpf`, `Landlock` RO `/models`, RW `/run/aid/scratch`, network blocked) |
| **Live Privacy Proxy (`rustguard`)** | **`PROXY_SELFTEST=PASS`** (`127.0.0.1`, PII masked `200 OK`, secret hard-blocked `403 Forbidden`) |
| **Live UDS IPC (`aid-core`)** | **`IPC_SELFTEST=PASS`** (`0600` Unix socket, bad token rejected, PII masked, secrets blocked) |
| **End-to-End Safety Pipeline (`aid-core`)** | **`PIPELINE_SELFTEST=PASS`** (HTML mail sanitized, outbound masked, secrets blocked, `bash` rejected, cron pending-only, inbound redacted, SSRF blocked, AT-SPI blocked-app check) |
| **T2 Kernel Extractor (`scripts/extract-kernel.py`)** | Verified `--mode lab` (60 modules, **0 `nvme`**) & `--mode full` (69 modules incl. `nvme`, `dm-crypt`, `btrfs`) |
| **Bootable Safe Lab USB (`scripts/pack-lab-usb.sh`)** | Generates ~40 MB `dist/usb/` (`EFI/BOOT/BOOTX64.EFI`, `vmlinuz`, `initrd.img`, zero `nvme`) |
| **Everyday Desktop (`config/nixos`)** | COSMIC desktop on a pinned NixOS 26.11 with browser, mail, calendar, photos, passwords, scanning, backups, an app store and a one-click LibreOffice download. GitHub opens every app on each pull request. Try it with `nix run ./config/nixos#vm` |
| **USB Image & Installer** | GitHub builds a USB image with the Apple T2 kernel, installs from it in a virtual machine next to a pretend macOS, and checks that the Apple partitions are unchanged. Steps in [INSTALL.md](config/nixos/INSTALL.md) |
| **Offline Assistant (`aid-chat`)** | Chat window with a 4B model that has no network, behind the `rustguard` privacy filter. With your permission it reads mail, searches documents, reads web pages you name, uses open apps and suggests reminders; anything that changes something waits for your click. Super+V talks to it |
| **Containers** | [kiri](https://github.com/libracoder/kiri) with the ordinary `docker` commands and Compose; published ports stay on the Mac and public sharing is taken out. Podman for rootless containers |
| **Pending Real A1990 Hardware** | First USB boot test on A1990, first install of the desktop on A1990, the model on the Radeon (`llama.cpp` Vulkan), microphone, loudspeakers, Touch Bar and sleep |

---

## Architecture Highlights

* **Smart A1990 Compute Split (Fits 16 GB RAM + 4 GB VRAM):**
  * **4 GB Radeon Pro (Vulkan):** Reserved for a single shared **`llama.cpp`** server running a **3B–4B `Q4_K_M` tool-calling LLM** with GBNF/JSON-Schema constrained decoding (plus optional on-demand 7B hybrid, auto-evicted when idle).
  * **6-Core i7 CPU (0 MB VRAM):** LiteParse with Tesseract for documents and scans, multilingual E5 for search by meaning, DistilBERT to find names, `whisper.cpp` with Silero VAD to listen, and Kokoro-82M or Piper (on battery) to speak.
* **`rustguard` — Personal Data Firewall (Two-Way AI Privacy Gateway):**
  * Outbound: detects email, phone, street addresses, birth dates, SSN, passport, cards (Luhn), bank accounts (IBAN), names, your own words, and passwords and keys; replaces PII with tokens (`[EMAIL_001]`, `[SSN_001]`, etc.); hard-blocks secrets (`403`); emits raw-secret-free JSONL audit events (`0600`).
  * Inbound: redacts echoed PII or leaked credentials before responses reach apps.
  * Local **Personal Data Graph** flags risky quasi-identifier combinations.
  * Replacements are kept in an `age`-encrypted file whose key is in the keyring. The Privacy button in the assistant sets what is hidden and shows what was.
* **Prompt-Injection Defense:**
  * Deterministic Maildir sync (`mbsync`) outside the LLM sandbox; `aid-mail` is read + draft-only (never auto-sends).
  * `aid-cron` accepts only allowlisted templates into a `PENDING` queue; only explicit `approve` emits `systemd --user` `.service`/`.timer` units.
  * No raw bash/shell tool exists anywhere in the catalog.
* **Lean Post-Install Model Downloads:**
  * Model files are **never** part of the OS image. [models.toml](models.toml) pins each one to a revision and checksum; the assistant fetches them the first time, or run `sudo aid models fetch --profile lean|full`.

---

## Workspace Layout

```text
├── spec.md                       # Complete system specification & Phases 0–9
├── A1990_BOOT_GUIDE.md           # Safe RAM-boot USB guide for MacBook Pro A1990
├── SCRATCHPAD.md                 # Live build & verification log
├── Agent-agy.md / Agent-Claude.md# Multi-agent handoff instructions
├── models.toml                   # Post-install model manifest (lean / full)
├── crates/
│   ├── rustguard/                # Personal Data Firewall, proxy, graph, 0600 vault
│   ├── aid-core/                 # Scheduler, end-to-end pipeline, 0600 UDS IPC
│   ├── aid-sandbox/              # 5-ns unshare + NO_NEW_PRIVS + seccomp-bpf + Landlock
│   ├── aid-mail/                 # Mail account, Maildir reader, draft-only writer
│   ├── aid-cron/                 # Allowlisted templates, SQLite queue, systemd unit writer
│   ├── aid-llm/                  # llama.cpp client & the list of typed tools
│   ├── aid-models/               # Pinned model downloads
│   ├── aid-names/                # Finds names for the privacy filter (ONNX)
│   ├── aid-guard/                # Privacy settings, record and encrypted replacements
│   ├── aid-voice/                # Push to talk and spoken replies
│   ├── aid-ui/                   # Reads open apps (AT-SPI); actions need approval
│   ├── aid-browser/              # Asks the isolated moli reader for a page
│   ├── aid-index/                # Search by words and meaning in chosen folders
│   ├── aid-chat/                 # Chat page with the privacy filter in front of the local model
│   └── aid-cli/                  # Unified `aid` binary & built-in selftests
├── config/
│   ├── nixos/                    # Everyday desktop: USB image, installer, updates, backups, assistant, tests, INSTALL.md
│   ├── nftables/                 # Default-deny outbound egress rules for `aid`
│   ├── systemd/                  # rustguard.service, mail-sync & restic timers
│   └── kiri/                     # moli as a container, for other systems
└── scripts/
    ├── isoread.py                # Stdlib ISO 9660 & SquashFS reader
    ├── extract-kernel.py         # T2 kernel extractor (--mode lab | --mode full)
    ├── pack-lab-initrd.py        # Minimal initramfs packer (busybox + static aid)
    ├── pack-lab-usb.sh           # Standalone UEFI BOOTX64.EFI + dist/usb/ builder
    ├── qemu-lab.sh               # QEMU boot helper
    └── check-all.sh              # One-command test, CLI, safety & syntax check
```

---

## Quick Start

```bash
# 1. Run all unit tests, CLI checks, and lab safety checks
./scripts/check-all.sh

# 2. Run built-in selftests
cargo run --bin aid -- status
cargo run --bin aid -- sandbox-selftest   # full enforcement runs on Linux/QEMU
cargo run --bin aid -- proxy-selftest
cargo run --bin aid -- ipc-selftest
cargo run --bin aid -- pipeline-selftest

# 3. Extract T2 Linux 7.3.4 kernel (safe lab mode excludes nvme)
python3 scripts/extract-kernel.py /path/to/ubuntu-24.04-7.3.4-t2-noble.iso --mode lab

# 4. Pack minimal bootable UEFI USB folder (requires Docker/Colima)
./scripts/pack-lab-usb.sh
```

See [A1990_BOOT_GUIDE.md](A1990_BOOT_GUIDE.md) for safe USB testing instructions on a real MacBook Pro A1990.

---

## Credits & Open-Source Acknowledgments

This project stands on the shoulders of many outstanding open-source projects:

### Kernel, T2 Hardware & Base OS
* **[t2linux](https://t2linux.org/) / [T2-Ubuntu](https://github.com/t2linux/T2-Ubuntu)** — Linux kernel with Apple T2 patches (`t2bce_*`, `macsmc-*`, `tiny-dfr`, `t2fanrd`).
* **[Linux Kernel](https://kernel.org/)** — `Landlock`, `seccomp-bpf`, namespaces, `cgroups v2`, `zram`, `overlayfs`, and `nftables`.
* **[NixOS](https://nixos.org/) & [nixos-hardware](https://github.com/NixOS/nixos-hardware)** — declarative OS configuration & `apple-t2` module.
* **[thermald](https://github.com/intel/thermal_daemon)**, **[auto-cpufreq](https://github.com/AdnanHodzic/auto-cpufreq)**, and **[EasyEffects](https://github.com/wwmm/easyeffects)** — Intel thermal, battery, and A1990 speaker DSP tuning.

### Rust Userspace, Desktop, Containers & Browsers
* **[COSMIC](https://github.com/pop-os/cosmic-epoch)** — the default desktop environment, written in Rust.
* **[niri](https://github.com/YaLTeR/niri)** — scrollable Wayland compositor in Rust (alternative session).
* **[uutils/coreutils](https://github.com/uutils/coreutils)**, **[sudo-rs](https://github.com/trifectatechfoundation/sudo-rs)**, **[ntpd-rs](https://github.com/pendulum-project/ntpd-rs)**, **[ripgrep](https://github.com/BurntSushi/ripgrep)**, **[fd](https://github.com/sharkdp/fd)**, **[bat](https://github.com/sharkdp/bat)**, **[starship](https://github.com/starship/starship)**, **[Helix](https://github.com/helix-editor/helix)**, and **[Zed](https://github.com/zed-industries/zed)**.
* **[kiri](https://github.com/libracoder/kiri)** — lightweight (~15 MB) Rust container runtime (with **[Podman](https://podman.io/)** as rootless fallback).
* **[moli](https://github.com/lexmount/moli)** — Rust structure-first headless browser engine for agentic web reading.
* **[LibreWolf](https://librewolf.net/)** — hardened, zero-telemetry human browser.

### Local AI, OCR, Voice & Search
* **[llama.cpp](https://github.com/ggml-org/llama.cpp)** — local Vulkan inference & GBNF/JSON-Schema constrained decoding.
* **[LlamaIndex OCRia-nano-1 / LiteParse](https://www.llamaindex.ai/blog/introducing-ocria-nano-1)** — ultra-lightweight 8.1M CPU-native ONNX document & table parser.
* **[ONNX Runtime](https://onnxruntime.ai/) & [ort](https://github.com/pykeio/ort)** — CPU-only ONNX execution from Rust.
* **[whisper.cpp](https://github.com/ggml-org/whisper.cpp)** — local speech-to-text.
* **[Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M)** & **[Piper](https://github.com/rhasspy/piper)** — local neural text-to-speech.
* **[Silero VAD](https://github.com/snakers4/silero-vad)** & **[openWakeWord](https://github.com/dscripka/openWakeWord)** — lightweight turn detection and opt-in wake word.
* **[tantivy](https://github.com/quickwit-oss/tantivy)** & **[sqlite-vec](https://github.com/asg017/sqlite-vec)** — local full-text and vector search.

### Security, Secrets, Mail & Backups
* **[oo7](https://github.com/linux-credentials/oo7)** — pure-Rust Secret Service keyring.
* **[rage](https://github.com/str4d/rage)** (`age`) — pure-Rust modern file encryption.
* **[restic](https://github.com/restic/restic)** — encrypted, deduplicated incremental backups.
* **[isync (`mbsync`)](https://isync.sourceforge.io/)** — deterministic Maildir synchronization.

### Design Inspiration
* **[Freefall](https://github.com/walidboulanouar/freefall)** — optional on-demand visual computer-use reference.
* **[FreeFlow (Linux)](https://github.com/andriidrok1/freeflow)** — Linux push-to-talk + `whisper.cpp` dictation workflow inspiration.
* **[agent-desktop](https://github.com/vercel-labs/agent-desktop)** & **AT-SPI** — accessibility-tree-first UI control over semantic `ref` IDs.
* **ISO extraction pattern** — adapted from the `isoread.py` stdlib ISO 9660/SquashFS reader pattern.

---

## License

Project code is licensed under the **MIT License**. Third-party open-source tools, kernel components (GPL-2.0 for Linux/T2), and AI model weights retain their own respective licenses.
