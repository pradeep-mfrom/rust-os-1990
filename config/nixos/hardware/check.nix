{ lib, writeShellApplication, makeDesktopItem, symlinkJoin, alsa-utils, gawk, pciutils, util-linux, v4l-utils, zenity }:

let
  check = writeShellApplication {
    name = "a1990-check";
    bashOptions = [ "nounset" ]; # one failed check must not stop the others
    runtimeInputs = [ alsa-utils gawk pciutils util-linux v4l-utils zenity ];
    text = builtins.readFile ./check.sh;
  };
in
symlinkJoin {
  name = "a1990-check";
  paths = [
    check
    (makeDesktopItem {
      name = "a1990-check";
      desktopName = "Hardware check";
      comment = "See which parts of this Mac work";
      exec = "${lib.getExe check} --window";
      icon = "utilities-system-monitor";
      categories = [ "System" ];
    })
  ];
}
