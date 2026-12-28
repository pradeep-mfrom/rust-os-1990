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
    import subprocess
    import time
    from typing import Any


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
            f"systemd-run --user --quiet --unit=app-{entry} "
            f"--property=RemainAfterExit=yes gtk-launch {entry}"
        ))


    def click(x, y):
        """Moves the pointer there and presses its left button."""
        qmp = machine.qmp_client
        assert qmp is not None
        place: Any = [
            {"type": "abs", "data": {"axis": axis, "value": round(at / size * 32767)}}
            for axis, at, size in (("x", x, 1440), ("y", y, 900))
        ]
        qmp.send("input-send-event", {"events": place})
        machine.sleep(1)
        for down in (True, False):
            press: Any = [{"type": "btn", "data": {"down": down, "button": "left"}}]
            qmp.send("input-send-event", {"events": press})


    def find_word(word):
        """Where a word is on the screen, or None. Needs `enableOCR`."""
        picture = f"{machine.out_dir}/reading.ppm"  # a format that every tool knows
        machine.send_monitor_command(f"screendump {picture}")
        for look in ([], ["-negate"]):
            large = subprocess.run(
                ["magick", picture, "-colorspace", "Gray", *look, "-resize", "300%", "pgm:-"],
                check=True, stdout=subprocess.PIPE,
            ).stdout
            table = subprocess.run(
                ["tesseract", "-", "-", "--psm", "11", "tsv"],
                check=True, input=large, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            ).stdout.decode()
            for line in table.splitlines()[1:]:
                *_, left, top, width, height, _, text = line.split("\t")
                if text.strip() == word:
                    return (int(left) + int(width) / 2) / 3, (int(top) + int(height) / 2) / 3
        return None


    def click_word(word):
        place = find_word(word)
        assert place, f"there is no '{word}' on the screen"
        click(*place)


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
        machine.execute(as_me(f"systemctl --user stop app-{entry}"))
        return opened

  '';
}
