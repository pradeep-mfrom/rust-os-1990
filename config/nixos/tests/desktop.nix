# Boots the everyday desktop, logs in through the login screen, opens every app
# from its launcher entry prints a page, backs up and restores, and sleeps.
let
  session = import ./session.nix;
in
{
  name = "everyday-desktop";
  enableOCR = true;

  nodes.machine = {
    imports = [ session.machine ];

    # The virtual machine's devices can't sleep, so it only goes through the
    # motions: everything that listens for sleep and waking still hears it.
    systemd.services.systemd-suspend.serviceConfig.ExecStart = [
      ""
      "/run/current-system/sw/bin/sleep 5"
    ];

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
        ("org.gnome.DejaDup", "org.gnome.DejaDup"),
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
        machine.succeed(as_me("echo 'hello printer' | lp -d pdf"))
        machine.wait_until_succeeds("find /var/spool/cups-pdf-pdf/users/me -name '*.pdf' | grep pdf", timeout=120)

    with subtest("Back up, delete a folder and get it back"):
        machine.succeed("install -d -o me /backup")
        machine.succeed(as_me(
            "mkdir -p ~/Documents/Letters && echo 'Dear Anna' > ~/Documents/Letters/anna.txt && "
            "dconf write /org/gnome/deja-dup/backend \"'local'\" && "
            "dconf write /org/gnome/deja-dup/local/folder \"'/backup'\""
        ))
        machine.succeed(as_me("systemd-run --user --quiet --unit=backup deja-dup --backup"))
        machine.wait_for_text("password", timeout=180)
        machine.sleep(3)
        machine.send_key("tab")
        machine.send_chars("correct-horse", delay=0.1)
        machine.send_key("tab")
        machine.send_key("tab")
        machine.send_chars("correct-horse", delay=0.1)
        machine.screenshot("backup-password")
        machine.send_key("ret")
        machine.sleep(20)
        machine.screenshot("backup-running")
        machine.wait_until_succeeds(
            as_me("dconf read /org/gnome/deja-dup/last-backup | grep 20"), timeout=300
        )
        machine.log(machine.succeed("ls -la /backup; du -sh /backup"))
        machine.fail("grep -r 'Dear Anna' /backup")

        machine.succeed("rm -r /home/me/Documents/Letters")
        machine.succeed(
            "RESTIC_PASSWORD=correct-horse restic --repo /backup restore latest --target /restored "
            "--include /home/me/Documents/Letters"
        )
        assert "Dear Anna" in machine.succeed("cat /restored/home/me/Documents/Letters/anna.txt")

    with subtest("The AI sandbox works without admin rights"):
        machine.succeed("echo ok > /models/allowed.txt; echo secret > /tmp/forbidden-secret.txt")
        result = machine.succeed("runuser -u aid -- aid sandbox-selftest 2>&1")
        assert "SANDBOX_SELFTEST=PASS" in result, result
        machine.succeed("rm /models/allowed.txt /tmp/forbidden-secret.txt")

    with subtest("The screen locks when the Mac sleeps"):
        machine.succeed("systemd-run --on-active=2 systemctl suspend")
        machine.sleep(20)
        machine.send_key("shift")
        machine.sleep(5)
        machine.screenshot("locked-after-sleep")
        machine.wait_for_text("Password", timeout=120)
        machine.succeed("pgrep -u me -f cosmic-panel")

    with subtest("Nothing in the background is broken"):
        broken = machine.succeed("systemctl --failed --plain --no-legend | grep -v flathub.service || true")
        assert broken.strip() == "", broken
  '';
}
