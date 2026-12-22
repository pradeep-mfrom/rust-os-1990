#!/usr/bin/env bash
# Build dist/usb/ — safe RAM-booting USB folder for MacBook Pro A1990 (--mode lab, NO nvme).
# Copies NOTHING to any physical disk; outputs only inside dist/usb/.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VMLINUZ="$ROOT/dist/kernel/vmlinuz"
INITRD="$ROOT/dist/kernel/initrd.img"
OUT="$ROOT/dist/usb"

if [ ! -f "$VMLINUZ" ] || [ ! -f "$INITRD" ]; then
    echo "Missing kernel or initrd in $ROOT/dist/kernel/"
    exit 1
fi

rm -rf "$OUT"
mkdir -p "$OUT/EFI/BOOT" "$OUT/a1990"

cp "$VMLINUZ" "$OUT/a1990/vmlinuz"
cp "$INITRD" "$OUT/a1990/initrd.img"

cat > "$OUT/a1990/grub.cfg" <<'EOF'
set timeout=5
set default=0

search --no-floppy --set=root --file /a1990/vmlinuz

menuentry "A1990 Rust OS — Lab Boot (RAM only, NO internal disk)" {
    linux /a1990/vmlinuz console=tty0 intel_iommu=on iommu=pt pm_async=off panic=30
    initrd /a1990/initrd.img
}

menuentry "A1990 Rust OS — Lab Boot (verbose kernel logs)" {
    linux /a1990/vmlinuz console=tty0 intel_iommu=on iommu=pt pm_async=off debug
    initrd /a1990/initrd.img
}

menuentry "Restart" {
    reboot
}
EOF

# Build a clean standalone UEFI x86_64 GRUB binary that embeds our grub.cfg
docker run --rm --platform linux/amd64 -v "$OUT:/out" alpine:3.21 sh -c '
    apk add -q --no-cache grub-efi &&
    grub-mkstandalone \
        -O x86_64-efi \
        -o /out/EFI/BOOT/BOOTX64.EFI \
        --modules="part_gpt part_msdos fat search search_fs_file normal linux configfile echo reboot all_video" \
        "boot/grub/grub.cfg=/out/a1990/grub.cfg"
'

echo "Built $OUT:"
find "$OUT" -type f -exec ls -lh {} +
