#!/usr/bin/env python3
"""Pack a minimal bootable lab initrd.img for QEMU and safe A1990 USB tests.

Includes:
- static `/bin/busybox` + essential symlinks (`/bin/sh`, `mount`, `poweroff`, ...)
- static `/usr/bin/aid` (`x86_64-unknown-linux-musl`)
- `/init` that mounts `/proc`, `/sys`, `/dev`, and `/run/aid/scratch` (`tmpfs`),
  runs `aid status` + `aid tools`, then opens an interactive shell on console.
- `/etc/models.toml`
- `/usr/lib/modules/*` from `dist/kernel/modules/` (refuses internal-disk drivers!)

Usage:
    python3 scripts/pack-lab-initrd.py --busybox dist/busybox --aid dist/aid-x86_64-musl
"""
import argparse
import gzip
import os
import re
import sys

FORBIDDEN = re.compile(r"^(nvme|vmd|ahci|sdhci|mmc_block)")

BUSY_LINKS = [
    "sh", "mount", "umount", "mkdir", "chmod", "ls", "cat", "uname", "echo",
    "poweroff", "reboot", "sleep", "grep", "dmesg", "ip", "free", "ps", "id",
    "env", "test", "clear", "head", "tail", "wc", "rm", "cp", "mv", "pwd",
    "touch", "ln", "mdev", "insmod", "lsmod",
]

INIT_SCRIPT = """#!/bin/sh
export PATH=/usr/bin:/bin:/sbin

mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
mkdir -p /dev/pts /run/aid/scratch /tmp /models
mount -t devpts devpts /dev/pts
mount -t tmpfs -o mode=0700,size=512M,nodev,nosuid,noexec tmpfs /run/aid/scratch
mount -t tmpfs -o mode=1777,size=256M tmpfs /tmp
ip link set lo up 2>/dev/null || true

echo ""
echo "========================================================"
echo "  A1990 Rust-First Local-Only AI OS — LAB BOOT (NO NVME)"
echo "  Kernel: $(uname -r) ($(uname -m))"
echo "========================================================"
echo ""

if [ -x /usr/bin/aid ]; then
    /usr/bin/aid status
    echo ""
    /usr/bin/aid guard "Email john@example.com SSN 123-45-6789 key sk-testFAKEKEY0000111122223333"
    echo ""
    /usr/bin/aid models list /etc/models.toml
    echo ""
    echo "model-ok" > /models/allowed.txt
    echo "top-secret-fake" > /tmp/forbidden-secret.txt
    /usr/bin/aid sandbox-selftest || true
    /usr/bin/aid proxy-selftest || true
    /usr/bin/aid ipc-selftest || true
    /usr/bin/aid pipeline-selftest || true
    rm -f /tmp/forbidden-secret.txt /run/aid/scratch/ok.txt
    echo ""
fi

echo "Scratch tmpfs:"
grep /run/aid/scratch /proc/mounts || true
echo ""
echo "Dropping to interactive shell (type 'poweroff -f' to exit QEMU)."
exec /bin/sh
"""


class Cpio:
    """Linux initramfs `newc` archive writer (stdlib only)."""

    def __init__(self):
        self.out = []
        self.ino = 0

    def add(self, name, mode, data=b"", rdev=(0, 0), links=1, ino=None):
        if ino is None:
            self.ino += 1
            ino = self.ino
        n = name.lstrip("/").encode() + b"\0"
        fields = (ino, mode, 0, 0, links, 0, len(data), 0, 0, *rdev, len(n), 0)
        head = b"070701" + b"".join(b"%08X" % x for x in fields) + n
        self.out.append(head)
        self.out.append(b"\0" * (-len(head) % 4))
        self.out.append(data)
        self.out.append(b"\0" * (-len(data) % 4))

    def dir(self, path, mode=0o755):
        self.add(path, 0o040000 | mode)

    def file(self, path, data, mode=0o644):
        self.add(path, 0o100000 | mode, data)

    def symlink(self, path, target):
        self.add(path, 0o120777, target.encode())

    def done(self):
        self.add("TRAILER!!!", 0, ino=0)
        return b"".join(self.out)


def verify_elf64_x86(path):
    with open(path, "rb") as h:
        hdr = h.read(20)
    if hdr[:5] != b"\x7fELF\x02":
        raise SystemExit(f"{path} is not a 64-bit ELF binary")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--busybox", required=True, help="Path to static x86_64 Linux busybox binary")
    ap.add_argument("--aid", required=True, help="Path to static x86_64-musl aid binary")
    ap.add_argument("--modules-dir", default="dist/kernel/modules")
    ap.add_argument("--models-toml", default="models.toml")
    ap.add_argument("--out", default="dist/kernel/initrd.img")
    args = ap.parse_args()

    verify_elf64_x86(args.busybox)
    verify_elf64_x86(args.aid)

    c = Cpio()
    for d in [
        "/bin", "/sbin", "/usr", "/usr/bin", "/usr/lib", "/usr/lib/modules",
        "/dev", "/proc", "/sys", "/run", "/run/aid", "/run/aid/scratch",
        "/tmp", "/etc", "/models", "/root",
    ]:
        c.dir(d)
    c.symlink("/lib", "usr/lib")

    # Device nodes needed before devtmpfs mounts
    c.add("/dev/console", 0o020600, rdev=(5, 1))
    c.add("/dev/null", 0o020666, rdev=(1, 3))

    # Init + busybox + static aid
    c.file("/init", INIT_SCRIPT.encode(), 0o755)
    with open(args.busybox, "rb") as h:
        c.file("/bin/busybox", h.read(), 0o755)
    for name in BUSY_LINKS:
        c.symlink(f"/bin/{name}", "busybox")

    with open(args.aid, "rb") as h:
        c.file("/usr/bin/aid", h.read(), 0o755)

    if os.path.isfile(args.models_toml):
        with open(args.models_toml, "rb") as h:
            c.file("/etc/models.toml", h.read(), 0o644)

    # Copy lab modules (strictly refusing internal-disk drivers)
    mod_count = 0
    if os.path.isdir(args.modules_dir):
        for name in sorted(os.listdir(args.modules_dir)):
            if FORBIDDEN.match(name):
                raise SystemExit(f"Refusing forbidden internal-disk module in lab initrd: {name}")
            path = os.path.join(args.modules_dir, name)
            if os.path.isfile(path):
                with open(path, "rb") as h:
                    c.file(f"/usr/lib/modules/{name}", h.read(), 0o644)
                mod_count += 1

    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    blob = gzip.compress(c.done(), 6, mtime=0)
    with open(args.out, "wb") as out:
        out.write(blob)

    print(f"Packed {args.out}: {len(blob) // 1024} KB ({mod_count} lab modules, busybox + static aid)")


if __name__ == "__main__":
    main()
