# "Painted Edge", the look of the desktop: plain sheets of warm grey paper, and
# the one you are using shows its blue edge. These are only the defaults of a new
# account; everything can still be changed in Settings.
{ config, lib, pkgs, ... }:

let
  font = family: ''(family: "${family}", weight: Normal, stretch: Normal, style: Normal)'';
  sans = "Hanken Grotesk";
  mono = "CommitMono";
  some = color: ''Some("${color}FF")'';

  shared = {
    active_hint = "3";
    corner_radii = ''
      (
          radius_0: (0.0, 0.0, 0.0, 0.0),
          radius_xs: (2.0, 2.0, 2.0, 2.0),
          radius_s: (6.0, 6.0, 6.0, 6.0),
          radius_m: (8.0, 8.0, 8.0, 8.0),
          radius_l: (8.0, 8.0, 8.0, 8.0),
          radius_xl: (8.0, 8.0, 8.0, 8.0),
      )'';
    font = font sans;
    mono_font = font mono;
    # Paper is not see-through, and there is no blur for the graphics chip to draw.
    frosted_applets = "false";
    frosted_panel = "false";
    frosted_system_interface = "false";
    frosted_windows = "false";
  };

  themes = {
    Dark = shared // {
      accent = some "#A9BCF3";
      window_hint = some "#8BA5F2";
      bg_color = some "#242221";
      primary_container_bg = some "#2E2C2A";
      secondary_container_bg = some "#3B3936";
      neutral_tint = some "#857E78";
      text_tint = some "#ECE8E1";
      success = some "#9CC79A";
      warning = some "#E3BE6E";
      destructive = some "#F0A093";
      icon_theme = ''"Painted-Edge-Dark"'';
    };
    Light = shared // {
      accent = some "#2C4A9E";
      window_hint = some "#2C4A9E";
      bg_color = some "#F3F1ED";
      primary_container_bg = some "#E8E5DF";
      secondary_container_bg = some "#DDD9D2";
      neutral_tint = some "#8A8174";
      text_tint = some "#25221E";
      success = some "#2F6B3A";
      warning = some "#7A5600";
      destructive = some "#A3302A";
      icon_theme = ''"Painted-Edge"'';
    };
  };

  # COSMIC works out dozens of shades from a theme. Its own importer does that
  # here, once, so that the look is there from the very first login screen.
  theme = pkgs.runCommand "painted-edge-theme" { nativeBuildInputs = [ pkgs.cosmic-settings ]; } ''
    export HOME=$PWD XDG_CONFIG_HOME=$PWD/config XDG_RUNTIME_DIR=$PWD
    export XDG_DATA_DIRS=${pkgs.cosmic-settings}/share
    ${lib.concatStrings (lib.mapAttrsToList (mode: values: ''
      {
        echo "("
        for file in ${pkgs.cosmic-settings}/share/cosmic/com.system76.CosmicTheme.${mode}.Builder/v2/*; do
          key=$(basename "$file")
          if [ -f ${overrides mode values}/"$key" ]; then file=${overrides mode values}/$key; fi
          echo "$key: $(cat "$file"),"
        done
        echo ")"
      } > ${mode}.ron
      cosmic-settings appearance import "$PWD/${mode}.ron"
    '') themes)}
    mkdir -p $out/share/cosmic
    cp -r config/cosmic/com.system76.CosmicTheme.{Dark,Light}{,.Builder} $out/share/cosmic/
    grep -q '#A9BCF3' $out/share/cosmic/com.system76.CosmicTheme.Dark/v2/accent
    grep -q '#2C4A9E' $out/share/cosmic/com.system76.CosmicTheme.Light/v2/accent
  '';
  overrides = mode: values: pkgs.runCommand "painted-edge-${mode}" { } (
    "mkdir $out\n" + lib.concatStrings (lib.mapAttrsToList (key: value: ''
      cp ${pkgs.writeText key value} $out/${key}
    '') values)
  );

  wallpaper = pkgs.runCommand "painted-edge-wallpaper" { nativeBuildInputs = [ pkgs.resvg ]; } ''
    mkdir -p $out/share/backgrounds/painted-edge
    resvg ${./wallpaper-dark.svg} $out/share/backgrounds/painted-edge/dark.png
    resvg ${./wallpaper-light.svg} $out/share/backgrounds/painted-edge/light.png
  '';
  background = mode: ''
    (
        output: "all",
        source: Path("${wallpaper}/share/backgrounds/painted-edge/${mode}.png"),
        filter_by_theme: false,
        rotation_frequency: 3600,
        transition_duration: 500,
        filter_method: Lanczos,
        scaling_mode: Zoom,
        sampling_method: Alphanumeric,
    )
  '';

  # Papirus, plus the names that COSMIC's own apps ask for, and COSMIC's own small
  # symbols: Papirus draws some of those differently, such as the eye that shows a
  # password.
  papirus = pkgs.papirus-icon-theme.override { color = "palebrown"; };
  icons = pkgs.runCommand "painted-edge-icons" { } ''
    make() {
      local dir=$out/share/icons/$1
      mkdir -p $dir/scalable/apps $dir/scalable/symbols
      find ${pkgs.cosmic-icons}/share/icons/Cosmic -name '*-symbolic.svg' \
        -exec ln -sft $dir/scalable/symbols {} +
      cat > $dir/index.theme <<END
    [Icon Theme]
    Name=$1
    Comment=Papirus with paper folders
    Inherits=$2,Cosmic,hicolor
    Directories=scalable/apps,scalable/symbols

    [scalable/apps]
    Context=Applications
    Size=64
    MinSize=16
    MaxSize=512
    Type=Scalable

    [scalable/symbols]
    Context=Actions
    Size=16
    MinSize=8
    MaxSize=512
    Type=Scalable
    END
      link() { ln -s "$(readlink -e ${papirus}/share/icons/Papirus/64x64/apps/$2.svg)" $dir/scalable/apps/$1.svg; }
      link com.system76.CosmicFiles system-file-manager
      link com.system76.CosmicEdit accessories-text-editor
      link com.system76.CosmicTerm utilities-terminal
      link com.system76.CosmicStore software-store
      link com.system76.CosmicSettings preferences-system
      cp ${./assistant.svg} $dir/scalable/apps/org.a1990.Assistant.svg
    }
    make Painted-Edge Papirus
    make Painted-Edge-Dark Papirus-Dark
  '';

  # One bar at the bottom: programs in the middle, as in the macOS Dock, and the
  # clock in the corner, as on Windows. Without a top bar the work gets its height.
  panel = {
    entries = ''["Panel"]'';
    settings = {
      name = ''"Panel"'';
      anchor = "Bottom";
      anchor_gap = "true";
      margin = "4";
      expand_to_edges = "true";
      size = "M";
      size_wings = "Some(S)";
      size_center = "Some(M)";
      plugins_wings = ''
        Some(([
            "com.system76.CosmicPanelAppButton",
            "com.system76.CosmicPanelWorkspacesButton",
        ], [
            "com.system76.CosmicAppletMinimize",
            "com.system76.CosmicAppletInputSources",
            "com.system76.CosmicAppletA11y",
            "com.system76.CosmicAppletStatusArea",
            "com.system76.CosmicAppletTiling",
            "com.system76.CosmicAppletAudio",
            "com.system76.CosmicAppletBluetooth",
            "com.system76.CosmicAppletNetwork",
            "com.system76.CosmicAppletBattery",
            "com.system76.CosmicAppletNotifications",
            "com.system76.CosmicAppletPower",
            "com.system76.CosmicAppletTime",
        ]))'';
      plugins_center = ''Some(["com.system76.CosmicAppList"])'';
    };
  };

  setting = name: value: pkgs.writeTextDir "share/cosmic/com.system76.${name}" value;
  defaults = [
    theme
    (setting "CosmicBackground/v1/all" (background "dark"))
    (setting "CosmicBackground.Dark/v1/all" (background "dark"))
    (setting "CosmicBackground.Light/v1/all" (background "light"))
    (setting "CosmicPanel/v1/entries" panel.entries)
    # Words instead of symbols for the two buttons on the left.
    (setting "CosmicPanelButton/v1/configs" ''{"Panel": (force_presentation: Some(Text))}'')
    # Calendar, Backups and other GNOME apps take on the same colours.
    (setting "CosmicTk/v1/apply_theme_global" "true")
  ] ++ lib.mapAttrsToList (key: setting "CosmicPanel.Panel/v1/${key}") panel.settings;
in
{
  fonts.packages = [ pkgs.hanken-grotesk pkgs.commit-mono ];
  # For web pages and programs that only ask for "a plain font".
  fonts.fontconfig.defaultFonts = {
    sansSerif = [ "Noto Sans" ];
    serif = [ "Noto Serif" ];
    monospace = [ mono ];
  };

  environment.systemPackages = map lib.hiPrio defaults ++ [ icons papirus wallpaper pkgs.adw-gtk3 ];

  # The sign-in screen shows each person's own look. Its helper is a system service
  # and would not find the defaults above by itself.
  systemd.services.cosmic-greeter-daemon.environment.XDG_DATA_DIRS = "/run/current-system/sw/share";

  # It takes the wallpaper from what the desktop last showed, so a new account
  # needs a first entry. The desktop replaces it at every sign-in.
  environment.pathsToLink = [ "/share/backgrounds" ];
  systemd.tmpfiles.settings.first-wallpaper = lib.mkMerge (
    lib.mapAttrsToList (
      _: user:
      let
        own = { user = user.name; group = user.group; };
        state = "${user.home}/.local/state";
        shown = screen: ''("${screen}", Path("/run/current-system/sw/share/backgrounds/painted-edge/dark.png"))'';
      in
      lib.genAttrs [
        "${user.home}/.local"
        state
        "${state}/cosmic"
        "${state}/cosmic/com.system76.CosmicBackground"
        "${state}/cosmic/com.system76.CosmicBackground/v1"
      ] (_: { d = own // { mode = "0755"; }; })
      // {
        "${state}/cosmic/com.system76.CosmicBackground/v1/wallpapers".f = own // {
          mode = "0644";
          # The MacBook's own screen, and the one of a virtual machine.
          argument = "[${shown "eDP-1"}, ${shown "Virtual-1"}]";
        };
      }
    ) (lib.filterAttrs (_: user: user.isNormalUser) config.users.users)
  );

  # COSMIC passes its colours, fonts and dark mode on to GNOME programs with the
  # "gsettings" command, which has to know the names of those settings.
  environment.sessionVariables.XDG_DATA_DIRS = [
    "${pkgs.gsettings-desktop-schemas}/share/gsettings-schemas/${pkgs.gsettings-desktop-schemas.name}"
  ];

  programs.dconf = {
    enable = true;
    profiles.user.databases = [
      {
        settings."org/gnome/desktop/interface" = {
          font-name = "${sans} 11";
          monospace-font-name = "${mono} 11";
          icon-theme = "Painted-Edge-Dark";
        };
      }
    ];
  };
}
