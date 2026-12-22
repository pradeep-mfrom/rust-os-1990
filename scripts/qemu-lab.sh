#!/usr/bin/env bash
# Boot helper for QEMU testing of the extracted T2 kernel (lab mode).
# Usage:
#   ./scripts/qemu-lab.sh --dry-run
#   ./scripts/qemu-lab.sh [path/to/initrd.img]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
KERNEL="$ROOT/dist/kernel/vmlinuz"
DRY_RUN=0
if [ "${1:-}" = "--dry-run" ]; then
    DRY_RUN=1
    shift
fi
INITRD="${1:-$ROOT/dist/kernel/initrd.img}"
CMD=(
    qemu-system-x86_64
    -machine q35
    -m 4096
    -smp 4
    -nographic
    -kernel "$KERNEL"
    -initrd "$INITRD"
    -append "console=ttyS0 intel_iommu=on iommu=pt pm_async=off panic=30"
)

if [ "$DRY_RUN" = "1" ]; then
    printf 'DRY RUN:'
    printf ' %q' "${CMD[@]}"
    echo
    exit 0
fi

if [ ! -f "$KERNEL" ]; then
    echo "Missing kernel: $KERNEL"
    echo "Run: python3 scripts/extract-kernel.py /Users/pradeepgangisetti/Desktop/OS/ubuntu-24.04-7.3.4-t2-noble.iso --mode lab"
    exit 1
fi
if [ ! -f "$INITRD" ]; then
    echo "Missing initrd: $INITRD"
    echo "Pack an x86_64-linux initramfs containing PID 1 + aid before booting."
    exit 1
fi

exec "${CMD[@]}"
