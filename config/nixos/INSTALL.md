# Installing the everyday desktop on the A1990

This puts the full desktop on the internal disk **next to macOS**. It has been
tested in a virtual machine only. Nobody has run it on a real A1990 yet, so
treat the first install as an experiment.

> **Back up the Mac first**, and keep macOS installed. macOS is the only source
> of Apple firmware updates and the easiest way back if something goes wrong.

## Try it without touching the Mac

On any Linux computer with Nix:

```sh
nix run ./config/nixos#vm
```

Log in as `me` with the password `test`. Delete `a1990-rust-os.qcow2` afterwards
to forget everything done inside it.

## 1. Test the hardware from a USB stick

Do this before changing the disk. The community live image runs from USB and uses
the same Apple T2 drivers as this configuration.

1. Follow the t2linux [pre-install guide](https://wiki.t2linux.org/guides/preinstall/)
   to allow booting from USB. In Startup Security Utility that means **No Security**
   and **Allow booting from external or removable media**.
2. Get the T2 NixOS image from
   [t2linux/nixos-t2-iso](https://github.com/t2linux/nixos-t2-iso) and write it to
   a USB stick.
3. Hold **Option (⌥)** while starting, then pick the orange **EFI Boot** entry.
4. Check the keyboard, trackpad, screen brightness and sound. Then close the lid
   for a minute and open it again.

Have a USB-C Ethernet adapter or a USB keyboard nearby if you can. Wi-Fi does not
work in the installer until Apple's firmware has been loaded.

## 2. Make room in macOS

In Disk Utility choose **Partition**, then **+**, then **Add Partition** (not
"Volume"). Pick any format except APFS, and at least 100 GB. The size cannot be
changed later.

## 3. Install

Boot the USB stick again and follow the t2linux
[NixOS guide](https://wiki.t2linux.org/distributions/nixos/installation/) for
partitioning and getting online. Encrypt the Linux partition with LUKS when you
create it.

> **This is the step that can destroy data.** Only ever format the partition you
> made in step 2. Leave the ~300 MB EFI partition and the APFS partition alone;
> mount the EFI partition at `/mnt/boot` without formatting it.

With the new root mounted at `/mnt`:

```sh
git clone https://github.com/pradeep-mfrom/rust-os-1990 /mnt/etc/rust-os
cd /mnt/etc/rust-os

# Describe this Mac's disks, and let the flake see the file.
nixos-generate-config --root /mnt --show-hardware-config \
  > config/nixos/hardware-configuration.nix
git add --force --intent-to-add config/nixos/hardware-configuration.nix

nixos-install --flake ./config/nixos#a1990
nixos-enter --root /mnt -c 'passwd me'
```

The login name is `me`. To use another, change `username` in `configuration.nix`
before installing.

The first install compiles the T2 kernel, which can take hours. It also downloads
the Wi-Fi firmware from Apple.

## 4. Everyday use

| To | Do this |
| :--- | :--- |
| Start Linux | Hold Option (⌥) at startup and pick **EFI Boot** |
| Start macOS | Hold Option (⌥) at startup and pick **Macintosh HD** |
| Install an app | Open **COSMIC Store** |
| Watch streaming video | Use **Firefox** (LibreWolf blocks it by default) |
| Add a printer | Open **Print Settings** |
| Scan a page | Open **Document Scanner** |
| Update the system | `cd /etc/rust-os/config/nixos && sudo nix flake update && sudo nixos-rebuild switch --flake .#a1990` |
| Undo a bad update | Pick an older entry in the boot menu |
| Fix a Mac that won't wake from sleep | Pick the **radeon-off** entry in the boot menu |

`radeon-off` also turns off anything that needs the Radeon, including GPU
acceleration for local AI.
