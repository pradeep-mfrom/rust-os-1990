#!/usr/bin/env python3
"""Extract the T2 Linux 7.3.4 kernel and required modules from the T2 Ubuntu ISO.

Usage:
    python3 scripts/extract-kernel.py /path/to/ubuntu-24.04-7.3.4-t2-noble.iso --mode lab
    python3 scripts/extract-kernel.py /path/to/ubuntu-24.04-7.3.4-t2-noble.iso --mode full

Modes:
    lab  - Safe USB RAM-boot mode (excludes nvme/ahci/vmd/sdhci/mmc_block).
    full - Daily-driver mode (includes nvme, dm-crypt, btrfs for LUKS2 SSD install).
"""
import argparse
import hashlib
import os
import re
import sys

sys.dont_write_bytecode = True
from isoread import Squashfs, iso_files

KNOWN_ISOS = {
    "028975c0dd9bb79118c38818d623a384cb6a9e0912c7be1f9479ccdeed4a3525": "7.3.4-2-t2-noble",
}

BASE_DRIVERS = [
    # T2 bridge, keyboard, trackpad, Touch Bar, SMC sensors
    "hid-generic", "usbhid", "hid-apple", "hid-magicmouse",
    "hid-appletb-bl", "hid-appletb-kbd",
    "t2bce_core", "t2bce_vhci", "t2bce_audio",
    "macsmc-core", "macsmc-acpi", "macsmc-power", "macsmc-hwmon",
    "leds-macsmc", "rtc-macsmc",
    # Dual GPU (Intel UHD 630 default + Radeon Pro 4GB Vulkan on-demand)
    "i915", "amdgpu", "apple-gmux",
    # USB storage (for USB boot/stick)
    "usb-storage", "uas",
    # Wireless
    "brcmfmac",
    # Sandboxing, compressed RAM, firewall, containers (kiri / podman)
    "overlay", "zram", "zstd_compress",
    "nf_tables", "nft_ct", "nft_nat",
    "veth", "bridge",
]

FULL_ONLY_DRIVERS = [
    "nvme", "dm-crypt", "btrfs",
]

FORBIDDEN_IN_LAB = re.compile(r"/(nvme|vmd|ahci|sdhci|mmc_block)")
AMD_FIRMWARE_RE = re.compile(r"(polaris11|vega12)_")


def resolve_modules(dep_text, names, mode):
    deps = {}
    for line in dep_text.splitlines():
        path, _, rest = line.partition(":")
        deps[path] = rest.split()
    by_name = {
        re.sub(r"\.ko.*", "", os.path.basename(p)).replace("_", "-"): p
        for p in deps
    }
    order = []

    def add(path):
        if path not in order:
            for dep in reversed(deps[path]):
                add(dep)
            order.append(path)

    missing = []
    for name in names:
        path = by_name.get(name.replace("_", "-"))
        if not path:
            missing.append(name)
            continue
        add(path)

    if mode == "lab":
        bad = [p for p in order if FORBIDDEN_IN_LAB.search(p)]
        if bad:
            raise SystemExit(f"Refusing forbidden internal-disk drivers in lab mode: {bad}")
    return order, missing


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("iso", help="Path to T2 Ubuntu ISO")
    ap.add_argument("--mode", choices=["lab", "full"], default="lab", help="lab excludes nvme; full includes nvme/dm-crypt/btrfs")
    ap.add_argument("--out", default="dist/kernel", help="Output directory")
    ap.add_argument("--skip-sha256", action="store_true", help="Skip SHA-256 verification for faster repeat runs")
    args = ap.parse_args()

    out_mod = os.path.join(args.out, "modules")
    out_fw = os.path.join(args.out, "firmware", "amdgpu")
    os.makedirs(out_mod, exist_ok=True)
    os.makedirs(out_fw, exist_ok=True)

    with open(args.iso, "rb") as f:
        if not args.skip_sha256:
            print("Verifying ISO SHA-256...")
            h = hashlib.sha256()
            while chunk := f.read(1 << 22):
                h.update(chunk)
            digest = h.hexdigest()
            kver = KNOWN_ISOS.get(digest)
            if not kver:
                raise SystemExit(f"Unknown ISO SHA-256: {digest}")
            print(f"Verified known T2 kernel: {kver}")
        else:
            kver = "7.3.4-2-t2-noble"

        files = iso_files(f)
        sq_path = next(p for p in files if p.endswith("filesystem.squashfs"))
        off, _ = files[sq_path]
        fs = Squashfs(f, off)

        # Kernel image & config
        vmlinuz = fs.read(f"/boot/vmlinuz-{kver}")
        config = fs.read(f"/boot/config-{kver}")
        with open(os.path.join(args.out, "vmlinuz"), "wb") as out:
            out.write(vmlinuz)
        with open(os.path.join(args.out, f"config-{kver}"), "wb") as out:
            out.write(config)

        # Resolve & extract modules
        mod_root = f"/usr/lib/modules/{kver}"
        dep_text = fs.read(f"{mod_root}/modules.dep").decode()
        requested = list(BASE_DRIVERS) + (FULL_ONLY_DRIVERS if args.mode == "full" else [])
        mod_paths, missing = resolve_modules(dep_text, requested, args.mode)

        manifest = []
        for rel in mod_paths:
            full = f"{mod_root}/{rel}"
            dest = os.path.join(out_mod, os.path.basename(rel))
            with open(dest, "wb") as out:
                out.write(fs.read(full))
            manifest.append(os.path.basename(rel))

        with open(os.path.join(args.out, "modules.list"), "w") as out:
            out.write("\n".join(manifest) + "\n")

        # Radeon Pro (Polaris 11 / Vega 12) firmware
        fw_count = 0
        for name in fs.listdir("/usr/lib/firmware/amdgpu"):
            if AMD_FIRMWARE_RE.match(name):
                src = f"/usr/lib/firmware/amdgpu/{name}"
                node = fs.node(src)
                dest = os.path.join(out_fw, name)
                if node[0] == "link":
                    if os.path.lexists(dest):
                        os.unlink(dest)
                    os.symlink(node[1], dest)
                else:
                    with open(dest, "wb") as out:
                        out.write(fs.read(src))
                fw_count += 1

        print(f"Done ({args.mode} mode): extracted vmlinuz, {len(mod_paths)} modules, {fw_count} amdgpu firmware files -> {args.out}")
        if missing:
            print(f"Note (built-in or not found as standalone modules): {', '.join(missing)}")


if __name__ == "__main__":
    main()
