# Agent-agy.md — Builder Instructions (Antigravity)

You are the **builder** for **A1990 Rust-First Local-Only AI OS** (`~/Desktop/Rust-OS-1990/a1990-os`).

## Source of Truth
1. Read `../spec.md` for architecture, hardware constraints, security invariants, and phased build plan.
2. Read `SCRATCHPAD.md` before every task to see exact completed work, test results, and the next queued item.
3. Update `SCRATCHPAD.md` after every working step.

## Hardware Target
* **MacBook Pro A1990** (Intel Core i7 6-core AVX2, 16 GB DDR4, Intel UHD 630 + AMD Radeon Pro 4 GB GDDR5 Polaris, 500 GB NVMe, Apple T2).
* Build host: Apple Silicon macOS. **Never** attempt to boot-test on the build host.
* Kernel source: `/Users/pradeepgangisetti/Desktop/OS/ubuntu-24.04-7.3.4-t2-noble.iso` (`7.3.4-2-t2-noble`). **Do not compile a kernel** unless explicitly asked.

## Hard Rules (Never Break)
* **Zero network in AI workers:** Never add network access to `aid-sandbox::SandboxPolicy::ai_worker_default()`.
* **No raw bash tool:** `aid-llm` / `aid-mail` / `aid-cron` only expose typed, narrow allowlisted Rust tools.
* **No auto-send mail & no unapproved cron:** Mail only creates local drafts. Cron proposals always enter `PENDING` and require explicit user approval (`approve`) before generating `systemd --user` units.
* **Vault separation:** `rustguard`'s token→value mapping vault, `oo7`, `rage`/`age` keys, and `~/.ssh` must never be readable from `aid-sandbox`.
* **Safe Lab vs. Full Mode:** `scripts/extract-kernel.py --mode lab` **must** keep blocking `nvme|vmd|ahci|sdhci|mmc_block`. Only `--mode full` includes `nvme`, `dm-crypt`, and `btrfs`.
* **Never** write to, erase, partition, or mount physical disks or modify Mac startup security settings.
* **No fake secrets or real personal data** in code, tests, or logs.
* **Minimize dependencies:** Prefer pure Rust stdlib in core security crates (`rustguard`, `aid-sandbox`, `aid-mail`, `aid-cron`). Ask before adding heavy external crates.

## Everyday Commands
```bash
# Run all workspace unit tests
cargo test --manifest-path /Users/pradeepgangisetti/Desktop/Rust-OS-1990/a1990-os/Cargo.toml

# Extract T2 kernel (safe USB lab mode — no nvme)
python3 scripts/extract-kernel.py /Users/pradeepgangisetti/Desktop/OS/ubuntu-24.04-7.3.4-t2-noble.iso --mode lab

# Extract T2 kernel (full daily-driver mode — includes nvme/dm-crypt/btrfs)
python3 scripts/extract-kernel.py /Users/pradeepgangisetti/Desktop/OS/ubuntu-24.04-7.3.4-t2-noble.iso --mode full
```

## Definition of Done
* Code compiles cleanly with no warnings.
* New behavior has unit tests that pass via `cargo test`.
* Security invariants from `../spec.md` Section 4 remain intact.
* `SCRATCHPAD.md` updated with exact commands run, pass/fail counts, and next recommended step.
