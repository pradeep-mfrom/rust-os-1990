# Wi-Fi and Bluetooth need firmware that only Apple may distribute, so it cannot
# be part of the USB image. This copies it from the macOS on the same Mac, which
# needs no internet. macOS is only ever read.
{ lib, pkgs, nixos-hardware, ... }:

let
  dir = "/var/lib/apple-firmware";

  apple-firmware = pkgs.writeShellApplication {
    name = "apple-firmware";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.gawk
      pkgs.gnutar
      pkgs.gzip
      pkgs.kmod
      pkgs.systemd
      pkgs.util-linux
      (pkgs.callPackage "${nixos-hardware}/apple/t2/pkgs/brcm-firmware/get-firmware.nix" { })
    ];
    text = ''
      if [ -d ${dir}/brcm ] && [ "''${1-}" != --again ]; then
        echo "Apple firmware is already in place."
        exit 0
      fi

      work=$(mktemp -d)
      cleanup() {
        if mountpoint -q "$work/mnt"; then umount "$work/mnt"; fi
        rm -rf "$work"
      }
      trap cleanup EXIT
      mkdir "$work/mnt" "$work/raw"

      # At startup the internal disk may still be on its way.
      udevadm settle --timeout 30 || true

      # macOS keeps the files on its system volume, one of several in the container.
      from_macos() {
        local part vol
        modprobe apfs || return 1
        for part in $(lsblk --noheadings --raw --output PATH,PARTTYPE | awk '$2 == "7c3457ef-0000-11aa-aa11-00306543ecac" { print $1 }'); do
          for vol in 0 1 2 3 4 5; do
            mount -t apfs -o "ro,vol=$vol" "$part" "$work/mnt" 2>/dev/null || continue
            if [ -d "$work/mnt/usr/share/firmware/wifi" ]; then
              cp -r "$work/mnt/usr/share/firmware/." "$work/raw/"
              umount "$work/mnt"
              echo "Found the firmware in macOS on $part."
              return 0
            fi
            umount "$work/mnt"
          done
        done
        return 1
      }

      # Left there by "firmware.sh" from the t2linux wiki, when run in macOS.
      from_efi() {
        local part
        for part in $(lsblk --noheadings --raw --output PATH,PARTTYPE | awk '$2 == "c12a7328-f81f-11d2-ba4b-00a0c93ec93b" { print $1 }'); do
          mount -t vfat -o ro "$part" "$work/mnt" 2>/dev/null || continue
          if [ -f "$work/mnt/firmware-raw.tar.gz" ]; then
            tar --warning=no-unknown-keyword -xzC "$work/raw" -f "$work/mnt/firmware-raw.tar.gz"
            umount "$work/mnt"
            echo "Found the firmware on the EFI partition $part."
            return 0
          fi
          umount "$work/mnt"
        done
        return 1
      }

      if ! from_macos && ! from_efi; then
        echo "No Apple firmware found: Wi-Fi and Bluetooth will not work yet." >&2
        exit 3
      fi

      # Linux expects other file names than macOS uses.
      # get-wifi removes every letter of the folder's path from the start of the
      # names in it, so a random path with a "C" would break "C-4364__s-B2".
      (cd "$work/raw" && get-wifi wifi/ "$work/wifi")
      rm -rf ${dir}/brcm.new
      mkdir -p ${dir}/brcm.new
      cp -r "$work/wifi/brcm/." ${dir}/brcm.new/
      # Trouble with the Bluetooth files must not cost you Wi-Fi.
      if get-bluetooth "$work/raw/bluetooth" "$work/bluetooth"; then
        cp -r "$work/bluetooth/brcm/." ${dir}/brcm.new/
      else
        echo "No Bluetooth firmware found." >&2
      fi
      rm -rf ${dir}/brcm
      mv ${dir}/brcm.new ${dir}/brcm

      for module in brcmfmac_wcc brcmfmac hci_bcm4377; do
        modprobe -r "$module" 2>/dev/null || true
      done
      modprobe brcmfmac || true
      modprobe hci_bcm4377 || true
      echo "Apple firmware is in place."
    '';
  };
in
{
  environment.systemPackages = [ apple-firmware ];

  # The kernel also looks here, after the firmware that ships with NixOS.
  systemd.tmpfiles.rules = [
    "d ${dir} 0755 root root -"
    "d /lib 0755 root root -"
    "L+ /lib/firmware - - - - ${dir}"
  ];

  systemd.services.apple-firmware = {
    description = "Copy Wi-Fi and Bluetooth firmware from macOS";
    wantedBy = [ "multi-user.target" ];
    after = [ "systemd-tmpfiles-setup.service" ];
    unitConfig.ConditionPathExists = "!${dir}/brcm";
    serviceConfig = {
      Type = "oneshot";
      ExecStart = lib.getExe apple-firmware;
      # Without macOS there is nothing to copy; that is not a broken system.
      SuccessExitStatus = 3;
    };
  };
}
