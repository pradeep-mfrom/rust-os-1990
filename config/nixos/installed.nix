# Linux on the internal disk, as the installer lays it out. Everything is found by
# name, so one ready-made system fits every A1990 and installs without internet.
{
  imports = [ ./updates.nix ];

  # Our own boot partition. The Mac's EFI partition belongs to macOS and is
  # never mounted or changed.
  fileSystems."/boot" = {
    device = "/dev/disk/by-partlabel/A1990-BOOT";
    fsType = "vfat";
    options = [ "umask=0077" ];
  };

  boot.loader.systemd-boot = {
    enable = true;
    configurationLimit = 10; # how many older systems the boot menu offers
  };
  # Leave the Mac's firmware settings alone; hold Option at startup to pick Linux.
  boot.loader.efi.canTouchEfiVariables = false;

  boot.initrd.luks.devices.a1990 = {
    device = "/dev/disk/by-partlabel/A1990-LINUX";
    allowDiscards = true; # lets the SSD reuse deleted space
  };
  fileSystems."/" = {
    device = "/dev/mapper/a1990";
    fsType = "ext4";
  };

  boot.initrd.availableKernelModules = [ "nvme" "xhci_pci" "usb_storage" "sd_mod" "usbhid" ];
}
