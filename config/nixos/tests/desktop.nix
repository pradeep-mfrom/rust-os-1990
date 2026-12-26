# Boots the everyday desktop, logs in through the login screen, opens every app
# from its launcher entry and prints a page.
let
  session = import ./session.nix;
in
{
  name = "everyday-desktop";
  enableOCR = true;

  nodes.machine = {
    imports = [ session.machine ];

    # A printer that writes PDF files instead of using paper.
    services.printing.cups-pdf.enable = true;
  };

  testScript = session.script + ''
    # Launcher entry, and the start of the app id its window must have.
    apps = [
        ("firefox", "firefox"),
        ("librewolf", "librewolf"),
        ("thunderbird", "thunderbird"),
        ("startcenter", "libreoffice"),
        ("org.gnome.Calendar", "org.gnome.Calendar"),
        ("org.gnome.Calculator", "org.gnome.Calculator"),
        ("org.gnome.Shotwell", "org.gnome.Shotwell"),
        ("org.keepassxc.KeePassXC", "org.keepassxc.KeePassXC"),
        ("org.gnome.SimpleScan", "org.gnome.SimpleScan"),
        ("system-config-printer", "system-config-printer"),
        ("com.system76.CosmicFiles", "com.system76.CosmicFiles"),
        ("com.system76.CosmicEdit", "com.system76.CosmicEdit"),
        ("com.system76.CosmicTerm", "com.system76.CosmicTerm"),
        ("com.system76.CosmicStore", "com.system76.CosmicStore"),
        ("com.system76.CosmicSettings", "com.system76.CosmicSettings"),
    ]

    log_in()

    failed = []
    for entry, app_id in apps:
        with subtest(f"Open {entry}"):
            if not opens_window(entry, app_id):
                failed.append(entry)
    assert not failed, f"apps that did not open a window: {failed}"

    with subtest("Print a page"):
        machine.succeed(as_me("echo 'hello printer' | lp -d PDF"))
        machine.wait_until_succeeds("find /var/spool/cups-pdf-PDF /home/me -name '*.pdf' | grep -q pdf", timeout=120)

    with subtest("Nothing in the background is broken"):
        broken = machine.succeed("systemctl --failed --plain --no-legend | grep -v flathub.service || true")
        assert broken.strip() == "", broken
  '';
}
