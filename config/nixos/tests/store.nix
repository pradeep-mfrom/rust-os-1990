# Installs apps from Flathub and opens them, as COSMIC Store would, and gets
# LibreOffice through its own icon. Needs the internet, so it cannot be a flake check: nix run ./config/nixos#store-test
{ lib, ... }:
let
  session = import ./session.nix;
in
{
  name = "app-store";
  enableOCR = true;

  nodes.machine = {
    imports = [ session.machine ];
    virtualisation.diskSize = lib.mkForce 16384;
  };

  testScript = session.script + ''
    log_in()

    with subtest("Flathub is set up"):
        machine.wait_until_succeeds("flatpak remotes --system | grep flathub", timeout=300)

    with subtest("Install an app"):
        machine.succeed("flatpak install --system --noninteractive flathub org.gnome.clocks", timeout=1500)

    with subtest("Open the app"):
        assert opens_window("org.gnome.clocks", "org.gnome.clocks")

    with subtest("Install and open an app for one user only"):
        machine.succeed(as_me(
            "flatpak remote-add --user --if-not-exists flathub "
            "https://dl.flathub.org/repo/flathub.flatpakrepo"
        ))
        machine.succeed(as_me("flatpak install --user --noninteractive flathub org.gnome.Characters"), timeout=1500)
        assert opens_window("org.gnome.Characters", "org.gnome.Characters")

    with subtest("Get LibreOffice by clicking its icon"):
        launch("org.libreoffice.LibreOffice")
        machine.wait_for_text("Download", timeout=120)
        machine.screenshot("libreoffice-offer")
        machine.send_key("ret")
        machine.wait_until_succeeds("flatpak info org.libreoffice.LibreOffice", timeout=1500)
        machine.wait_until_succeeds(as_me("lswt --json | grep -i libreoffice"), timeout=300)
        machine.sleep(10)
        machine.screenshot("libreoffice")
        machine.execute(as_me("flatpak kill org.libreoffice.LibreOffice; systemctl --user stop app-org.libreoffice.LibreOffice"))

    with subtest("From now on the icon opens the real LibreOffice"):
        entry = "/var/lib/flatpak/exports/share/applications/org.libreoffice.LibreOffice.desktop"
        machine.succeed(f"test -e {entry}")
        dirs = machine.succeed(as_me("echo $XDG_DATA_DIRS")).strip().split(":")
        assert dirs.index("/var/lib/flatpak/exports/share") < dirs.index("/run/current-system/sw/share"), dirs
        machine.log(machine.succeed("flatpak list --system --columns=application,size; du -sh /var/lib/flatpak"))
  '';
}
