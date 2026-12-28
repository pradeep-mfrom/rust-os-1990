# Reads web pages for the assistant with moli, a headless browser written in Rust.
# Every page gets a fresh user and an empty profile that vanish afterwards. It
# shares nothing with Firefox and cannot reach this computer or the home network.
{ lib, pkgs, ... }:

let
  moli = pkgs.callPackage ./moli-package.nix { };

  read = pkgs.writeShellApplication {
    name = "read-web-page";
    runtimeInputs = [ moli ];
    text = ''
      IFS= read -r url
      exec moli fetch --dump markdown --wait "done" --timeout-ms 45000 \
        --block-private-networks --block-host-file-access -- "$url"
    '';
  };
in
{
  systemd.sockets.a1990-web = {
    description = "Web pages for the assistant";
    wantedBy = [ "sockets.target" ];
    socketConfig = {
      ListenStream = "/run/a1990-web.sock";
      SocketGroup = "wheel";
      SocketMode = "0660";
      Accept = true;
      MaxConnections = 2;
    };
  };

  systemd.services."a1990-web@" = {
    description = "Read a web page for the assistant";
    environment.HOME = "/tmp";
    serviceConfig = {
      ExecStart = lib.getExe read;
      StandardInput = "socket";
      StandardOutput = "socket";
      StandardError = "journal";
      WorkingDirectory = "/tmp";

      DynamicUser = true;
      PrivateTmp = true;
      PrivateDevices = true;
      ProtectSystem = "strict";
      ProtectHome = true;
      ProtectProc = "invisible";
      ProtectKernelTunables = true;
      ProtectKernelModules = true;
      ProtectControlGroups = true;
      RestrictNamespaces = true;
      CapabilityBoundingSet = "";
      # The page's scripts run in V8, which protects its memory with @pkey.
      SystemCallFilter = [ "@system-service" "@pkey" "~@privileged" ];
      SystemCallErrorNumber = "EPERM"; # refuse, but do not kill
      InaccessiblePaths = [ "/models" "-/run/aid" "-/run/a1990-model.sock" "-/run/dbus" ];

      # Names are looked up through nscd, so the page never talks to the router.
      RestrictAddressFamilies = [ "AF_UNIX" "AF_INET" "AF_INET6" ];
      IPAddressDeny = [
        "localhost"
        "link-local"
        "multicast"
        "0.0.0.0/8"
        "10.0.0.0/8"
        "100.64.0.0/10"
        "172.16.0.0/12"
        "192.168.0.0/16"
        "fc00::/7"
      ];

      MemoryMax = "1G";
      TasksMax = 128;
      RuntimeMaxSec = 75;
    };
  };
}
