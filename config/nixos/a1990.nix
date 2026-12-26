# Everything specific to the MacBook Pro A1990 (MacBookPro15,1, Apple T2).
{ lib, pkgs, ... }:

{
  # Written on the Mac by `nixos-generate-config`; it holds your disk layout.
  imports = lib.optional (builtins.pathExists ./hardware-configuration.nix)
    ./hardware-configuration.nix;

  boot.loader.systemd-boot = {
    enable = true;
    configurationLimit = 3; # the Mac's EFI partition is only about 300 MB
  };
  # Leave the Mac's firmware settings alone; hold Option at startup to pick Linux.
  boot.loader.efi.canTouchEfiVariables = false;

  # Wi-Fi and Bluetooth firmware, fetched from Apple while installing.
  hardware.apple-t2.firmware.enable = true;
  hardware.enableRedistributableFirmware = true;
  nixpkgs.config.allowUnfreePredicate = pkg: lib.hasPrefix "brcm-firmware" (lib.getName pkg);

  # Run the screen from the Intel GPU. The Radeon starts as primary otherwise
  # and draws roughly 12 W even when nothing uses it.
  hardware.apple-t2.enableIGPU = true;
  hardware.graphics = {
    enable = true;
    extraPackages = [ pkgs.intel-media-driver ]; # hardware video decoding
  };

  # Fallback boot entry: if the Mac does not wake from sleep, choose this one.
  # It turns the Radeon driver off, which one MacBookPro15,1 owner reported as
  # the cure (t2linux/T2-Ubuntu issue 195). The normal entry relies on the
  # kernel's own fix for the same fault.
  specialisation.radeon-off.configuration = {
    system.nixos.tags = [ "radeon-off" ];
    # As a kernel parameter, both entries share one initrd on the small EFI partition.
    boot.kernelParams = [ "modprobe.blacklist=amdgpu,amdxcp" ];
  };

  hardware.apple.touchBar.enable = true;
  services.thermald.enable = true;

  # Close the lid to sleep.
  services.logind.settings.Login.HandleLidSwitch = "suspend";
}
