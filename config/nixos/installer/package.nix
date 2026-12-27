# The installer on the USB stick. `system` is the finished system it copies to
# the disk, so installing needs no internet.
{
  lib,
  writeShellApplication,
  makeDesktopItem,
  symlinkJoin,
  cryptsetup,
  dosfstools,
  e2fsprogs,
  gawk,
  jq,
  nixos-enter,
  nixos-install,
  util-linux,
  zenity,
  system,
  userGroups,
}:

let
  engine = writeShellApplication {
    name = "a1990-install";
    runtimeInputs = [
      cryptsetup
      dosfstools
      e2fsprogs
      gawk
      jq
      nixos-enter
      nixos-install
      util-linux
    ];
    runtimeEnv = {
      A1990_SYSTEM = system;
      A1990_USER_GROUPS = lib.concatStringsSep "," userGroups;
    };
    text = builtins.readFile ./install.sh;
  };

  window = writeShellApplication {
    name = "a1990-install-window";
    runtimeInputs = [ zenity ];
    text = builtins.readFile ./gui.sh;
  };

  launcher = makeDesktopItem {
    name = "a1990-install";
    desktopName = "Install on this Mac";
    comment = "Put Linux next to macOS";
    exec = lib.getExe window;
    icon = "system-software-install";
    categories = [ "System" ];
  };
in
symlinkJoin {
  name = "a1990-installer";
  paths = [
    engine
    window
    launcher
  ];
}
