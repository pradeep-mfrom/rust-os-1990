# Everything specific to the MacBook Pro A1990 (MacBookPro15,1, Apple T2),
# whether it runs from the USB stick or from the disk.
{ pkgs, ... }:

{
  imports = [ ./apple-firmware.nix ];

  environment.systemPackages = [ (pkgs.callPackage ./hardware/check.nix { }) ];

  hardware.enableRedistributableFirmware = true;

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

  # The Touch Bar shows brightness, volume and playback; hold Fn for F1 to F12.
  hardware.apple.touchBar = {
    enable = true;
    settings.MediaLayerDefault = true;
  };
  services.thermald.enable = true;

  # Close the lid to sleep.
  services.logind.settings.Login.HandleLidSwitch = "suspend";
}
