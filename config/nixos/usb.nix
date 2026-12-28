# The USB stick: the whole desktop running from the stick, plus the installer.
# Nothing on the Mac's disk changes unless you run the installer.
{ lib, modulesPath, pkgs, installedSystem, ... }:

let
  installer = pkgs.callPackage ./installer/package.nix {
    system = installedSystem;
    userGroups = import ./user-groups.nix;
  };
in
{
  imports = [ (modulesPath + "/installer/cd-dvd/iso-image.nix") ];

  isoImage = {
    volumeID = "A1990-LINUX";
    makeEfiBootable = true;
    makeUsbBootable = true;
    makeBiosBootable = false; # the Mac only starts EFI systems
    storeContents = [ installedSystem ];
    squashfsCompression = "zstd -Xcompression-level 9"; # the default takes 20 minutes
    appendToMenuLabel = " (USB)";
  };
  image.baseName = lib.mkForce "a1990-linux";

  # USB sticks and the Mac's own ports, before the system itself is readable.
  boot.initrd.availableKernelModules = [ "xhci_pci" "usb_storage" "sd_mod" "nvme" "usbhid" ];

  # The stick signs in by itself. The password is only for the lock screen.
  users.users.live = {
    isNormalUser = true;
    initialPassword = "live";
    extraGroups = import ./user-groups.nix;
  };
  services.displayManager.autoLogin = {
    enable = true;
    user = "live";
  };
  security.sudo-rs.wheelNeedsPassword = false;

  environment.systemPackages = [ installer ];
  systemd.tmpfiles.rules = [
    "d /home/live/Desktop 0755 live users -"
    "L+ /home/live/Desktop/a1990-install.desktop - live users - ${installer}/share/applications/a1990-install.desktop"
    "L+ /home/live/Desktop/a1990-check.desktop - live users - /run/current-system/sw/share/applications/a1990-check.desktop"
  ];

  # Everything lives in memory here, so there is nothing to clean up or keep.
  nix.gc.automatic = lib.mkForce false;
}
