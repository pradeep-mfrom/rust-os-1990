# Lets the assistant search documents, read a web page, use an app and talk. Needs the internet:
#   nix run ./config/nixos#assistant-skills-test
let
  common = import ./assistant-common.nix;
in
{
  name = "assistant-skills";
  enableOCR = true;

  nodes.machine = common.machine;

  testScript = common.script + ''
    log_in()

    with subtest("Download the models from the window"):
        open_assistant()

    with skill("Find something in a note and in a scanned page"):
        machine.succeed(as_me(
            "mkdir -p ~/Documents/House && cd ~/Documents/House && "
            "echo 'The boiler was serviced on 3 May by Hans. He wants to come back in two years.' > heating.txt && "
            "magick -size 1200x400 xc:white -fill black -font $(fc-match -f %{file} sans) -pointsize 48 -annotate +60+150 'Warranty of the dishwasher' "
            "-annotate +60+250 'It ends on 14 August 2027' -density 150 warranty.pdf && "
            "aid documents add ~/Documents"
        ))
        machine.succeed(as_me("systemctl --user start a1990-documents"), timeout=300)
        machine.log(machine.succeed("journalctl _SYSTEMD_USER_UNIT=a1990-documents.service --no-pager"))
        words, tools, _ = ask("Search my documents: when does the dishwasher warranty end?")
        assert "Searching your documents" in tools and "14" in words and "2027" in words, words
        # None of these words are in the note.
        words, _, _ = ask("Search my documents: who looked after our central heating furnace?")
        assert "Hans" in words, words

    with skill("Read a web page, but nothing at home"):
        words, tools, _ = ask("What does the page https://example.com say this domain is for?")
        assert "Reading the web page" in tools, tools
        machine.log(words)
        page = "printf '%s\\n' {} | socat -t 90 - UNIX-CONNECT:/run/a1990-web.sock"
        assert "xample" in machine.succeed(page.format("https://example.com"))
        machine.succeed("systemd-run --unit=home-server python3 -m http.server 8123")
        machine.wait_for_open_port(8123)
        for address in ["http://127.0.0.1:8123/", "http://10.0.2.2/", "file:///etc/passwd"]:
            answer = machine.execute(page.format(address))[1]
            assert "Directory listing" not in answer and "root:" not in answer, answer

    with skill("Use an app, after a click"):
        launch("org.gnome.Calculator")
        machine.wait_until_succeeds(as_me("lswt --json | grep org.gnome.Calculator"), timeout=60)
        machine.sleep(5)
        request("/apps", True)
        machine.log(machine.succeed(as_me("aid look; aid look Calculator")))
        _, tools, cards = ask("Look at the Calculator window and press the button 7 in it.")
        assert "Looking at your open apps" in tools, tools
        actions = [card for card in cards if card["kind"] == "action"]
        assert actions and "7" in actions[0]["text"], cards
        assert request("/action", {"id": actions[0]["id"], "approve": True}) == "Done"
        assert request("/action", {"id": actions[0]["id"], "approve": True}) != "Done"
        machine.sleep(2)
        machine.screenshot("calculator")
        machine.log(machine.succeed(as_me("aid look Calculator")))
        assert "Assistant" not in machine.succeed(as_me("aid look"))

    with skill("Talk to it"):
        # A loudspeaker that the microphone hears, so it can listen to itself.
        machine.succeed(as_me(
            "pactl load-module module-null-sink sink_name=air && "
            "pactl load-module module-remap-source master=air.monitor source_name=ear && "
            "pactl set-default-sink air && pactl set-default-source ear"
        ))
        request("/listen", "")
        machine.succeed(f"curl -sS -H 'Origin: {PAGE}' -H \"X-Key: $(cat {KEY})\" -d 'What is the capital of France?' {PAGE}/say")
        machine.wait_until_succeeds("pgrep pw-play", timeout=60)
        machine.wait_until_fails("pgrep pw-play", timeout=60)
        heard = request("/heard", "")
        machine.log(f"HEARD {heard}")
        assert "capital of france" in heard.lower(), heard
        machine.fail("ls /run/user/1000/a1990-voice-*")

    with skill("Super+V talks, and it answers aloud"):
        machine.succeed(as_me("lswt --json"))
        machine.send_key("meta_l-v")
        machine.wait_until_succeeds("pgrep pw-record", timeout=60)
        machine.succeed(f"curl -sS -H 'Origin: {PAGE}' -H \"X-Key: $(cat {KEY})\" -d 'What is the capital of France?' {PAGE}/say")
        machine.wait_until_succeeds("pgrep pw-play", timeout=60)
        machine.screenshot("listening")
        machine.wait_until_fails("pgrep pw-play", timeout=60)
        machine.send_key("meta_l-v")
        machine.wait_until_fails("pgrep pw-record", timeout=10)
        machine.wait_until_succeeds("pgrep pw-play", timeout=240)
        machine.screenshot("spoken-answer")
        machine.log(machine.succeed("journalctl _SYSTEMD_USER_UNIT=a1990-assistant.service --no-pager | tail -30"))

    assert not problems, "\n".join(problems)
  '';
}
