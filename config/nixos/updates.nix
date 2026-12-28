# Weekly updates in the background. A new system is prepared next to the running
# one and takes over at the next restart; the boot menu keeps the older ones.
#
# Updates come from the `updates` branch, which GitHub only moves forward after
# the desktop tests pass (.github/workflows/update.yml).
{ lib, pkgs, ... }:

let
  source = "github:pradeep-mfrom/rust-os-1990/updates?dir=config/nixos#a1990";
  ready = "/run/a1990-update-ready";

  a1990-update = pkgs.writeShellApplication {
    name = "a1990-update";
    runtimeInputs = [ pkgs.nixos-rebuild-ng pkgs.gitMinimal pkgs.coreutils pkgs.gnugrep ];
    text = ''
      # Usage: sudo a1990-update [--with-kernel] [flake]
      with_kernel=false
      if [ "''${1-}" = --with-kernel ]; then with_kernel=true; shift; fi
      flake=''${1-${lib.escapeShellArg source}}

      # A new Apple kernel is not in any download cache; compiling it takes hours
      # and a lot of battery, so that only happens when you ask for it.
      # The plan is searched for the kernel itself, because other parts, such as the
      # initrd, carry its name too and are rebuilt with every update.
      config="''${flake%#*}#nixosConfigurations.''${flake#*#}.config"
      plan=$(nix build --refresh --dry-run "$config.system.build.toplevel" 2>&1) || { echo "$plan" >&2; exit 1; }
      kernel=$(nix eval --raw "$config.boot.kernelPackages.kernel.drvPath")
      if ! $with_kernel && grep -qF "$kernel" <<<"$plan"; then
        echo "This update has a new Apple kernel, which takes hours to compile."
        echo "Run it when the Mac is plugged in: sudo a1990-update --with-kernel"
        exit 0
      fi

      nixos-rebuild boot --flake "$flake"

      if [ "$(readlink -f /nix/var/nix/profiles/system)" = "$(readlink -f /run/booted-system)" ]; then
        echo "Already up to date."
      else
        touch ${ready}
        echo "The update is ready and starts at the next restart."
      fi
    '';
  };
in
{
  environment.systemPackages = [ a1990-update ];

  systemd.services.a1990-update = {
    description = "Prepare the weekly system update";
    wants = [ "network-online.target" ];
    after = [ "network-online.target" ];
    unitConfig.ConditionACPower = true;
    restartIfChanged = false;
    serviceConfig = {
      Type = "oneshot";
      ExecStart = lib.getExe a1990-update;
      CPUSchedulingPolicy = "idle";
      IOSchedulingClass = "idle";
    };
  };
  systemd.timers.a1990-update = {
    wantedBy = [ "timers.target" ];
    timerConfig = {
      OnCalendar = "weekly";
      Persistent = true; # catches up if the Mac was off
      RandomizedDelaySec = "1h";
    };
  };

  # Tells whoever is signed in.
  systemd.user.paths.a1990-update-notice = {
    wantedBy = [ "graphical-session.target" ];
    pathConfig.PathExists = ready;
  };
  systemd.user.services.a1990-update-notice = {
    description = "Say that an update is waiting for a restart";
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true; # once per session
      ExecStart = ''
        ${lib.getExe pkgs.libnotify} --icon=system-software-update "Update ready" \
          "Restart when it suits you. If something is wrong afterwards, pick an older entry in the boot menu."
      '';
    };
  };
}
