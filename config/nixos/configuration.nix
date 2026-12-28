# The everyday desktop. Shared by the real A1990 and the test VM, so nothing in
# here may depend on Apple hardware (that lives in a1990.nix).
{ config, lib, pkgs, ... }:

let
  # The apps pinned to the dock for a new user.
  dockFavorites = pkgs.writeTextDir "share/cosmic/com.system76.CosmicAppList/v1/favorites" ''
    [
        "firefox",
        "thunderbird",
        "com.system76.CosmicFiles",
        "org.gnome.Calendar",
        "com.system76.CosmicEdit",
        "com.system76.CosmicTerm",
        "org.a1990.Assistant",
        "com.system76.CosmicStore",
        "com.system76.CosmicSettings",
    ]
  '';

  # Two fingers move the page, as on macOS. COSMIC's own defaults already give
  # tap to click, two-finger right click and no trackpad while typing.
  trackpad = pkgs.writeTextDir "share/cosmic/com.system76.CosmicComp/v1/input_touchpad" ''
    (
        state: Enabled,
        click_method: Some(Clickfinger),
        disable_while_typing: Some(true),
        scroll_config: Some((
            method: Some(TwoFinger),
            natural_scroll: Some(true),
            scroll_button: None,
            scroll_factor: None,
        )),
        tap_config: Some((
            enabled: true,
            button_map: Some(LeftRightMiddle),
            drag: true,
            drag_lock: false,
        )),
    )
  '';
in
{
  imports = [
    ./ai-runtime.nix
    ./assistant.nix
    ./backup.nix
    ./documents.nix
    ./look/look.nix
    ./mail.nix
    ./office.nix
    ./web-reader.nix
  ];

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

  # ── Administration ─────────────────────────────────────────────────────────
  # The installer creates your account, so no name or password is stored here.
  security.sudo-rs.enable = true;

  # Sets the clock from the internet; the Rust stand-in for systemd-timesyncd.
  services.timesyncd.enable = false;
  services.ntpd-rs.enable = true;

  # Keeps passwords for apps, encrypted, and opens when you sign in.
  services.oo7.enable = true;
  services.gnome.gnome-keyring.enable = lib.mkForce false;
  security.pam.services = lib.genAttrs [ "greetd" "cosmic-greeter" ] (_: { oo7.enable = true; });

  # ── Sound, network, Bluetooth, printing, scanning ──────────────────────────
  services.pipewire = {
    enable = true;
    alsa.enable = true;
    alsa.support32Bit = true;
    pulse.enable = true;
  };
  networking.networkmanager.enable = true;
  hardware.bluetooth.enable = true;
  services.printing.enable = true;
  programs.system-config-printer.enable = true; # COSMIC has no printer settings yet
  services.ipp-usb.enable = true; # driverless USB printers and scanners
  hardware.sane = {
    enable = true;
    extraBackends = [ pkgs.sane-airscan ]; # driverless network scanners
  };
  services.avahi = {
    enable = true; # finds network printers and scanners
    nssmdns4 = true;
    openFirewall = true;
  };

  # ── Apps ───────────────────────────────────────────────────────────────────
  # Flatpak adds an app store (COSMIC Store) for everything not listed below.
  services.flatpak.enable = true;
  # D-Bus only watches folders that exist when you log in. Without these, the
  # first app you install does not open until you log out and back in.
  systemd.tmpfiles.rules = [
    "d /var/lib/flatpak/exports/share/dbus-1/services 0755 root root -"
  ];
  systemd.user.tmpfiles.rules = [
    "d %h/.local/share/flatpak/exports/share/dbus-1/services 0755 - - -"
  ];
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

  # Firefox is the default because LibreWolf blocks streaming video and breaks
  # some sites. LibreWolf stays for private browsing.
  programs.firefox = {
    enable = true;
    policies = {
      DisableTelemetry = true;
      DisableFirefoxStudies = true;
    };
  };
  xdg.mime.defaultApplications = {
    "text/html" = "firefox.desktop";
    "x-scheme-handler/http" = "firefox.desktop";
    "x-scheme-handler/https" = "firefox.desktop";
    "x-scheme-handler/mailto" = "thunderbird.desktop";
  };

  # Stores the calendars that GNOME Calendar shows.
  services.gnome.evolution-data-server.enable = true;

  # tests/desktop.nix opens each everyday app; add new ones there too.
  environment.systemPackages = with pkgs; [
    (lib.hiPrio dockFavorites)
    (lib.hiPrio trackpad)

    # Everyday apps
    librewolf
    thunderbird
    gnome-calendar
    gnome-calculator
    shotwell # photo library
    keepassxc # password manager, works offline
    simple-scan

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
