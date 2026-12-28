# Runs tests/usb.py with everything it needs:
#   nix run ./config/nixos#usb-test -- <image.iso> <folder for screenshots>
{ writeShellApplication, python3, qemu_kvm, OVMF, apfsprogs, dosfstools, imagemagick, mtools, util-linux }:

writeShellApplication {
  name = "usb-test";
  runtimeInputs = [ python3 qemu_kvm apfsprogs dosfstools imagemagick mtools util-linux ];
  runtimeEnv = {
    OVMF_CODE = OVMF.firmware;
    OVMF_VARS = OVMF.variables;
  };
  text = ''
    exec python3 ${./usb.py} "$@"
  '';
}
