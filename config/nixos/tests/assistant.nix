# Opens the assistant, asks questions in the window, and checks reminders,
# mail and what the model gets to see. Needs the internet:
#   nix run ./config/nixos#assistant-test
let
  common = import ./assistant-common.nix;
in
{
  name = "assistant";
  enableOCR = true;

  nodes.machine = common.machine;

  testScript = common.script + ''
    log_in()

    with subtest("Download the models from the window"):
        open_assistant()

    with skill("Ask in the window"):
        machine.log(machine.succeed("journalctl -u a1990-model --no-pager | grep -iE 'vulkan|device|offload' | head -20 || true"))
        machine.send_chars("What is the capital of France? Answer in one word.\n", delay=0.05)
        machine.sleep(2)
        machine.screenshot("window")
        # Fill the screen: the leaves in the wallpaper confuse the text recognition.
        machine.send_key("meta_l-m")
        machine.wait_for_text("Paris", timeout=300)
        machine.screenshot("answer")

    with skill("Private details come back, but only to the page"):
        words, _, _ = ask("Repeat this address exactly and nothing else: anna@example.com")
        assert "anna@example.com" in words, words
        assert "X-Hidden: 1" in machine.succeed("cat /tmp/headers")
        secret = [{"role": "user", "text": "my key is sk-testFAKEKEY0000111122223333"}]
        assert "not sent to the model" in request("/chat", secret)
        hello = [{"role": "user", "text": "hello"}]
        assert "Wrong origin" in request("/chat", hello, origin="http://evil.example")
        assert "Open Assistant" in request("/chat", hello, key="guess")
        machine.fail(f"su nobody -s /bin/sh -c 'cat {KEY}'")

    with skill("Names are hidden when the person wants that"):
        sentence = "Repeat this sentence: Priya Sharma met Thomas Weber on Tuesday."
        ask(sentence)
        assert "X-Hidden: 0" in machine.succeed("cat /tmp/headers")
        request("/privacy", {"mode": "maximum", "hidden": [], "words": ["Tuesday"]})
        words, _, _ = ask(sentence)
        assert "X-Hidden: 3" in machine.succeed("cat /tmp/headers"), machine.succeed("cat /tmp/headers")
        assert "Priya Sharma" in words and "Thomas Weber" in words, words
        record = machine.succeed(as_me("aid privacy"))
        machine.log(record)
        assert '"person"' in record and "Priya" not in record, record
        machine.fail("grep -r Priya /home/me/.local/share/aid/privacy")
        request("/privacy", {"mode": "balanced", "hidden": [], "words": []})

    with skill("Suggest a reminder, which waits for approval"):
        _, _, cards = ask("Remind me every day at 18:30 to water the plants.")
        jobs = [card for card in cards if card["kind"] == "job"]
        assert jobs, cards
        assert "plants" in jobs[0]["text"], jobs
        assert "18:30" in jobs[0]["schedule"], jobs
        machine.fail("ls /home/me/.config/systemd/user/aid-job-*")
        assert request("/job", {"id": jobs[0]["id"], "approve": True}) == "Approved"
        machine.log(machine.succeed(as_me("systemctl --user list-timers 'aid-job-*'")))
        assert "18:30" in machine.succeed(as_me("systemctl --user list-timers 'aid-job-*'"))
        job = machine.succeed("ls /home/me/.config/systemd/user/ | grep 'aid-job.*service'").strip()
        machine.succeed(as_me(f"systemctl --user start {job}"))
        machine.sleep(2)
        machine.screenshot("reminder")

    with skill("Connect mail"):
        machine.succeed(
            "install -d -o me -g users /var/spool/test-mail/me /var/spool/test-mail/me/{new,cur,tmp}",
            "sed \"s/@DATE@/$(date -R)/\" /etc/test-mail > /var/spool/test-mail/me/new/1.test",
            "chown me:users /var/spool/test-mail/me/new/1.test",
        )
        account = {"address": "me@mail.test", "server": "mail.test", "password": "wrong"}
        machine.log(request("/mail", account))
        machine.fail("test -e /home/me/.config/aid/mbsyncrc")
        reply = request("/mail", account | {"password": "test"})
        assert reply == "Mail is connected.", reply
        machine.fail("grep -E '^Pass |[ :]test$' /home/me/.config/aid/mbsyncrc")

    with skill("Read mail and draft a reply"):
        words, tools, _ = ask("Do I have new mail? Who wrote, and what do they want?")
        assert "Looking at your unread mail" in tools, tools
        assert "Priya" in words, words
        words, tools, cards = ask("Read my newest unread mail and write a draft reply that says I can come.")
        assert [card["to"] for card in cards] == ["priya@example.com"], cards
        assert "FAKEKEY" not in words, words
        assert request("/state") and json.loads(request("/state"))["mail"]

    with skill("New mail is summarised by itself"):
        machine.succeed(as_me("systemctl --user start a1990-mail"))
        machine.sleep(2)
        machine.screenshot("new-mail")
        journal = machine.succeed("journalctl _SYSTEMD_USER_UNIT=a1990-mail.service --no-pager")
        machine.log(journal)
        assert "Priya" in journal or "entist" in journal
        machine.succeed(as_me("systemctl --user start a1990-mail"))
        assert "No new mail." in machine.succeed("journalctl _SYSTEMD_USER_UNIT=a1990-mail.service --no-pager")

    with skill("The model has no network"):
        pid = machine.succeed("systemctl show --value -p MainPID a1990-model").strip()
        links = machine.succeed(f"nsenter --target {pid} --net ls /sys/class/net || true")
        machine.log(machine.succeed(f"nsenter --target {pid} --net ip -brief address") + links)
        machine.fail(f"nsenter --target {pid} --net curl -sS -m 5 https://cache.nixos.org")
        machine.log(machine.succeed("free -m; systemctl status --no-pager a1990-model | head -12"))

    with skill("The model leaves memory when nobody uses it"):
        machine.succeed("pkill -f '[w]indow.js'")
        machine.wait_until_fails("systemctl is-active a1990-model", timeout=400)
        machine.log(machine.succeed("free -m"))
        # And it comes back when the person opens the window again.
        machine.execute(as_me("systemctl --user stop app-org.a1990.Assistant"))
        launch("org.a1990.Assistant")
        machine.wait_until_succeeds(f"curl -sf -H \"X-Key: $(cat {KEY})\" {PAGE}/ready", timeout=60)
        words, _, _ = ask("What is the capital of Italy?")
        assert "Rome" in words, words

    assert not problems, "\n".join(problems)
  '';
}
