# The offline assistant: a small language model, the privacy filter in front of
# it, and a chat window. Nothing runs until the window opens.
#
#   window ── 127.0.0.1:7799 ── aid chat-server (filter) ── Unix socket ── model
#
# The model runs as `aid` without any network, not even to this machine.
{ lib, pkgs, ... }:

let
  aid = pkgs.callPackage ./aid-package.nix { };

  # Qwen3.5 4B, Apache 2.0. The address names one exact revision and the download
  # is refused if the contents differ.
  model = rec {
    file = "Qwen3.5-4B-Q4_K_M.gguf";
    url = "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/720bb031aae5488eae5d6a78768e6d826662b2ae/${file}";
    sha256 = "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4";
    size = "2.7 GB";
    path = "/models/${file}";
  };

  window = pkgs.stdenvNoCC.mkDerivation {
    name = "assistant-window";
    dontUnpack = true;
    nativeBuildInputs = [ pkgs.wrapGAppsHook4 pkgs.gobject-introspection ];
    buildInputs = [ pkgs.gtk4 pkgs.webkitgtk_6_0 pkgs.glib-networking ];
    installPhase = ''
      mkdir -p $out/bin
      makeWrapper ${lib.getExe pkgs.gjs} $out/bin/assistant-window \
        --add-flags "-m ${./assistant/window.js}"
    '';
  };

  open = pkgs.writeShellApplication {
    name = "assistant";
    runtimeInputs = [ pkgs.zenity window ];
    runtimeEnv = {
      A1990_MODEL = model.path;
      A1990_MODEL_SIZE = model.size;
    };
    text = builtins.readFile ./assistant/open.sh;
  };

  launcher = pkgs.makeDesktopItem {
    name = "org.a1990.Assistant";
    desktopName = "Assistant";
    comment = "Ask an offline language model";
    exec = lib.getExe open;
    icon = "org.a1990.Assistant";
    categories = [ "Utility" ];
  };

  confined = {
    User = "aid";
    Group = "aid";
    NoNewPrivileges = true;
    CapabilityBoundingSet = "";
    ProtectSystem = "strict";
    ProtectHome = true;
    PrivateTmp = true;
    PrivateDevices = true;
    ProtectKernelTunables = true;
    ProtectKernelModules = true;
    ProtectControlGroups = true;
    RestrictNamespaces = true;
    LockPersonality = true;
    SystemCallFilter = [ "@system-service" "~@privileged" ];
    UMask = "0077";
    Restart = "on-failure";
  };
in
{
  environment.systemPackages = [ open launcher ];

  systemd.services.a1990-model-download = {
    description = "Download the assistant's language model";
    wants = [ "network-online.target" ];
    after = [ "network-online.target" ];
    path = [ pkgs.curl ];
    unitConfig.ConditionPathExists = "!${model.path}";
    script = ''
      part=${model.path}.part
      curl --fail --location --silent --show-error --retry 5 --continue-at - --output "$part" ${model.url}
      if ! echo "${model.sha256}  $part" | sha256sum --check --quiet; then
        rm "$part"
        echo "The download is damaged and was deleted." >&2
        exit 1
      fi
      chmod 0644 "$part"
      mv "$part" ${model.path}
    '';
    serviceConfig = {
      Type = "oneshot";
      ProtectSystem = "strict";
      ReadWritePaths = [ "/models" ];
      ProtectHome = true;
      PrivateTmp = true;
      NoNewPrivileges = true;
    };
  };

  systemd.services.a1990-model = {
    description = "Language model for the assistant";
    unitConfig = {
      ConditionPathExists = model.path;
      StopWhenUnneeded = true; # ends with the chat page
    };
    serviceConfig = confined // {
      ExecStart = lib.concatStringsSep " " [
        (lib.getExe' pkgs.llama-cpp "llama-server")
        "--host /run/aid/llama.sock"
        "--model ${model.path}"
        "--ctx-size 8192"
        "--parallel 1"
        "--no-webui"
      ];
      PrivateNetwork = true;
      RestrictAddressFamilies = [ "AF_UNIX" ];
      ReadWritePaths = [ "/run/aid" ];
      MemoryMax = "6G";
    };
  };

  systemd.services.a1990-chat = {
    description = "Chat page and privacy filter for the assistant";
    requires = [ "a1990-model.service" ];
    after = [ "a1990-model.service" ];
    serviceConfig = confined // {
      ExecStart = "${lib.getExe aid} chat-server 127.0.0.1:7799 /run/aid/llama.sock";
      RestrictAddressFamilies = [ "AF_UNIX" "AF_INET" ];
      IPAddressAllow = "localhost";
      IPAddressDeny = "any";
    };
  };

  # Whoever sits at the Mac may start and stop these without a password.
  security.polkit.extraConfig = ''
    polkit.addRule(function(action, subject) {
      var units = ["a1990-model-download.service", "a1990-chat.service"];
      if (action.id == "org.freedesktop.systemd1.manage-units" &&
          units.indexOf(action.lookup("unit")) >= 0 &&
          ["start", "stop"].indexOf(action.lookup("verb")) >= 0 &&
          subject.active && subject.local && subject.isInGroup("wheel")) {
        return polkit.Result.YES;
      }
    });
  '';
}
