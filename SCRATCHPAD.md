# SCRATCHPAD.md — Live Project State

**Last updated:** 2026-12-22  
**Project:** `~/Desktop/Rust-OS-1990/a1990-os`  
**Spec:** `../spec.md`  
**Old project (`ferrite/`):** Deleted on user request after copying `isoread.py` and verifying T2 kernel `7.3.4-2-t2-noble`.

---

## Verified Decisions
* Reuse ready-made **Linux `7.3.4-2-t2-noble`** from `/Users/pradeepgangisetti/Desktop/OS/ubuntu-24.04-7.3.4-t2-noble.iso` (no kernel compile).
* Verified inside ISO `config-7.3.4-2-t2-noble`:
  * Built-in (`=y`): `LANDLOCK`, `SECCOMP`, `SECCOMP_FILTER`, `CGROUPS`, `MEMCG`, `PID_NS`, `NET_NS`, `USER_NS`, `IPC_NS`, `UTS_NS`, `DRM_AMD_DC`, `ZSMALLOC`, `FUSE_FS`, `BPF_SYSCALL`.
  * Modules (`=m`): `t2bce_core`, `t2bce_vhci`, `t2bce_audio`, `brcmfmac`, `snd_soc`, `i915`, `amdgpu`, `overlay`, `zram`, `nf_tables`, `nft_ct`, `nft_nat`, `veth`, `bridge`, `nvme`, `dm-crypt`, `btrfs`.
  * Note: `zstd_compress` is not a standalone module (built-in or renamed).
* Two kernel extraction modes: `--mode lab` (excludes `nvme|vmd|ahci|sdhci|mmc_block`) and `--mode full` (includes `nvme`, `dm-crypt`, `btrfs`).
* Post-install heavy model downloads via `models.toml` (`lean` / `full`) with SHA-256 verification.
* Core security rule: **Rust policy engine always overrides AI.**

---

## Status by Crate / Phase

| Component | State | Tested On |
| :--- | :--- | :--- |
| `scripts/isoread.py` | Copied & working | macOS (Python 3) |
| `scripts/extract-kernel.py` | Working (`lab` mode extracted `vmlinuz`, 60 modules, 36 `amdgpu` fw files) | macOS (Python 3) |
| `models.toml` | Skeleton created (URLs/SHA-256 `TBD`) | — |
| `crates/rustguard` | Working pure-Rust Tier 1 PII detector, token vault, inbound redaction, Luhn cards, API-key block, audit log, Personal Data Graph, loopback HTTP proxy + JSONL audit + **`proxy::run_selftest()`**, `0600` encrypted-blob vault writer | **macOS + QEMU (`PROXY_SELFTEST=PASS`)** |
| `crates/aid-core` | Scheduler config + `prepare_prompt` + **end-to-end `pipeline`** + **capability-gated `0600` Unix-socket `ipc`** | **macOS (`PIPELINE_SELFTEST=PASS`, `IPC_SELFTEST=PASS`)** |
| `crates/aid-sandbox` | Policy validator + **verified Linux `unshare` (5 ns) + `PR_SET_NO_NEW_PRIVS` + `seccomp-bpf` (`ptrace` + `AF_INET`/`AF_INET6`) + `Landlock` + `run_sandbox_selftest()`** | **macOS + QEMU `7.3.4-2-t2-noble` (`PASS`)** |
| `crates/aid-mail` | Maildir metadata/body reader, HTML sanitizer, draft-only writer (no auto-send) | macOS (`cargo test`) |
| `crates/aid-cron` | Persistent TSV pending queue, allowlisted templates, `approve`/`reject`, `systemd --user` `.service`/`.timer` file writer | **macOS + QEMU (`PASS`)** |
| `aid-llm` | Single shared `llama.cpp` Vulkan config (`DRI_PRIME=1`, UDS/loopback, GBNF JSON) + 6-tool allowlist (no raw bash) | macOS (`cargo test`) |
| `aid-ocr` | `OCRia-nano-1` CPU-only config (`use_gpu=false`, 0 VRAM) + structured Markdown block parser | macOS (`cargo test`) |
| `aid-voice` | Voice state machine (`PTT`/wake-word, `Silero VAD`, `whisper.cpp`, `Kokoro-82M` / `Piper` battery-saver, `/run/aid/scratch` check) | macOS (`cargo test`) |
| `aid-ui` | `AT-SPI` semantic `ref` tree formatter + password-manager / private-window blocklist | macOS (`cargo test`) |
| `aid-browser` | `moli` ephemeral `kiri` container contract (no shared cookies, scheme + SSRF URL validator) | macOS (`cargo test`) |
| `aid-index` | Opted-in root allowlist + secret-path exclusion + hybrid keyword/cosine ranking | macOS (`cargo test`) |
| `aid-cli` (`aid`) | Unified CLI: `status`, `guard`, `guard-proxy`, `serve-ipc`, `proxy-selftest`, `pipeline-selftest`, `ipc-selftest`, `sandbox-selftest`, `tools`, `models [list\|verify]`, `mail`, `cron`, `cron-demo` | **macOS + QEMU (`PASS`)** |
| `scripts/pack-lab-usb.sh` | Builds standalone UEFI `dist/usb/` (**~39 MB total**: `EFI/BOOT/BOOTX64.EFI`, `a1990/grub.cfg`, `vmlinuz`, `initrd.img`) | macOS + Docker (`alpine:3.21` `grub-mkstandalone`) |
| `A1990_BOOT_GUIDE.md` | Safe plain-English USB boot guide for the real MacBook Pro A1990 | Ready |
| **Milestone 4 — Full Mode Prep** | `--mode full` extracted **69 modules** (`nvme*`, `dm-crypt.ko`, `btrfs.ko` + 60 base) & 36 `amdgpu` fw into `dist/kernel-full/`; added `config/kiri/moli-compose.yml`, `config/nixos/post-install-a1990.sh`, and `config/models-pin-checklist.md` | macOS (NixOS build & A1990 NVMe install pending hardware) |
| **Milestone 2 — Live Kernel Isolation** | `aid sandbox-selftest` booted inside `7.3.4-2-t2-noble` (**2.83s**) and printed **`SANDBOX_SELFTEST=PASS`** (`namespaces=5`, `no_new_privs=1`, `landlock_ro=/models`, `landlock_rw=/run/aid/scratch`, forbidden read blocked, read-only write blocked, `1.1.1.1:80` blocked) | **QEMU (x86_64)** |
| `config/nftables/`, `config/systemd/`, `config/nixos/` | `a1990-aid.nft`, `rustguard.service`, `aid-mail-sync.{service,timer}`, `aid-backup.{service,timer}`, **`flake.nix` + `configuration.nix`** | Drafted (needs Linux/Nix evaluation test) |
| Linux+T2 boot / USB / A1990 hardware & native bindings (`ort`, `llama.cpp`, `AT-SPI`, `PipeWire`, `moli`, `Landlock`/`CLONE_NEWNET`) | Not wired/tested yet | — |

