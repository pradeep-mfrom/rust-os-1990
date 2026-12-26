# Test VM: the same desktop with a known password and a throwaway disk.
#   nix run ./config/nixos#vm
{ modulesPath, ... }:

{
  imports = [ (modulesPath + "/virtualisation/qemu-vm.nix") ];

  # Only ever used inside the VM.
  users.users.me.initialPassword = "test";

  virtualisation = {
    memorySize = 4096;
    cores = 4;
    diskSize = 8192;
    resolution = { x = 1440; y = 900; };
    qemu.options = [ "-vga none" "-device virtio-vga,xres=1440,yres=900" ];
  };
}
