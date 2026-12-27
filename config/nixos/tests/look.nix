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

    # DEBUG: how often does the gap above the top bar show old memory?
    launch("org.gnome.Calculator")
    for n in range(12):
        machine.execute("pkill -u me -f bin/cosmic-panel")
        machine.sleep(9)
        machine.screenshot(f"restart-{n:02}")
    for n in range(6):
        machine.send_key("meta_l-m")
        machine.sleep(3)
        machine.send_key("meta_l-m")
        machine.sleep(4)
        machine.screenshot(f"maximise-{n:02}")
    machine.succeed(as_me("systemctl --user stop app-under-test"))

    with subtest("Our colours win over COSMIC's own"):
        machine.succeed("grep -q '#F2BE7A' /run/current-system/sw/share/cosmic/com.system76.CosmicTheme.Dark/v2/accent")

    with subtest("The bars use our settings"):
        machine.fail("journalctl --boot | grep 'Falling back to default panel configuration'")

    with subtest("Fonts and icons are installed"):
        assert "Red Hat Text" in machine.succeed("fc-match 'Red Hat Text'")
        assert "SemiBold" in machine.succeed("fc-match 'Red Hat Text:semibold'")
        assert "Red Hat Mono" in machine.succeed("fc-match 'Red Hat Mono'")
        machine.succeed("test -e /run/current-system/sw/share/icons/Orangery/scalable/apps/com.system76.CosmicFiles.svg")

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
        settings = machine.succeed(as_me("gsettings list-recursively org.gnome.desktop.interface"))
        assert "color-scheme 'prefer-light'" in settings, settings
        assert "font-name 'Red Hat Text" in settings, settings
        machine.succeed(as_me("systemctl --user stop third"))
    machine.succeed(as_me("systemd-run --user --quiet --unit=settings --property=RemainAfterExit=yes gtk-launch com.system76.CosmicSettings"))
    machine.sleep(20)
    picture("settings-light")
  '';
}
