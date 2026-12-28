# Shared by the tests: a machine running the everyday desktop, and helpers to
# log in and open apps.
{
  machine =
    { pkgs, ... }:
    {
      imports = [
        ../configuration.nix
        ./user.nix
      ];

      environment.systemPackages = [
        pkgs.lswt # lists open windows
        pkgs.gtk3 # gtk-launch
        pkgs.dconf # changes app settings
      ];

      virtualisation = {
        memorySize = 4096;
        cores = 4;
        diskSize = 8192;
        qemu.options = [ "-vga none" "-device virtio-vga,xres=1440,yres=900" ];
      };
    };

  script = ''
    import contextlib
    import json
    import re
    import shlex
    import time


    problems: list[str] = []


    @contextlib.contextmanager
    def skill(name):
        """A subtest whose failure does not hide how the others do."""
        try:
            with subtest(name):
                yield
        except Exception as problem:
            machine.screenshot("problem-" + re.sub("[^a-z]+", "-", name.lower()))
            problems.append(f"{name}: {problem}")


    def as_me(command):
        """Runs a command inside the logged-in session."""
        inner = f"systemd-run --user --quiet --collect --pipe --wait bash -lc {shlex.quote(command)}"
        return f"su - me -c {shlex.quote('XDG_RUNTIME_DIR=/run/user/$(id -u) ' + inner)}"


    def windows():
        status, out = machine.execute(as_me("lswt --json"))
        if status != 0:
            return []
        return [w.get("app-id") or "" for w in json.loads(out)["toplevels"]]


    def log_in():
        """Logs in through the login screen and waits for the desktop."""
        machine.wait_for_unit("greetd.service")
        machine.wait_for_text("Password", timeout=600)
        machine.send_chars("test\n", delay=0.2)
        machine.wait_until_succeeds("pgrep -u me -f cosmic-panel", timeout=600)
        machine.wait_until_succeeds(as_me("lswt --json"), timeout=300)


    def launch(entry):
        """Starts a launcher entry, as clicking it would."""
        machine.succeed(as_me(
            "systemd-run --user --quiet --unit=app-under-test "
            f"--property=RemainAfterExit=yes gtk-launch {entry}"
        ))


    def opens_window(entry, app_id, timeout=120):
        """Starts a launcher entry, says whether its window appeared, closes it."""
        launch(entry)
        deadline = time.monotonic() + timeout
        opened = False
        while not opened and time.monotonic() < deadline:
            opened = any(w.lower().startswith(app_id.lower()) for w in windows())
            machine.sleep(2)
        if not opened:
            machine.log(f"{entry} did not open; open windows: {windows()}")
        machine.sleep(5)
        machine.screenshot(entry)
        machine.execute(as_me("systemctl --user stop app-under-test"))
        return opened

  '';
}
