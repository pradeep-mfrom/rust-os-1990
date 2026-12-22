# A1990 Safe Lab USB Boot Guide

This boots **A1990 Rust-First Local-Only AI OS (`--mode lab`)** entirely in RAM (~39 MB total).
It **excludes `nvme`, `ahci`, `vmd`, `sdhci`, and `mmc_block`**, so it **cannot read or modify your internal macOS disk**.

## What You Need
* A spare USB stick (1 GB+ is plenty) + USB-C adapter
* (Recommended safety backup) A wired USB keyboard just in case built-in keyboard needs a manual module load on first boot

## Step 1 — Format the USB Stick (On Your Mac)
1. Back up anything important on the MacBook Pro A1990 first.
2. Open **Disk Utility** → **View** → **Show All Devices**.
3. Select your **USB stick** (double-check the name and size — this erases it!).
4. Click **Erase**:
   * **Format:** `MS-DOS (FAT)`
   * **Scheme:** `GUID Partition Map`
5. Copy **the two folders inside** `dist/usb/` to the top level of the USB stick:
   * `EFI/`
   * `a1990/`

## Step 2 — Allow External Boot on the A1990 (T2 Security)
1. Restart the A1990 holding **Command (⌘) + R**.
2. Open **Utilities** → **Startup Security Utility**.
3. Select:
   * **No Security** (temporarily required for unsigned Linux kernel)
   * **Allow booting from external or removable media**
4. *Note:* This lowers startup protection. Switch both settings back when you finish testing.

## Step 3 — Boot From the USB Stick
1. Restart holding **Option (⌥)**.
2. Pick the orange **EFI Boot** icon.
3. Choose **A1990 Rust OS — Lab Boot (RAM only, NO internal disk)**.

## Step 4 — What to Check on First Boot
On boot, `/init` automatically runs and prints:
1. `Kernel: 7.3.4-2-t2-noble (x86_64)`
2. `aid status` (all invariants `ok=true`)
3. `aid guard` (masks email/SSN, blocks API key, emits JSONL audit lines)
4. `aid models list /etc/models.toml`
5. **`SANDBOX_SELFTEST=PASS`** (5 namespaces, `NO_NEW_PRIVS`, `Landlock` RO `/models`, RW `/run/aid/scratch`, network blocked)
6. `/run/aid/scratch` mounted as `tmpfs`

At the interactive shell, try:
```sh
uname -r
ls /usr/lib/modules | wc -l
free -h
```

## Returning to macOS
Type `poweroff -f` (or hold the power button until off), unplug the USB stick, and start normally.
