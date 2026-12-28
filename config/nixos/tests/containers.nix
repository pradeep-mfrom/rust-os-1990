# Runs containers with the `docker` commands, and checks that nobody outside can
# reach them. Needs the internet: nix run ./config/nixos#containers-test
{ lib, ... }:
let
  session = import ./session.nix;
  image = "public.ecr.aws/docker/library/busybox:stable";
in
{
  name = "containers";

  nodes.machine = {
    imports = [ session.machine ];
    # Containers need no screen; this test logs in as text.
    services.displayManager.enable = lib.mkForce false;
    environment.etc."compose-test/compose.yml".text = ''
      services:
        web:
          image: ${image}
          command: sh -c "echo made by web > /index.html && httpd -f -p 80 -h /"
          ports: ["8080:80"]
        reader:
          image: ${image}
          command: sh -c "sleep 3; wget -qO- http://web/"
          depends_on: [web]
    '';
  };

  # Another computer on the same network.
  nodes.neighbour = { pkgs, ... }: {
    environment.systemPackages = [ pkgs.curl ];
  };

  testScript = ''
    start_all()
    machine.wait_for_unit("kiri.service")
    machine.wait_for_unit("network-online.target")
    neighbour.wait_for_unit("multi-user.target")


    def as_me(command):
        return f"su - me -c '{command}'"


    with subtest("Use the docker commands without a password"):
        machine.log(machine.succeed(as_me("docker version && docker ps && docker compose version && docker buildx version")))
        machine.fail("su nobody -s /bin/sh -c 'docker -H unix:///run/kiri/docker.sock ps'")

    with subtest("Run a container"):
        machine.succeed(as_me("docker pull ${image}"), timeout=300)
        assert "hello" in machine.succeed(as_me("docker run --rm ${image} echo hello"))
        reply = machine.succeed(as_me("docker run --rm ${image} wget -qO- http://example.com"))
        assert "Example Domain" in reply, reply

    with subtest("Build an image"):
        machine.succeed(as_me("mkdir -p app && printf \"FROM ${image}\\nRUN echo built > /made\\nCMD cat /made\\n\" > app/Dockerfile"))
        machine.log(machine.succeed(as_me("docker build -t mine app 2>&1"), timeout=600))
        assert "built" in machine.succeed(as_me("docker run --rm mine"))

    with subtest("Compose, with a port for this Mac only"):
        machine.succeed(as_me("cd /etc/compose-test && docker compose up -d 2>&1"), timeout=300)
        machine.wait_until_succeeds("curl -sf http://127.0.0.1:8080 | grep 'made by web'", timeout=60)
        machine.wait_until_succeeds(as_me("cd /etc/compose-test && docker compose logs reader | grep \"made by web\""), timeout=60)
        neighbour.succeed("ping -c 1 machine")
        neighbour.fail("curl -sS -m 5 http://machine:8080")
        machine.succeed(as_me("cd /etc/compose-test && docker compose down 2>&1"))

    with subtest("Nothing can be shared with the internet"):
        answer = machine.fail(as_me("kiri share 3000 2>&1"))
        assert "turned off" in answer, answer

    with subtest("Podman runs containers without administrator rights"):
        assert "hello" in machine.succeed(as_me("podman run --rm ${image} echo hello"), timeout=300)

    machine.sleep(5)
    machine.log("Memory: " + machine.succeed("systemctl show kiri -p MemoryCurrent; grep VmRSS /proc/$(systemctl show --value -p MainPID kiri)/status"))
  '';
}
