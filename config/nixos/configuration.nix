# Declarative A1990 Rust-First Local-Only AI OS configuration.
# Note: Drafted from spec.md; evaluate/build on x86_64-linux with Nix.
{ config, pkgs, ... }:

{
  # Boot & LUKS2 (fill in hardware-configuration.nix on target A1990)
  boot.loader.systemd-boot.enable = true;
  boot.loader.efi.canTouchEfiVariables = true;

  # Compressed RAM swap (stretches 16 GB RAM, reduces SSD wear)
  zramSwap = {
    enable = true;
    algorithm = "zstd";
    memoryPercent = 50;
  };

  # Dual GPU: Intel UHD 630 default; wake Radeon Pro 4 GB only via DRI_PRIME=1
  environment.sessionVariables = {
    DRI_PRIME = "0";
    NIXOS_OZONE_WL = "1";
  };

  # Thermals & T2 battery tuning
  services.thermald.enable = true;
  services.auto-cpufreq.enable = true;
  services.t2fanrd.enable = true;

  # Wayland Rust compositor (`niri`)
  programs.niri.enable = true;

  # Audio (PipeWire)
  services.pipewire = {
    enable = true;
    alsa.enable = true;
    pulse.enable = true;
  };

  # Networking & strict default-deny outbound firewall for `aid` system user
  networking.hostName = "a1990-rust-os";
  networking.networkmanager.enable = true;
  networking.nftables = {
    enable = true;
    rulesetFile = ../nftables/a1990-aid.nft;
  };

  # Dedicated unprivileged system user for AI inference (zero internet)
  users.users.aid = {
    isSystemUser = true;
    group = "aid";
    home = "/run/aid";
    createHome = false;
  };
  users.groups.aid = {};

  # Ephemeral RAM-only scratchpad for audio rings & transient AI context
  fileSystems."/run/aid/scratch" = {
    device = "tmpfs";
    fsType = "tmpfs";
    options = [ "mode=0700" "uid=aid" "gid=aid" "size=512M" "nodev" "nosuid" "noexec" ];
  };

  # Rust-first userspace, dev, privacy & backup tools
  environment.systemPackages = with pkgs; [
    uutils-coreutils-noprefix
    sudo-rs
    ripgrep
    fd
    bat
    starship
    helix
    librewolf
    podman # rootless fallback alongside kiri
    isync  # mbsync for deterministic Maildir sync
    rage   # pure-Rust age encryption
    restic # encrypted incremental backups
    easyeffects
    # Note: `kiri`, `moli`, `aid`, `rustguard`, and `llama.cpp` (Vulkan)
    # are installed as local binaries / post-install packages.
  ];

  # Do not bake heavy AI weights into the Nix store; fetch post-install to /models
  systemd.tmpfiles.rules = [
    "d /models 0755 root aid -"
    "d /run/aid 0750 aid aid -"
  ];

  # Zero telemetry / lean defaults
  system.stateVersion = "25.05";
}
