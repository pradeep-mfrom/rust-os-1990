# The everyday desktop. Shared by the real A1990 and the test VM, so nothing in
# here may depend on Apple hardware (that lives in a1990.nix).
{ config, lib, pkgs, ... }:

let
  # Your login name. Change it here before installing.
  username = "me";

  # COSMIC pins Firefox to the dock by default; pin the apps installed here.
  dockFavorites = pkgs.writeTextDir "share/cosmic/com.system76.CosmicAppList/v1/favorites" ''
    [
        "librewolf",
        "thunderbird",
        "com.system76.CosmicFiles",
        "com.system76.CosmicEdit",
        "com.system76.CosmicTerm",
        "com.system76.CosmicStore",
        "com.system76.CosmicSettings",
    ]
  '';
in
{
  imports = [ ./ai-runtime.nix ];

  networking.hostName = "a1990-rust-os";

  # ── Desktop ────────────────────────────────────────────────────────────────
  # COSMIC is a complete desktop written in Rust: panel, dock, launcher, file
  # manager, settings, notifications, lock screen. niri stays available from the
  # session menu on the login screen for keyboard-driven work.
  services.desktopManager.cosmic.enable = true;
  services.displayManager.cosmic-greeter.enable = true;
  services.displayManager.defaultSession = "cosmic";
  programs.niri.enable = true;

  environment.sessionVariables.NIXOS_OZONE_WL = "1";

  fonts.packages = with pkgs; [
    noto-fonts-cjk-sans
    noto-fonts-color-emoji
    nerd-fonts.jetbrains-mono
  ];

  # ── User ───────────────────────────────────────────────────────────────────
  # No password is stored in this repository; INSTALL.md sets it with `passwd`.
  users.users.${username} = {
    isNormalUser = true;
    extraGroups = [ "wheel" "networkmanager" "video" "audio" ];
  };
  security.sudo-rs.enable = true;

  # ── Sound, network, Bluetooth, printing ────────────────────────────────────
  services.pipewire = {
    enable = true;
    alsa.enable = true;
    alsa.support32Bit = true;
    pulse.enable = true;
  };
  networking.networkmanager.enable = true;
  hardware.bluetooth.enable = true;
  services.printing.enable = true;
  services.avahi = {
    enable = true; # finds network printers
    nssmdns4 = true;
    openFirewall = true;
  };

  # ── Apps ───────────────────────────────────────────────────────────────────
  # Flatpak adds an app store (COSMIC Store) for everything not listed below.
  services.flatpak.enable = true;
  systemd.services.flathub = {
    description = "Add the Flathub app source";
    wantedBy = [ "multi-user.target" ];
    wants = [ "network-online.target" ];
    after = [ "network-online.target" ];
    path = [ config.services.flatpak.package ];
    script = ''
      flatpak remote-add --system --if-not-exists flathub \
        https://dl.flathub.org/repo/flathub.flatpakrepo
    '';
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      Restart = "on-failure";
      RestartSec = "1min";
    };
  };

  environment.systemPackages = with pkgs; [
    (lib.hiPrio dockFavorites)

    # Everyday apps
    librewolf
    thunderbird
    libreoffice

    # Rust-first command line
    uutils-coreutils-noprefix
    ripgrep
    fd
    bat
    starship
    helix
    git

    # What the niri session needs: terminal, launcher, bar, lock, notifications
    alacritty
    fuzzel
    waybar
    swaylock
    mako

    # Privacy and backup
    isync
    rage
    restic
  ];

  virtualisation.podman.enable = true;

  # ── Power and memory ───────────────────────────────────────────────────────
  # The battery menu in COSMIC switches these profiles.
  services.power-profiles-daemon.enable = true;
  zramSwap = {
    enable = true;
    algorithm = "zstd";
    memoryPercent = 50;
  };

  # ── Region ─────────────────────────────────────────────────────────────────
  # time.timeZone stays unset so it can be changed in COSMIC Settings.
  i18n.defaultLocale = "en_US.UTF-8";

  # ── Nix housekeeping ───────────────────────────────────────────────────────
  nix.settings.experimental-features = [ "nix-command" "flakes" ];
  nix.settings.auto-optimise-store = true;
  nix.gc = {
    automatic = true;
    dates = "weekly";
    options = "--delete-older-than 30d";
  };

  system.stateVersion = "26.11";
}
