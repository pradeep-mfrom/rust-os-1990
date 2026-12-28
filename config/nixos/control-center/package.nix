# The control center that opens from the top bar; it is a COSMIC applet.
{ lib, rustPlatform, libcosmicAppHook, makeDesktopItem, pkg-config, systemd, cosmic-screenshot, cosmic-settings, wireplumber }:

let
  desktopItem = makeDesktopItem {
    name = "org.a1990.ControlCenter";
    desktopName = "Control Center";
    comment = "Wi-Fi, Bluetooth, brightness, sound and more in one place";
    exec = "a1990-control-center";
    icon = "org.a1990.ControlCenter-symbolic";
    noDisplay = true;
    # How COSMIC's bar treats its own applets.
    extraConfig = {
      X-CosmicApplet = "true";
      X-CosmicShrinkable = "true";
      X-CosmicHoverPopup = "Auto";
      X-OverflowPriority = "10";
    };
  };
in
rustPlatform.buildRustPackage {
  pname = "a1990-control-center";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./src ];
  };
  cargoHash = "sha256-7MwgbzL1F/I6AHSXD9rs7/PN+TjhkDitWYPzqym9MC4=";

  nativeBuildInputs = [ libcosmicAppHook pkg-config ];

  postInstall = ''
    install -Dm644 ${desktopItem}/share/applications/*.desktop -t $out/share/applications
    install -Dm644 ${./symbol.svg} $out/share/icons/hicolor/symbolic/apps/org.a1990.ControlCenter-symbolic.svg
  '';
  preFixup = ''
    libcosmicAppWrapperArgs+=(--prefix PATH : ${lib.makeBinPath [ cosmic-screenshot cosmic-settings systemd wireplumber ]})
  '';

  meta.mainProgram = "a1990-control-center";
}
