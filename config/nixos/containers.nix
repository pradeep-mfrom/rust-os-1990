# Containers for development: kiri with the ordinary `docker` commands, Compose
# and buildx, and Podman for containers that must not run as administrator.
{ pkgs, ... }:

{
  services.kiri = {
    enable = true;
    package = pkgs.kiri;
    # Whoever may administer the Mac may use containers without a password.
    socketGroup = "wheel";
  };
  systemd.services.kiri.environment.KIRI_NO_UPDATE_CHECK = "1"; # Nix updates it

  virtualisation.podman.enable = true;

  # `docker build` fetches and hands over its layers through this port of kiri's,
  # which only containers can reach.
  networking.firewall.interfaces.kiri0.allowedTCPPorts = [ 47391 ];

  # A published port answers on this Mac only. Container traffic is forwarded, so
  # it would otherwise go around the firewall and be open to the whole Wi-Fi.
  networking.nftables = {
    enable = true;
    tables.containers-stay-home = {
      family = "inet";
      content = ''
        chain forward {
          type filter hook forward priority filter - 5; policy accept;
          iifname != { "lo", "kiri*", "podman*" } ct direction original ct status dnat drop
        }
      '';
    };
  };
}
