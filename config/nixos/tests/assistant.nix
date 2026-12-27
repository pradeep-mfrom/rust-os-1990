# Opens the assistant for the first time: downloads the model, asks a question in
# the window and checks what the model gets to see. Needs the internet:
#   nix run ./config/nixos#assistant-test
{ lib, ... }:
let
  session = import ./session.nix;
in
{
  name = "assistant";
  enableOCR = true;

  nodes.machine = {
    imports = [ session.machine ];
    virtualisation.memorySize = lib.mkForce 9216;
    virtualisation.diskSize = lib.mkForce 14336;
  };

  testScript = session.script + ''
    def ask(question, origin="http://127.0.0.1:7799"):
        return machine.execute(
            f"printf %s {shlex.quote('u' + question)} | curl -sS -m 600 -D /tmp/headers -H 'Origin: {origin}' "
            "--data-binary @- http://127.0.0.1:7799/chat"
        )[1]

    log_in()

    with subtest("Download the model from the window"):
        launch("org.a1990.Assistant")
        machine.wait_for_text("Download", timeout=120)
        machine.screenshot("first-start")
        machine.send_key("ret")
        machine.wait_until_succeeds("test -f /models/Qwen3.5-4B-Q4_K_M.gguf", timeout=1500)

    with subtest("Ask in the window"):
        machine.wait_until_succeeds("curl -sf http://127.0.0.1:7799/ready", timeout=300)
        machine.sleep(5)
        machine.send_chars("What is the capital of France? Answer in one word.\n", delay=0.05)
        machine.sleep(2)
        machine.screenshot("window")
        # Fill the screen: the leaves in the wallpaper confuse the text recognition.
        machine.send_key("meta_l-m")
        machine.wait_for_text("Paris", timeout=300)
        machine.screenshot("answer")

    with subtest("Private details come back, but only to the page"):
        answer = ask("Repeat this address exactly and nothing else: anna@example.com")
        machine.log(answer)
        assert "anna@example.com" in answer, answer
        assert "X-Hidden: 1" in machine.succeed("cat /tmp/headers")
        assert "not sent to the model" in ask("my key is sk-testFAKEKEY0000111122223333")
        assert "Wrong origin" in ask("hello", origin="http://evil.example")

    with subtest("The model has no network"):
        pid = machine.succeed("systemctl show --value -p MainPID a1990-model").strip()
        links = machine.succeed(f"nsenter --target {pid} --net ls /sys/class/net || true")
        machine.log(machine.succeed(f"nsenter --target {pid} --net ip -brief address") + links)
        machine.fail(f"nsenter --target {pid} --net curl -sS -m 5 https://cache.nixos.org")
        machine.log(machine.succeed("free -m; systemctl status --no-pager a1990-model | head -12"))

    with subtest("Closing the window frees the memory"):
        machine.succeed("pkill -f '[w]indow.js'")
        machine.wait_until_fails("systemctl is-active a1990-model", timeout=60)
  '';
}
