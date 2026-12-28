# Takes pictures of the desktop's look, dark and light, and checks that a new
# account gets it instead of COSMIC's own defaults. Then it uses the control center.
let
  session = import ./session.nix;
in
{
  name = "look";
  enableOCR = true;

  nodes.machine = {
    imports = [ session.machine ];
    # A Wi-Fi card that exists only in software.
    boot.kernelModules = [ "mac80211_hwsim" ];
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


    def brightness():
        """Of the empty part of the top bar, from 0 to 1."""
        picture = f"{machine.out_dir}/reading.ppm"
        machine.send_monitor_command(f"screendump {picture}")
        return float(subprocess.run(
            ["magick", picture, "-crop", "100x8+300+24", "-format", "%[fx:mean]", "info:"],
            check=True, stdout=subprocess.PIPE,
        ).stdout)


    machine.wait_for_unit("greetd.service")
    machine.wait_for_text("Password", timeout=600)
    picture("sign-in")
    log_in()
    machine.sleep(25)
    picture("empty")
    dark = brightness()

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
    machine.succeed(as_me("systemctl --user stop app-com.system76.CosmicFiles"))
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
    launch("com.system76.CosmicFiles")
    machine.sleep(10)

    with subtest("The control center opens from the top bar"):
        # Its place depends on the symbols beside it, so look from the right.
        for x in range(1412, 1200, -20):
            click(x, 28)
            machine.sleep(5)
            if find_word("Tile"):
                break
        else:
            raise Exception("no symbol in the bar opens the control center")
        picture("control-center-light")

    with subtest("Its switches work"):
        click_word("Dark")
        machine.wait_until_succeeds("grep true ~me/.config/cosmic/com.system76.CosmicTheme.Mode/v1/is_dark", timeout=20)
        machine.sleep(5)
        assert abs(brightness() - dark) < 0.05, f"the glass was {dark} bright in dark mode, and is {brightness()} now"
        click_word("disturb")
        machine.wait_until_succeeds("grep true ~me/.config/cosmic/com.system76.CosmicNotifications/v1/do_not_disturb", timeout=20)
        assert "enabled" in machine.succeed("nmcli radio wifi")
        picture("control-center-dark")
        click_word("Wi-Fi")
        machine.wait_until_succeeds("nmcli radio wifi | grep disabled", timeout=20)
        click_word("Tile")
        machine.wait_until_succeeds("grep false ~me/.config/cosmic/com.system76.CosmicComp/v1/autotile", timeout=20)
        picture("control-center-switched")
  '';
}
