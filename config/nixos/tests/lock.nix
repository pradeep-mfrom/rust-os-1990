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

    # Makes the lock screen write down when it locks and unlocks.
    environment.sessionVariables.RUST_LOG = "warn,cosmic_greeter=info";
  };

  testScript = session.script + ''
    def times(event):
        return int(machine.succeed(f"journalctl -b -o cat | grep -c 'session {event}$' || true"))


    def locks_and_unlocks(name, command):
        locked, unlocked = times("locked"), times("unlocked")
        machine.succeed(command)
        machine.wait_until_succeeds(f"test $(journalctl -b -o cat | grep -c 'session locked$') -gt {locked}", timeout=60)
        machine.sleep(10)
        machine.screenshot(name)

        machine.send_chars("wrong\n", delay=0.2)
        machine.sleep(10)
        assert times("unlocked") == unlocked, "a wrong password opened the lock screen"

        machine.send_chars("test\n", delay=0.2)
        machine.wait_until_succeeds(f"test $(journalctl -b -o cat | grep -c 'session unlocked$') -gt {unlocked}", timeout=60)


    log_in()
    machine.sleep(30)

    with subtest("Lock by hand"):
        locks_and_unlocks("locked-by-hand", "loginctl lock-sessions")

    with subtest("Lock by going to sleep"):
        locks_and_unlocks("locked-by-sleep", "systemctl suspend --no-block")
  '';
}
