# Fetches mail for the assistant once an account is connected in its window, and
# shows a short summary of what is new. Without new mail the model stays off.
{ pkgs, ... }:

let
  aid = pkgs.callPackage ./aid-package.nix { };
in
{
  environment.systemPackages = [
    pkgs.isync # mbsync
    pkgs.libsecret # secret-tool
    pkgs.libnotify # notify-send
  ];

  systemd.user.services.a1990-mail = {
    description = "Fetch mail for the assistant";
    unitConfig = {
      ConditionPathExists = "%h/.config/aid/mbsyncrc";
      ConditionUser = "!@system";
    };
    path = [ pkgs.isync pkgs.libsecret pkgs.libnotify ];
    serviceConfig = {
      Type = "oneshot";
      ExecStart = "${aid}/bin/aid mail sync";
      NoNewPrivileges = true;
      TimeoutStartSec = "15min";
    };
  };
  systemd.user.timers.a1990-mail = {
    description = "Fetch mail for the assistant regularly";
    wantedBy = [ "timers.target" ];
    timerConfig = {
      OnStartupSec = "3min";
      OnUnitInactiveSec = "20min";
      RandomizedDelaySec = "2min";
    };
  };
}
