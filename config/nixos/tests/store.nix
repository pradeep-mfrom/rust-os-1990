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

    # TEMPORARY diagnostics
    def show(c):
        machine.log(f"DIAG {c}: {machine.execute(as_me(c + ' 2>&1'))}")
    show("grep -i activat /var/lib/flatpak/exports/share/applications/org.gnome.clocks.desktop")
    show("ls -la /var/lib/flatpak/exports/share/dbus-1/services")
    show("echo $XDG_DATA_DIRS")
    show("systemctl --user show-environment | grep XDG_DATA")
    show("busctl --user list --activatable | grep -i clocks")
    show("systemd-run --user --quiet --unit=direct flatpak run org.gnome.clocks")
    machine.sleep(15)
    show("lswt")
    show("journalctl --user -u direct -n 30 --no-pager")
    show("systemctl --user stop direct; flatpak kill org.gnome.clocks")
    show("systemctl --user reload dbus-broker; busctl --user list --activatable | grep -i clocks")

    with subtest("Open the app"):
        assert opens_window("org.gnome.clocks", "org.gnome.clocks")
  '';
}
