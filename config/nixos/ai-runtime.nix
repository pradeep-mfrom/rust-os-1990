# The locked-down home for local AI: an `aid` user that cannot reach the network,
# a RAM-only scratch folder, and the `aid` command. Model servers are not wired
# in yet, so nothing here runs in the background.
{ pkgs, ... }:

let
  # Fixed so the firewall and tmpfs can refer to it before users exist.
  aidId = 390;
in
{
  users.users.aid = {
    isSystemUser = true;
    uid = aidId;
    group = "aid";
    home = "/run/aid";
    createHome = false;
  };
  users.groups.aid.gid = aidId;

  # NixOS's own firewall handles incoming traffic; this table only stops the
  # `aid` user from sending anything beyond this machine.
  networking.nftables = {
    enable = true;
    tables.a1990_aid = {
      family = "inet";
      content = ''
        chain output {
          type filter hook output priority 0; policy accept;
          oifname "lo" accept
          meta skuid ${toString aidId} counter drop
        }
      '';
    };
  };

  systemd.mounts = [
    {
      description = "RAM-only scratch space for the AI runtime";
      what = "tmpfs";
      where = "/run/aid/scratch";
      type = "tmpfs";
      options = "mode=0700,uid=${toString aidId},gid=${toString aidId},size=512M,nodev,nosuid,noexec";
      wantedBy = [ "multi-user.target" ];
    }
  ];

  # Weights are downloaded after install; they never go in the Nix store.
  systemd.tmpfiles.rules = [
    "d /models 0755 root aid -"
    "d /run/aid 0750 aid aid -"
  ];

  environment.systemPackages = [ (pkgs.callPackage ./aid-package.nix { }) ];
}
