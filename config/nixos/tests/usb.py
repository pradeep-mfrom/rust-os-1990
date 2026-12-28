"""Tests the real USB image from start to finish in a virtual machine.

The machine has a disk laid out like the Mac's: Apple's EFI partition, an APFS
partition and an ExFAT one named LINUX. The test starts from the stick, installs,
restarts from the disk, signs in, and goes back from a bad update. It also proves
that the two Apple partitions are byte for byte the same afterwards.

    usb.py <image.iso> <folder for screenshots>
"""

import base64
import hashlib
import json
import os
import re
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ISO = Path(sys.argv[1]).resolve()
SHOTS = Path(sys.argv[2]).resolve()
WORK = Path(tempfile.mkdtemp(prefix="usb-test-", dir=os.environ.get("RUNNER_TEMP")))
DISK = WORK / "mac.img"
VARS = WORK / "vars.fd"
PASSWORD = "correct horse 9"
SECTOR = 4096  # the Mac's SSD uses 4096-byte sectors, unlike most PCs

MIB = 1024 * 1024
EFI = (1 * MIB, 300 * MIB)  # start, size
MACOS = (301 * MIB, 1024 * MIB)
LINUX = (1325 * MIB, 60 * 1024 * MIB)

# Gives the test a root shell. It is handed to the machine from outside, so the
# image under test is exactly the one people download.
SHELL_UNIT = """[Unit]
Description=Shell for the test
[Service]
ExecStart=/run/current-system/sw/bin/bash --noprofile --norc
StandardInput=tty-force
StandardOutput=tty
StandardError=journal
TTYPath=/dev/hvc1
Environment=HOME=/root PATH=/run/wrappers/bin:/run/current-system/sw/bin TERM=dumb
Restart=always
"""


def credential(name, text):
    data = base64.b64encode(text.encode()).decode()
    return ["-smbios", f"type=11,value=io.systemd.credential.binary:{name}={data}"]


