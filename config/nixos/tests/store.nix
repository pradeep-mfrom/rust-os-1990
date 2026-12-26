# Installs an app from Flathub and opens it, as COSMIC Store would. Needs the
# internet, so it cannot be a flake check: nix run ./config/nixos#store-test
let
  session = import ./session.nix;
in
{
  name = "app-store";
  enableOCR = true;

  nodes.machine.imports = [ session.machine ];

  testScript = session.script + ''
    log_in()

    with subtest("Flathub is set up"):
        machine.wait_until_succeeds("flatpak remotes --system | grep flathub", timeout=300)

    with subtest("Install an app"):
        machine.succeed("flatpak install --system --noninteractive flathub org.gnome.clocks", timeout=1500)

    with subtest("Open the app"):
        assert opens_window("org.gnome.clocks", "org.gnome.clocks")
  '';
}
