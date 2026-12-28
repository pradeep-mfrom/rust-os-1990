# Linux on the MacBook Pro A1990

Everything here has been tested in virtual machines only. Nobody has run it on a
real A1990 yet, so go in this order: try it from USB first, then decide.

> **Back up the Mac before installing**, and keep macOS. It is the only source of
> Apple firmware updates and the easiest way back.

## 1. Make the USB stick

You need a stick of 16 GB or more. Everything on it is erased.

1. On GitHub, open **Actions → USB image**, pick the newest green run and download
   **a1990-linux.iso** at the bottom of the page.
2. Write it with [balenaEtcher](https://etcher.balena.io), or in the macOS Terminal:

   ```sh
   diskutil list external              # find the stick, for example /dev/disk4
   diskutil unmountDisk /dev/diskN
   sudo dd if=~/Downloads/a1990-linux.iso of=/dev/rdiskN bs=4m
   ```

   Check the disk number twice: `dd` erases whatever you name.

## 2. Let the Mac start from USB

1. Start the Mac while holding **Command (⌘) + R** and sign in.
2. Open **Utilities → Startup Security Utility**.
3. Choose **No Security** and **Allow booting from external or removable media**.

## 3. Try it

1. Plug in the stick, start while holding **Option (⌥)** and pick **EFI Boot**.
2. The desktop opens by itself. Nothing on the Mac's disk is changed. If the screen
   locks, the password is `live`.
3. Open **Hardware check** on the desktop. It lists what works, asks a few
   questions and saves a report in the home folder. The stick forgets everything
   when it switches off, so copy the report somewhere or take a photo.

Wi-Fi uses Apple's own firmware, which may not be shared, so the stick copies it
from the macOS on the same Mac. If Wi-Fi is missing, run `sudo apple-firmware` in
the terminal to see why.

If the Mac does not wake from sleep, start again and pick the **radeon-off** entry.
It switches the Radeon graphics chip off, which has fixed sleep for another owner
of this model.

## 4. Install

1. In macOS, open **Disk Utility**, select the internal disk and choose
   **Partition → + → Add Partition** (not Add Volume). Name it **LINUX**, format
   **ExFAT**, at least 40 GB and better 100 GB or more. The size cannot be changed
   later.
2. Start from the stick again and open **Install on this Mac**.

The installer only uses a partition named LINUX, or one it made earlier. It never
changes the macOS partition or Apple's EFI partition. It needs no internet, and the
Linux partition is encrypted with your password.

The first sign-in opens a short setup window. Its first switch is the screen
reader, which reads the screen aloud; turn it off if you don't need it.

Afterwards you may set **Disallow booting from external media** again.

## 5. Everyday use

| To | Do this |
| :--- | :--- |
| Start Linux | Hold Option (⌥) at startup and pick **EFI Boot** |
| Start macOS | Hold Option (⌥) at startup and pick **Macintosh HD** |
| Install an app | Open **COSMIC Store** |
| Watch streaming video | Use **Firefox** (LibreWolf blocks it by default) |
| Add a printer | Open **Print Settings** |
| Scan a page | Open **Document Scanner** |
| Back up | Open **Backups**, pick a USB drive or a cloud account, turn on **Remember password**, then turn on automatic backups |
| Ask the offline assistant | Open **Assistant**; the first time it downloads a 2.7 GB model |
| Update the system | Nothing: it updates weekly while charging and tells you when to restart. To do it now: `sudo a1990-update` |
| Undo a bad update | Pick an older entry in the boot menu |
| Fix a Mac that won't wake from sleep | Pick the **radeon-off** entry in the boot menu |

`radeon-off` also turns off anything that needs the Radeon chip.

Updates come from this repository's `updates` branch, which GitHub moves forward
only after the desktop tests pass. A new Apple kernel is the exception: it takes
hours to compile, so it waits until you run `sudo a1990-update --with-kernel`.

## For development

| To | Run |
| :--- | :--- |
| Try the desktop in a VM (login `me`, password `test`) | `nix run ./config/nixos#vm` |
| Open every app, print, back up and restore, lock and sleep | `nix flake check ./config/nixos` |
| Install from an image in a VM | `nix run ./config/nixos#usb-test -- image.iso pictures/` |
| Test the app store or the assistant | `nix run ./config/nixos#store-test`, `#assistant-test` |
| Build an image without compiling the Apple kernel | `nix build ./config/nixos#usb-quick` |