class Machine:
    """One start of the machine, until it switches off."""

    def __init__(self, name, stick):
        self.name = name
        self.shots = 0
        qmp, shell = WORK / "qmp", WORK / "shell"
        for path in (qmp, shell):
            path.unlink(missing_ok=True)
        command = [
            "qemu-system-x86_64", "-machine", "q35,accel=kvm:tcg", "-cpu", "max", "-smp", "4", "-m", "6144",
            "-drive", f"if=pflash,format=raw,readonly=on,file={os.environ['OVMF_CODE']}",
            "-drive", f"if=pflash,format=raw,file={VARS}",
            "-drive", f"if=none,id=disk,format=raw,discard=unmap,file={DISK}",
            "-device", f"nvme,serial=mac,drive=disk,logical_block_size={SECTOR},physical_block_size={SECTOR}",
            "-device", "qemu-xhci", "-device", "usb-kbd", "-device", "usb-tablet",
            "-nic", "user,model=virtio-net-pci",
            "-vga", "none", "-device", "virtio-vga,xres=1440,yres=900", "-display", "none",
            "-serial", f"file:{SHOTS / (name + '-console.log')}",
            "-device", "virtio-serial", "-chardev", "null,id=c0", "-device", "virtconsole,chardev=c0",
            "-chardev", f"socket,id=c1,path={shell},server=on,wait=off", "-device", "virtconsole,chardev=c1",
            "-qmp", f"unix:{qmp},server=on,wait=off",
            *credential("systemd.extra-unit.test-shell.service", SHELL_UNIT),
            *credential("systemd.unit-dropin.multi-user.target", "[Unit]\nWants=test-shell.service\n"),
        ]
        if stick:
            command += ["-drive", f"if=none,id=stick,format=raw,readonly=on,file={ISO}",
                        "-device", "usb-storage,drive=stick,removable=on"]
        self.process = subprocess.Popen(command)
        self.qmp = self.connect(qmp).makefile("rw")
        self.qmp.readline()
        self.monitor("qmp_capabilities")
        self.shell = self.connect(shell)

    @staticmethod
    def connect(path):
        for _ in range(100):
            try:
                connection = socket.socket(socket.AF_UNIX)
                connection.connect(str(path))
                return connection
            except OSError:
                time.sleep(0.1)
        raise RuntimeError(f"the machine did not start: {path}")

    def monitor(self, command, **arguments):
        self.qmp.write(json.dumps({"execute": command, "arguments": arguments}) + "\n")
        self.qmp.flush()
        while True:
            reply = json.loads(self.qmp.readline())
            if "return" in reply:
                return reply["return"]
            if "error" in reply:
                raise RuntimeError(reply["error"])

    def screenshot(self, name):
        self.shots += 1
        path = SHOTS / f"{self.name}-{self.shots:02}-{name}.png"
        self.monitor("screendump", filename=str(path), format="png")
        print(f"   picture: {path.name}", flush=True)
        return path

    def press(self, *keys):
        self.monitor("send-key", keys=[{"type": "qcode", "data": key} for key in keys])
        time.sleep(0.15)

    def type(self, text):
        for character in text:
            self.press({" ": "spc"}.get(character, character))

    def wait_for_shell(self, timeout=900):
        """The shell answers once the system has started."""
        self.shell.settimeout(5)
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            self.shell.sendall(b"stty raw -echo; echo sh''ell-ready\n")
            try:
                seen = b""
                while b"shell-ready" not in seen:
                    seen += self.shell.recv(65536)
                time.sleep(3)
                self.shell.setblocking(False)
                try:
                    while self.shell.recv(65536):
                        pass
                except BlockingIOError:
                    pass
                self.shell.setblocking(True)
                return
            except TimeoutError:
                continue
        self.screenshot("no-shell")
        raise RuntimeError(f"{self.name}: the system did not start in {timeout} seconds")

    def run(self, command, timeout=300):
        """Runs a command as root and returns (exit code, output)."""
        encoded = base64.b64encode(command.encode()).decode()
        self.shell.settimeout(timeout)
        # Short lines, because a terminal cuts off long ones.
        self.shell.sendall(b": > /tmp/command\n")
        for i in range(0, len(encoded), 1000):
            self.shell.sendall(f"echo {encoded[i:i + 1000]} >> /tmp/command\n".encode())
        self.shell.sendall(
            b"base64 -d /tmp/command > /tmp/command.sh; bash /tmp/command.sh < /dev/null > /tmp/output 2>&1; "
            # Only the end, because the virtual console stalls on very long lines.
            b"echo \"<<$?:$(tail -c 20000 /tmp/output | base64 -w0)>>\"\n"
        )
        seen = b""
        while not (match := re.search(rb"<<(\d+):([A-Za-z0-9+/=]*)>>", seen)):
            seen += self.shell.recv(65536)
        return int(match[1]), base64.b64decode(match[2]).decode(errors="replace")

    def succeed(self, command, timeout=300):
        code, output = self.run(command, timeout)
        if code != 0:
            self.screenshot("failed")
            raise RuntimeError(f"{self.name}: failed ({code}): {command}\n{output}")
        return output

    def wait_until(self, command, timeout=300):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            code, output = self.run(command)
            if code == 0:
                return output
            time.sleep(3)
        self.screenshot("waited-too-long")
        print(self.run("journalctl --boot --no-pager --lines 80")[1])
        raise RuntimeError(f"{self.name}: still failing after {timeout} seconds: {command}\n{output}")

    def switch_off(self):
        self.shell.sendall(b"systemctl poweroff\n")
        self.process.wait(timeout=300)

    def unlock(self):
        """Types the disk password at the startup prompt."""
        previous = None
        deadline = time.monotonic() + 600
        # The prompt is there once the picture stops changing.
        while time.monotonic() < deadline:
            time.sleep(8)
            picture = self.screenshot("starting").read_bytes()
            if picture == previous:
                break
            previous = picture
        self.type(PASSWORD)
        self.press("ret")


def step(text):
    print(f"\n== {text}", flush=True)


def make_disk():
    """A disk laid out as macOS leaves it after adding a LINUX partition."""
    with DISK.open("wb") as disk:
        disk.truncate(80 * 1024 * MIB)
    table = f"""label: gpt
start={EFI[0] // SECTOR}, size={EFI[1] // SECTOR}, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name="EFI System Partition"
start={MACOS[0] // SECTOR}, size={MACOS[1] // SECTOR}, type=7C3457EF-0000-11AA-AA11-00306543ECAC
start={LINUX[0] // SECTOR}, size={LINUX[1] // SECTOR}, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, name="LINUX"
"""
    subprocess.run(["sfdisk", "--quiet", "--sector-size", str(SECTOR), DISK], input=table, text=True, check=True)

    part = WORK / "part.img"
    for start, size, make in (
        (*EFI, ["mkfs.vfat", "-F", "32", "-S", str(SECTOR), "-n", "EFI"]),
        (*MACOS, ["mkapfs"]),
    ):
        with part.open("wb") as image:
            image.truncate(size)
        subprocess.run([*make, part], check=True, stdout=subprocess.DEVNULL)
        with part.open("rb") as image, DISK.open("r+b") as disk:
            disk.seek(start)
            shutil.copyfileobj(image, disk, 16 * MIB)
        part.unlink()


