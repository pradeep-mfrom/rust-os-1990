# Locks the screen by hand and by sleeping, and unlocks it with the password.
let
  session = import ./session.nix;
in
{
  name = "lock-screen";
  enableOCR = true;

  nodes.machine = {
    imports = [ session.machine ];

    # The virtual machine's devices can't sleep, so it only goes through the
    # motions: everything that listens for sleep and waking still hears it.
    systemd.services.systemd-suspend.serviceConfig.ExecStart = [
      ""
      "/run/current-system/sw/bin/sleep 5"
    ];
    environment.sessionVariables.RUST_LOG = "info,cosmic_greeter=debug"; # DEBUG
  };

  testScript = session.script + ''
    def unlock(name):
        """Expects the lock screen, and that the password opens it again."""
        machine.sleep(10)
        machine.screenshot(f"{name}-1")
        machine.send_key("shift")
        machine.sleep(3)
        machine.screenshot(f"{name}-2")
        machine.send_monitor_command("mouse_move 40 40")
        machine.sleep(3)
        machine.screenshot(f"{name}-3")
        machine.send_chars("test\n", delay=0.2)
        machine.sleep(8)
        machine.screenshot(f"{name}-4")
        print(machine.execute("loginctl list-sessions; journalctl -b --no-pager -o cat -t cosmic-greeter | tail -40; journalctl -b --no-pager -o cat | grep -i 'lock' | tail -40")[1])


    log_in()
    machine.sleep(30)
    session_id = machine.succeed("loginctl --no-legend | awk '$3 == \"me\" && $4 != \"-\" {print $1}'").split()[0]

    machine.succeed(f"loginctl lock-session {session_id}")
    unlock("by-hand")
    machine.succeed("systemd-run --on-active=2 systemctl suspend")
    machine.sleep(10)
    unlock("sleep")
    # DEBUG: which app makes the password box disappear?
    for entry in ["firefox", "startcenter", "org.gnome.Shotwell", "org.keepassxc.KeePassXC",
                  "org.gnome.DejaDup", "com.system76.CosmicFiles", "com.system76.CosmicTerm",
                  "com.system76.CosmicStore", "com.system76.CosmicSettings"]:
        print("OPENED", entry, opens_window(entry, entry, timeout=40))
        machine.succeed(f"loginctl lock-session {session_id}")
        machine.sleep(6)
        machine.screenshot("after-" + entry)
        machine.send_chars("test\n", delay=0.2)
        machine.sleep(6)
    machine.sleep(400)
    machine.succeed(f"loginctl lock-session {session_id}")
    unlock("waited")
  '';
}
