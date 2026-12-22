#!/usr/bin/env bash
# End-to-end verification script for a1990-os on the macOS build host.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

echo "=== 1. Cargo unit tests (all 12 crates) ==="
cargo test

echo "=== 2. aid CLI smoke checks ==="
cargo run -q --bin aid -- status
cargo run -q --bin aid -- tools
cargo run -q --bin aid -- models list models.toml
cargo run -q --bin aid -- cron-demo daily_mail_digest

echo "=== 3. Lab kernel safety check (no nvme/ahci/vmd/sdhci/mmc_block) ==="
if [ -f dist/kernel/modules.list ]; then
    if grep -E '^(nvme|ahci|vmd|sdhci|mmc_block)' dist/kernel/modules.list; then
        echo "ERROR: forbidden internal-disk module found in lab modules.list!"
        exit 1
    fi
    echo "OK: lab modules.list contains $(wc -l < dist/kernel/modules.list | tr -d ' ') modules, zero internal-disk drivers."
else
    echo "SKIP: dist/kernel/modules.list not extracted yet."
fi

echo "=== 4. Shell script syntax check ==="
bash -n scripts/check-all.sh scripts/qemu-lab.sh
echo "OK: all checks passed."