def fingerprint(area):
    start, size = area
    digest = hashlib.sha256()
    with DISK.open("rb") as disk:
        disk.seek(start)
        while size:
            chunk = disk.read(min(size, 16 * MIB))
            digest.update(chunk)
            size -= len(chunk)
    return digest.hexdigest()


# Made-up firmware with the names macOS uses on this Mac.
FAKE_FIRMWARE = """
set -e
modprobe apfs
mkdir -p /tmp/apfs
mount -t apfs -o readwrite /dev/nvme0n1p2 /tmp/apfs
firmware=/tmp/apfs/usr/share/firmware
mkdir -p $firmware/wifi/C-4364__s-B2 $firmware/bluetooth
for name in kauai.trx kauai.clmb kauai-X3.txcb; do echo "fake $name" > $firmware/wifi/C-4364__s-B2/$name; done
echo "boardtype=fake" > "$firmware/wifi/C-4364__s-B2/P-kauai-ID_M-HRPN-m-6.6__V-m__m-7.7.txt"
umount /tmp/apfs
"""


def main():
    SHOTS.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(os.environ["OVMF_VARS"], VARS)
    VARS.chmod(0o600)
    make_disk()

    step("Start from the USB stick")
    stick = Machine("stick", stick=True)
    stick.wait_for_shell()
    stick.wait_until("pgrep -u live -f cosmic-panel", 600)
    time.sleep(30)
    stick.screenshot("desktop")
    print(stick.succeed("a1990-check; uname -r; free -m; df -h /"))

    apple_kernel = stick.run("modinfo apfs")[0] == 0
    if apple_kernel:
        step("Copy the Apple firmware from macOS")
        stick.succeed(FAKE_FIRMWARE)
        stick.switch_off()
        before = fingerprint(EFI), fingerprint(MACOS)
        stick = Machine("stick2", stick=True)
        stick.wait_for_shell()
        try:
            print(stick.wait_until("find /lib/firmware/brcm/ -type f | grep brcmfmac4364b2", 120))
        finally:
            print(stick.run("journalctl --boot --no-pager --unit apple-firmware")[1], flush=True)
    else:
        before = fingerprint(EFI), fingerprint(MACOS)

    step("The installer window opens")
    stick.wait_until("pgrep -u live -f cosmic-panel", 600)
    # The panel starts a moment before the session tells systemd which display to use.
    stick.wait_until("systemctl --user --machine live@ show-environment | grep -q ^WAYLAND_DISPLAY=", 120)
    stick.succeed(
        "su - live -c 'XDG_RUNTIME_DIR=/run/user/$(id -u) "
        "systemd-run --quiet --user --collect bash -lc a1990-install-window'"
    )
    stick.wait_until("pgrep -u live zenity", 60)
    time.sleep(10)
    stick.screenshot("installer")
    stick.run("pkill -u live zenity")

    step("The installer refuses the Apple partitions")
    choices = stick.succeed("a1990-install list")
    print(choices)
    assert [line.split("\t")[0] for line in choices.splitlines()] == ["/dev/nvme0n1p3"], choices
    for part in ("/dev/nvme0n1p1", "/dev/nvme0n1p2", "/dev/sda1"):
        assert stick.run(f"echo {shlex.quote(PASSWORD)} | a1990-install run {part} anna Anna")[0] != 0, part

    step("Install")
    # Installing twice covers starting over after an attempt that failed halfway.
    for attempt in range(2):
        part = stick.succeed("a1990-install list").split("\t")[0]
        if attempt:
            stick.succeed(
                # Only the installer itself has cryptsetup at hand.
                "cryptsetup=$(ls /nix/store/*-cryptsetup-*/bin/cryptsetup | head -n 1); "
                f"printf %s {shlex.quote(PASSWORD)} | $cryptsetup open --key-file - {part} a1990"
                " && mount /dev/mapper/a1990 /mnt"
            )
        # In the background, so that a failure can show how far it got.
        stick.succeed(
            f"rm -f /tmp/result; (echo {shlex.quote(PASSWORD)} | a1990-install run {part} anna 'Anna Example'"
            "; echo $? > /tmp/result) < /dev/null > /tmp/install.log 2>&1 &"
        )
        try:
            result = stick.wait_until("cat /tmp/result", 1200)
        finally:
            print(stick.run("tail -n 40 /tmp/install.log; ps -ef --forest | grep -v '\\[' | tail -n 25; free -m")[1], flush=True)
        assert result.strip() == "0", "the installer failed"
    stick.switch_off()
    assert (fingerprint(EFI), fingerprint(MACOS)) == before, "an Apple partition changed"
    print("Both Apple partitions are unchanged.")

    step("Start from the disk and sign in")
    disk = Machine("disk", stick=False)
    disk.unlock()
    disk.wait_for_shell()
    disk.wait_until("systemctl is-active greetd", 300)
    time.sleep(20)
    disk.screenshot("sign-in")
    disk.type(PASSWORD)
    disk.press("ret")
    disk.wait_until("pgrep -u anna -f cosmic-panel", 300)
    time.sleep(30)
    disk.screenshot("desktop")
    print(disk.succeed("id anna; getent passwd anna; lsblk -o NAME,SIZE,TYPE,FSTYPE,PARTLABEL,MOUNTPOINTS; bootctl list --no-pager | grep title"))
    assert "wheel" in disk.succeed("id anna")
    if apple_kernel:
        disk.succeed("find /lib/firmware/brcm/ -type f | grep brcmfmac4364b2")
    broken = disk.succeed("systemctl --failed --plain --no-legend | grep -v flathub.service || true")
    assert not broken.strip(), broken

    step("The account survives an update")
    disk.succeed("/nix/var/nix/profiles/system/bin/switch-to-configuration test", 600)
    assert "wheel" in disk.succeed("id anna")

    if flake := os.environ.get("UPDATE_FLAKE"):
        step("Check for updates")
        output = disk.succeed(f"a1990-update {shlex.quote(flake)}", 1800)
        print(output[-1500:])
        assert "Already up to date" in output

        step("Install an ordinary update")
        # It changes the initrd, as new packages do, and keeps the Apple kernel.
        source, _, name = flake.partition("#")
        newer = f"""
          {{
            inputs.now.url = "{source}";
            outputs = {{ now, ... }}: {{
              nixosConfigurations.{name} = now.nixosConfigurations.{name}.extendModules {{
                modules = [ {{
                  boot.initrd.kernelModules = [ "loop" ];
                  environment.etc.a1990-newer.text = "yes";
                }} ];
              }};
            }};
          }}
        """
        disk.succeed(f"mkdir /tmp/newer && printf %s {shlex.quote(newer)} > /tmp/newer/flake.nix")
        output = disk.succeed(f"a1990-update path:/tmp/newer#{name}", 1800)
        print(output[-1500:])
        assert "The update is ready" in output
        disk.succeed("test -e /nix/var/nix/profiles/system/etc/a1990-newer")

    step("Go back from a bad update")
    # The radeon-off system stands in for the update: it is easy to tell apart.
    disk.succeed(
        "nix-env --profile /nix/var/nix/profiles/system --set "
        "$(readlink -f /nix/var/nix/profiles/system/specialisation/radeon-off) && "
        "/nix/var/nix/profiles/system/bin/switch-to-configuration boot", 600
    )
    print(disk.succeed("bootctl list --no-pager | grep -E 'title|version|id:'"))
    disk.switch_off()

    updated = Machine("updated", stick=False)
    updated.unlock()
    updated.wait_for_shell()
    assert "blacklist=amdgpu" in updated.succeed("cat /proc/cmdline")
    updated.switch_off()

    older = Machine("older", stick=False)
    # The boot menu, from top to bottom: the bad update, the first install, its
    # radeon-off entry, firmware settings. Going down until the end holds it open.
    for _ in range(40):
        older.press("down")
        time.sleep(0.25)
    older.press("up")
    older.press("up")
    older.screenshot("boot-menu")
    older.press("ret")
    older.unlock()
    older.wait_for_shell()
    print(older.succeed("cat /proc/cmdline; readlink /run/booted-system /nix/var/nix/profiles/system"))
    assert "blacklist=amdgpu" not in older.succeed("cat /proc/cmdline"), "still the bad update"
    older.switch_off()

    print("\nEverything passed.")


try:
    main()
finally:
    subprocess.run(["pkill", "-f", str(WORK)], check=False)
    shutil.rmtree(WORK, ignore_errors=True)