---

## Latest Test Results
Command: `./scripts/check-all.sh` inside `/Users/pradeepgangisetti/Desktop/Rust-OS-1990/a1990-os`  
Result: **30 passed, 0 failed, 0 warnings** (0.43s on Apple Silicon macOS)
* `rustguard`: **11/11** (added `vault_file`: rejects plaintext, writes `age` blob with `0600` permissions)
* `aid-cron`: **3/3**
* `aid-voice`: **3/3**
* `aid-sandbox`: **2/2**
* `aid-llm`: **2/2**
* `aid-ocr`: **2/2**
* `aid-ui`: **2/2**
* `aid-browser`: **2/2**
* `aid-core`: **1/1**
* `aid-mail`: **1/1**
* `aid-index`: **1/1**
* `aid-cli`: smoke-tested `status`, `guard` (with JSONL audit lines), `models` — all OK

* **Milestone 4 prep verified:** `extract-kernel.py --mode full` → **69 modules** (`nvme-auth`, `nvme-keyring`, `nvme-core`, `nvme`, `dm-crypt`, `btrfs` + 60 base) + 36 `amdgpu` firmware files in `dist/kernel-full/`. Safe `dist/kernel/` and `dist/usb/` remain strictly `--mode lab` (60 modules, zero `nvme`).
* **Live QEMU verification (2.68s, `RC: 0`):**
  * `SANDBOX_SELFTEST=PASS (namespaces=5, no_new_privs=1, seccomp_bpf=on, landlock_ro=/models, landlock_rw=/run/aid/scratch, net=blocked)`
  * `PROXY_SELFTEST=PASS (loopback=127.0.0.1, mask=200, secret_block=403)`
  * `aid cron propose /tmp/q.tsv morning daily daily_mail_digest` → `pending` → `approve` → wrote `aid-job-morning.service` & `aid-job-morning.timer`
  * Fixed real 1-byte classic-BPF jump offset bug caught by QEMU (`jf: 4` → `jf: 3` in `install_seccomp_filter`).
* **Live QEMU boot (2.33s, `RC: 0`) — all 4 selftests passed inside `7.3.4-2-t2-noble`:**
  * `SANDBOX_SELFTEST=PASS (namespaces=5, no_new_privs=1, seccomp_bpf=on, landlock_ro=/models, landlock_rw=/run/aid/scratch, net=blocked)`
  * `PROXY_SELFTEST=PASS (loopback=127.0.0.1, mask=200, secret_block=403)`
  * `IPC_SELFTEST=PASS (uds_mode=0600, bad_token=401, mask=ok, secret_block=ok)`
  * `PIPELINE_SELFTEST=PASS (mail_sanitize=ok, outbound_mask=ok, secret_block=ok, bash_rejected=ok, cron_pending_only=ok, inbound_redact=ok, ssrf_block=ok, atspi_block=ok)`
* **macOS `cargo test`:** **34 passed, 0 failed, 0 warnings**
* **USB folder refreshed:** `dist/usb/` (~40 MB total, zero `nvme`) ready for A1990 boot test.
* **USB folder refreshed:** `dist/usb/` rebuilt with latest verified static `aid` + `initrd.img`.
* `rust-1.85-alpine` build inside Colima compiled `aid-x86_64-musl` (683 KB static) with Linux `unshare`/`prctl` code cleanly, **0 warnings**.

---

## Next Recommended Steps
1. Wire **Linux-side isolation** in `crates/aid-sandbox` (`unshare`, `tmpfs`, `overlayfs`, `Landlock`, `seccomp`) and test inside Docker/QEMU.
2. Add **encrypted-at-rest vault persistence** in `rustguard` (`rage`/`age` + `oo7`) and a local OpenAI-compatible HTTP/UDS proxy.
3. Build **minimal Linux+T2 `--mode lab` USB initramfs packer** + `nftables` default-deny config + `systemd --user` units for first QEMU & A1990 boot.
4. Bind live local runtimes post-install: `llama.cpp` Vulkan (`aid-llm`), `ort` ONNX for `OCRia-nano-1` / `Silero VAD` / `Kokoro-82M` / `openWakeWord`, `whisper.cpp`, `AT-SPI` D-Bus (`aid-ui`), `moli` container IPC (`aid-browser`), and `tantivy` + `sqlite-vec` (`aid-index`).
