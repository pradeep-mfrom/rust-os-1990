# "Orangery", the look of the desktop: a glasshouse of orange trees, where every
# window is a pane of frosted glass, lit by daylight or by one warm lamp. These are
# only the defaults of a new account; everything can still be changed in Settings.
{ config, lib, pkgs, ... }:

let
  font = family: ''(family: "${family}", weight: Normal, stretch: Normal, style: Normal)'';
  sans = "Red Hat Text";
  mono = "Red Hat Mono";
  some = color: ''Some("${color}FF")'';

  shared = {
    active_hint = "2";
    # Windows are drawn 4 rounder than radius_s: 24 outside, 20 for what is in them.
    corner_radii = ''
      (
          radius_0: (0.0, 0.0, 0.0, 0.0),
          radius_xs: (8.0, 8.0, 8.0, 8.0),
          radius_s: (20.0, 20.0, 20.0, 20.0),
          radius_m: (24.0, 24.0, 24.0, 24.0),
          radius_l: (32.0, 32.0, 32.0, 32.0),
          radius_xl: (160.0, 160.0, 160.0, 160.0),
      )'';
    # One scale for every distance: 4, 8, 16, 24, 32, and doubles of those.
    spacing = ''
      (
          space_none: 0,
          space_xxxs: 4,
          space_xxs: 8,
          space_xs: 16,
          space_s: 16,
          space_m: 24,
          space_l: 32,
          space_xl: 48,
          space_xxl: 64,
          space_xxxl: 128,
      )'';
    gaps = "(8, 8)";
    font = font sans;
    mono_font = font mono;
    frosted = "High";
    # How solid the glass is at each strength of blur, in COSMIC's steps but clearer
    # throughout: 55 % at ours, where COSMIC has 72 %.
    alpha_map = ''
      (
          extremely_low: 0.735,
          extremely_low_2: 0.712,
          very_low: 0.689,
          very_low_2: 0.666,
          low: 0.643,
          low_2: 0.62,
          medium: 0.597,
          medium_2: 0.573,
          high: 0.55,
          high_2: 0.527,
          very_high: 0.495,
          very_high_2: 0.481,
          extremely_high: 0.458,
          extremely_high_2: 0.435,
      )'';
    frosted_applets = "true";
    frosted_panel = "true";
    frosted_system_interface = "true";
    frosted_windows = "true";
  };

  themes = {
    Dark = shared // {
      accent = some "#F2BE7A";
      window_hint = some "#F2BE7A";
      bg_color = some "#16211C";
      primary_container_bg = some "#25302B";
      secondary_container_bg = some "#303A35";
      neutral_tint = some "#7F9A88";
      text_tint = some "#EDF2E8";
      success = some "#8FCB8A";
      warning = some "#F0D06A";
      destructive = some "#F59A84";
      icon_theme = ''"Orangery-Dark"'';
    };
    Light = shared // {
      accent = some "#1F6A43";
      window_hint = some "#1F6A43";
      bg_color = some "#F3F7EF";
      primary_container_bg = some "#FAFCF8";
      secondary_container_bg = some "#DEE6DD";
      neutral_tint = some "#5C7567";
      text_tint = some "#16251D";
      success = some "#25713A";
      warning = some "#7A5600";
      destructive = some "#AF2F1C";
      icon_theme = ''"Orangery"'';
    };
  };

  # COSMIC works out dozens of shades from a theme. Its own importer does that
  # here, once, so that the look is there from the very first login screen.
  theme = pkgs.runCommand "orangery-theme" { nativeBuildInputs = [ pkgs.cosmic-settings ]; } ''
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
    grep -q '#F2BE7A' $out/share/cosmic/com.system76.CosmicTheme.Dark/v2/accent
    grep -q '#1F6A43' $out/share/cosmic/com.system76.CosmicTheme.Light/v2/accent
  '';
  overrides = mode: values: pkgs.runCommand "orangery-${mode}" { } (
    "mkdir $out\n" + lib.concatStrings (lib.mapAttrsToList (key: value: ''
      cp ${pkgs.writeText key value} $out/${key}
    '') values)
  );

  wallpaper = pkgs.runCommand "orangery-wallpaper" { nativeBuildInputs = [ pkgs.resvg ]; } ''
    mkdir -p $out/share/backgrounds/orangery
    resvg ${./wallpaper-dark.svg} $out/share/backgrounds/orangery/dark.png
    resvg ${./wallpaper-light.svg} $out/share/backgrounds/orangery/light.png
  '';
  background = mode: ''
    (
        output: "all",
        source: Path("${wallpaper}/share/backgrounds/orangery/${mode}.png"),
        filter_by_theme: false,
        rotation_frequency: 3600,
        transition_duration: 500,
        filter_method: Lanczos,
        scaling_mode: Zoom,
        sampling_method: Alphanumeric,
    )
  '';

  # Our own drawings for the everyday apps, by the names those apps ask for.
  drawings = {
    applications = [ "com.system76.CosmicAppLibrary" "com.system76.CosmicPanelAppButton" ];
    archive = [ "org.gnome.FileRoller" ];
    assistant = [ "org.a1990.Assistant" ];
    backups = [ "org.gnome.DejaDup" ];
    base = [ "base" "libreoffice-base" "org.libreoffice.LibreOffice.base" ];
    calc = [ "calc" "libreoffice-calc" "org.libreoffice.LibreOffice.calc" ];
    calculator = [ "org.gnome.Calculator" ];
    calendar = [ "org.gnome.Calendar" ];
    disks = [ "org.gnome.DiskUtility" ];
    draw = [ "draw" "libreoffice-draw" "org.libreoffice.LibreOffice.draw" ];
    files = [ "com.system76.CosmicFiles" ];
    firefox = [ "firefox" ];
    hardware-check = [ "org.a1990.HardwareCheck" ];
    impress = [ "impress" "libreoffice-impress" "org.libreoffice.LibreOffice.impress" ];
    install = [ "org.a1990.Install" ];
    launcher = [ "com.system76.CosmicLauncher" "com.system76.CosmicPanelLauncherButton" ];
    librewolf = [ "librewolf" ];
    mail = [ "thunderbird" ];
    math = [ "math" "libreoffice-math" "org.libreoffice.LibreOffice.math" ];
    office = [ "startcenter" "libreoffice-startcenter" "org.libreoffice.LibreOffice" ];
    passwords = [ "keepassxc" "org.keepassxc.KeePassXC" ];
    photos = [ "org.gnome.Shotwell" "shotwell" ];
    pictures = [ "com.system76.CosmicViewer" ];
    printer = [ "printer" "system-config-printer" ];
    scanner = [ "org.gnome.SimpleScan" "scanner" ];
    screenshot = [ "com.system76.CosmicScreenshot" ];
    settings = [ "com.system76.CosmicSettings" ];
    store = [ "com.system76.CosmicStore" ];
    terminal = [ "com.system76.CosmicTerm" ];
    text-editor = [ "com.system76.CosmicEdit" ];
    videos = [ "com.system76.CosmicPlayer" ];
    welcome = [ "com.system76.CosmicInitialSetup" ];
    workspaces = [ "com.system76.CosmicPanelWorkspacesButton" "com.system76.CosmicWorkspaces" ];
    writer = [ "writer" "libreoffice-writer" "org.libreoffice.LibreOffice.writer" ];
  };

  # Everything else comes from Papirus, except COSMIC's own small symbols: Papirus
  # draws some of those differently, such as the eye that shows a password.
  papirus = pkgs.papirus-icon-theme.override { color = "green"; };
  icons = pkgs.runCommand "orangery-icons" { } ''
    make() {
      local dir=$out/share/icons/$1
      mkdir -p $dir/scalable/apps $dir/scalable/symbols
      find ${pkgs.cosmic-icons}/share/icons/Cosmic -name '*-symbolic.svg' \
        -exec ln -sft $dir/scalable/symbols {} +
      cat > $dir/index.theme <<END
    [Icon Theme]
    Name=$1
    Comment=Rounded tiles in the colours of an orangery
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
    ${lib.concatStrings (lib.mapAttrsToList (drawing: names: lib.concatMapStrings (name: ''
      ln -s ${./icons}/${drawing}.svg $dir/scalable/apps/${name}.svg
    '') names) drawings)}
    }
    make Orangery Papirus
    make Orangery-Dark Papirus-Dark

    # Our own programs keep their icon when you choose another icon theme.
    mkdir -p $out/share/icons/hicolor/scalable/apps
    cp -P $out/share/icons/Orangery/scalable/apps/{org.a1990.*,org.libreoffice.LibreOffice.svg} \
      $out/share/icons/hicolor/scalable/apps/
  '';

  # The package leaves out the semi-bold that COSMIC uses for dates and buttons.
  # Without it those words appear in another font.
  semibold = pkgs.runCommand "red-hat-text-semibold" {
    nativeBuildInputs = [ (pkgs.python3.withPackages (python: [ python.fonttools ])) ];
  } ''
    mkdir -p $out/share/fonts/truetype
    export FONT="${pkgs.redhat-official-fonts.src}/fonts/proportional/RedHatText[wght].ttf"
    python3 ${pkgs.writeText "semibold.py" ''
      import os
      from fontTools.ttLib import TTFont
      from fontTools.varLib.instancer import instantiateVariableFont

      font = instantiateVariableFont(TTFont(os.environ["FONT"]), {"wght": 600})
      font["OS/2"].usWeightClass = 600
      names = {
          1: "Red Hat Text SemiBold",
          2: "Regular",
          3: "Red Hat Text SemiBold",
          4: "Red Hat Text SemiBold",
          6: "RedHatText-SemiBold",
          16: "Red Hat Text",
          17: "SemiBold",
      }
      for number, name in names.items():
          font["name"].setName(name, number, 3, 1, 0x409)
          font["name"].removeNames(nameID=number, platformID=1)
      font.save(os.environ["out"] + "/share/fonts/truetype/RedHatText-SemiBold.ttf")
    ''}
  '';

  # A bar at the top and a dock at the bottom, where a Mac has them. COSMIC only
  # looks at these settings when the complete set is there.
  barDefaults = pkgs.runCommand "cosmic-panel-defaults" { } ''
    mkdir -p $out/share/cosmic
    cp -r ${pkgs.cosmic-panel.src}/data/default_schema/. $out/share/cosmic/
  '';
  bars = {
    Panel = {
      # Sound, Bluetooth and tiling are in the control center.
      plugins_wings = ''
        Some(([
            "com.system76.CosmicPanelWorkspacesButton",
            "com.system76.CosmicPanelAppButton",
        ], [
            "com.system76.CosmicAppletInputSources",
            "com.system76.CosmicAppletA11y",
            "com.system76.CosmicAppletStatusArea",
            "com.system76.CosmicAppletNetwork",
            "com.system76.CosmicAppletBattery",
            "org.a1990.ControlCenter",
            "com.system76.CosmicAppletNotifications",
            "com.system76.CosmicAppletPower",
        ]))'';
      anchor_gap = "true";
      margin = "8";
      border_radius_override = "Some(16)";
      padding_override = "Some(4)";
    };
    Dock = {
      margin = "8";
      border_radius_override = "Some(32)";
      padding_override = "Some(8)";
      plugins_center = ''
        Some([
            "com.system76.CosmicPanelLauncherButton",
            "com.system76.CosmicPanelAppButton",
            "com.system76.CosmicAppList",
            "com.system76.CosmicAppletMinimize",
        ])'';
    };
  };

  setting = name: value: pkgs.writeTextDir "share/cosmic/com.system76.${name}" value;
  defaults = [
    theme
    (setting "CosmicBackground/v1/all" (background "dark"))
    (setting "CosmicBackground.Dark/v1/all" (background "dark"))
    (setting "CosmicBackground.Light/v1/all" (background "light"))
    # Windows place themselves side by side. Super+Y turns that off and on, and
    # Super+G lets one window float.
    (setting "CosmicComp/v1/autotile" "true")
    # Calendar, Backups and other GNOME apps take on the same colours.
    (setting "CosmicTk/v1/apply_theme_global" "true")
  ] ++ lib.concatLists (
    lib.mapAttrsToList (bar: lib.mapAttrsToList (key: setting "CosmicPanel.${bar}/v1/${key}")) bars
  );
in
{
  fonts.packages = [ pkgs.redhat-official-fonts semibold ];
  # For web pages and programs that only ask for "a plain font".
  fonts.fontconfig.defaultFonts = {
    sansSerif = [ "Noto Sans" ];
    serif = [ "Noto Serif" ];
    monospace = [ mono ];
  };

  environment.systemPackages = map lib.hiPrio defaults
    ++ [ icons papirus wallpaper pkgs.adw-gtk3 barDefaults pkgs.a1990-control-center ];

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
        shown = screen: ''("${screen}", Path("/run/current-system/sw/share/backgrounds/orangery/dark.png"))'';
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
          icon-theme = "Orangery-Dark";
        };
      }
    ];
  };
}
