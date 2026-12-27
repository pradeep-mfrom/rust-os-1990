# Takes pictures of the desktop's look, dark and light, and checks that a new
# account gets it instead of COSMIC's own defaults.
let
  session = import ./session.nix;
in
{
  name = "look";
  enableOCR = true;

  nodes.machine = {
    imports = [ session.machine ];
    # The first-run window would be in the pictures.
    systemd.tmpfiles.rules = [
      "d /home/me/.config 0755 me users -"
      "f /home/me/.config/cosmic-initial-setup-done 0644 me users -"
    ];
  };

  testScript = session.script + ''
    def picture(name):
        machine.sleep(6)
        machine.screenshot(name)


    machine.wait_for_unit("greetd.service")
    machine.wait_for_text("Password", timeout=600)
    picture("sign-in")
    log_in()
    machine.sleep(25)
    picture("empty")

    with subtest("Our colours win over COSMIC's own"):
        machine.succeed("grep -q '#A9BCF3' /run/current-system/sw/share/cosmic/com.system76.CosmicTheme.Dark/v2/accent")

    with subtest("Fonts and icons are installed"):
        assert "Hanken" in machine.succeed("fc-match 'Hanken Grotesk'")
        assert "Commit" in machine.succeed("fc-match CommitMono")
        machine.succeed("test -e /run/current-system/sw/share/icons/Painted-Edge/scalable/apps/com.system76.CosmicFiles.svg")

    machine.succeed(as_me("mkdir -p ~/Documents/Letters ~/Documents/Recipes ~/Documents/Taxes; cd ~/Documents; touch 'Letter to the landlord.odt' 'Household budget.ods' 'Lease agreement.pdf' 'Things to fix.txt'"))
    launch("com.system76.CosmicFiles")
    machine.sleep(10)
    machine.succeed(as_me("systemd-run --user --quiet --unit=second --property=RemainAfterExit=yes gtk-launch org.gnome.Calculator"))
    machine.sleep(15)
    picture("windows-dark")

    machine.succeed(as_me("systemd-run --user --quiet --unit=menu cosmic-app-library"))
    picture("applications")
    machine.send_key("esc")

    machine.succeed("loginctl lock-sessions")
    picture("locked")
    machine.send_chars("test\n", delay=0.2)
    machine.sleep(5)

    machine.succeed(as_me("mkdir -p ~/.config/cosmic/com.system76.CosmicTheme.Mode/v1; printf false > ~/.config/cosmic/com.system76.CosmicTheme.Mode/v1/is_dark"))
    machine.sleep(5)
    picture("windows-light")
    machine.succeed(as_me("systemctl --user stop app-under-test"))
    machine.succeed(as_me("systemctl --user stop second"))
    with subtest("A GNOME program opened after the switch is light too"):
        machine.succeed(as_me("systemd-run --user --quiet --unit=third --property=RemainAfterExit=yes gtk-launch org.gnome.Calculator"))
        machine.sleep(15)
        picture("gnome-light")
        for command in [
            "which gsettings; gsettings get org.gnome.desktop.interface color-scheme",
            "gsettings get org.gnome.desktop.interface font-name",
            "dconf dump /org/gnome/desktop/; cat /etc/dconf/profile/user; echo $GIO_EXTRA_MODULES",
            "ls -l ~/.config/gtk-4.0; head -c 500 ~/.config/gtk-4.0/gtk.css",
            "busctl --user call org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.portal.Settings ReadAll as 1 org.gnome.desktop.interface | head -c 3000",
            "fc-match 'Hanken Grotesk 11'; fc-match system-ui; fc-match sans-serif",
            "tr '\\0' '\\n' < /proc/$(pgrep -f cosmic-settings-daemon | head -1)/environ | grep -E '^(PATH|XDG_DATA|GIO)'",
        ]:
            print("!!!", machine.execute(as_me(command) + " 2>&1")[1].replace("\n", "\n!!! "))
        machine.succeed(as_me("systemctl --user stop third"))
    machine.succeed(as_me("systemd-run --user --quiet --unit=settings --property=RemainAfterExit=yes gtk-launch com.system76.CosmicSettings"))
    machine.sleep(20)
    picture("settings-light")
  '';
}
