# Checks that windows share the screen by themselves, films them opening, moving
# and closing, and measures idle memory, start-up and shutdown.
let
  session = import ./session.nix;
in
{
  name = "motion";
  enableOCR = true;

  nodes.machine =
    { pkgs, ... }:
    {
      imports = [ session.machine ];
      environment.systemPackages = [ pkgs.foot ];
      # The first-run window would be in the way.
      systemd.tmpfiles.rules = [
        "d /home/me/.config 0755 me users -"
        "f /home/me/.config/cosmic-initial-setup-done 0644 me users -"
      ];
    };

  testScript = session.script + ''
    def film(name, seconds=2.0):
        """Takes pictures as fast as the machine can; the name ends in the time."""
        start = time.monotonic()
        while (now := time.monotonic() - start) < seconds:
            machine.send_monitor_command(
                f"screendump {machine.out_dir}/film-{name}-{int(now * 1000):04}.ppm"
            )
            time.sleep(0.015)


    def open_terminal(name, color):
        """Opens a coloured terminal that keeps writing down how wide it is."""
        report = f"while sleep 0.2; do stty size > /tmp/{name}.new; mv /tmp/{name}.new /tmp/{name}; done"
        machine.succeed(as_me(
            f"systemd-run --user --quiet --unit={name} foot --override=colors-dark.background={color} "
            f"sh -c {shlex.quote(report)}"
        ))


    def width(name):
        return int(machine.succeed(f"cat /tmp/{name}").split()[1])


    log_in()
    machine.sleep(60)
    machine.log("MEASURE idle memory\n" + machine.succeed("free -m; ps -eo rss,comm --sort=-rss | head -15"))
    machine.log("MEASURE start\n" + machine.succeed("systemd-analyze; systemd-analyze blame | head -12"))

    open_terminal("first", "7a3b2e")
    film("open-first")
    machine.sleep(3)
    alone = width("first")

    with subtest("A second window takes half the screen"):
        open_terminal("second", "2e5a7a")
        film("open-second")
        machine.sleep(3)
        assert width("first") < alone * 0.6, f"{alone} columns alone, {width('first')} beside another"
        assert abs(width("first") - width("second")) <= 2
        machine.screenshot("two")

    open_terminal("third", "5a7a2e")
    film("open-third")
    machine.sleep(3)
    machine.screenshot("three")

    machine.send_key("meta_l-shift-left")
    film("move")
    machine.sleep(3)
    machine.screenshot("moved")

    machine.execute(as_me("systemctl --user stop third"))
    machine.sleep(3)
    machine.send_key("meta_l-g")
    film("float")
    machine.sleep(3)
    machine.screenshot("floating")
    machine.send_key("meta_l-g")
    machine.sleep(3)

    with subtest("The first window gets the space back"):
        machine.send_key("meta_l-q")
        film("close")
        machine.sleep(3)
        machine.screenshot("one")
        widths = [width(name) for name in ("first", "second")
                  if machine.execute(as_me(f"systemctl --user is-active {name}"))[0] == 0]
        assert widths == [alone], f"{alone} columns alone at first, {widths} now"

    # The same with everyday apps, which people know better than coloured terminals.
    machine.execute(as_me("systemctl --user stop first second"))
    letter = "Dear Anna,\n\nthank you for the oranges. The tree by the south window has nine more,\nand the first blossoms are open.\n\nSee you on Sunday,\nMia\n"
    machine.succeed(as_me(
        "mkdir -p ~/Documents/Letters ~/Documents/Recipes ~/Documents/Taxes; cd ~/Documents;"
        "touch 'Household budget.ods' 'Lease agreement.pdf' 'Things to fix.txt';"
        f"printf %s {shlex.quote(letter)} > 'Letter to Anna.txt'"
    ))
    apps = {
        "files": "cosmic-files /home/me/Documents",
        "editor": "cosmic-edit '/home/me/Documents/Letter to Anna.txt'",
        "settings": "cosmic-settings appearance",
    }
    for name, command in apps.items():  # once before, so that they open at once
        machine.succeed(as_me(f"systemd-run --user --quiet --unit={name} {command}"))
        machine.sleep(12)
        machine.execute(as_me(f"systemctl --user stop {name}"))
    machine.sleep(3)
    for name, command in apps.items():
        machine.succeed(as_me(f"systemd-run --user --quiet --unit={name} {command}"))
        film(f"app-{name}", 5)
        machine.sleep(2)
    machine.send_key("meta_l-shift-left")
    film("app-swap")
    machine.sleep(1)
    machine.send_key("meta_l-q")
    film("app-close")
    machine.sleep(2)
    machine.screenshot("apps")

    with subtest("Shutting down is quick"):
        start = time.monotonic()
        machine.execute("systemctl poweroff", check_return=False)
        machine.wait_for_shutdown()
        took = time.monotonic() - start
        machine.log(f"MEASURE shutdown {took:.1f} s")
        assert took < 45, f"shutting down took {took:.0f} s"
  '';
}
