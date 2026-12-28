# The offline assistant: a small language model, the privacy filter in front of
# it, and a chat window.
#
#   window ── 127.0.0.1:7799 ── aid chat-server ── /run/a1990-model.sock ── model
#             (with a key)      your account,                               user `aid`,
#                               filter and tools                            no network
#
# The model is loaded when something connects and leaves memory, and the Radeon,
# three minutes after the last use.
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

  embedder.path = "/models/embedder.gguf";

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

  # A model behind a door: the first connection to `socket` loads the model, and
  # the door closes again once nobody has used it for three minutes. Only then
  # does the model leave memory.
  modelService = { name, description, socket, file, run, extra ? { } }: {
    sockets."${name}-door" = {
      description = "Way to: ${description}";
      wantedBy = [ "sockets.target" ];
      socketConfig = {
        ListenStream = socket;
        SocketGroup = "wheel";
        SocketMode = "0660";
      };
    };
    services."${name}-door" = {
      description = "Way to: ${description}";
      requires = [ "${name}.service" ];
      after = [ "${name}.service" ];
      serviceConfig = confined // {
        ExecStart = "${pkgs.systemd}/lib/systemd/systemd-socket-proxyd --exit-idle-time=3min /run/aid/${name}.sock";
        Restart = "no";
        PrivateNetwork = true;
        RestrictAddressFamilies = [ "AF_UNIX" ];
      };
    };
    services.${name} = {
      inherit description;
      unitConfig = {
        ConditionPathExists = file;
        StopWhenUnneeded = true; # ends with the door
      };
      environment.XDG_CACHE_HOME = "/run/aid/cache"; # in memory
      serviceConfig = lib.recursiveUpdate (confined // {
        ExecStart = lib.getExe (pkgs.writeShellApplication {
          inherit name;
          runtimeInputs = [ pkgs.llama-cpp-vulkan ];
          text = run "/run/aid/${name}.sock";
        });
        PrivateNetwork = true;
        RestrictAddressFamilies = [ "AF_UNIX" ];
        ReadWritePaths = [ "/run/aid" ];
        MemoryMax = "6G";
      }) extra;
    };
  };
in
{
  environment.systemPackages = [ open launcher ];

  imports = [
    { systemd = modelService {
      name = "a1990-model";
      description = "Language model for the assistant";
      socket = "/run/a1990-model.sock";
      file = model.path;
      run = socket: ''
        # Only the Radeon's driver, so the model never lands on the Intel GPU or a
        # software renderer. Without a Radeon it runs on the processor.
        export VK_DRIVER_FILES=/run/opengl-driver/share/vulkan/icd.d/radeon_icd.x86_64.json
        gpu=()
        for supply in /sys/class/power_supply/*/online; do
          # On battery the Radeon stays asleep, because it draws a lot of power.
          if [ -e "$supply" ] && [ "$(cat "$supply")" = 0 ]; then gpu=(--device none); fi
        done
        exec llama-server --host ${socket} --model ${model.path} \
          --ctx-size 8192 --parallel 1 --no-ui --jinja "''${gpu[@]}"
      '';
      # The graphics cards and nothing else.
      extra = {
        PrivateDevices = false;
        DevicePolicy = "closed";
        DeviceAllow = [ "char-drm rw" ];
        SupplementaryGroups = [ "render" "video" ];
      };
    }; }
    { systemd = modelService {
      name = "a1990-embed";
      description = "Search by meaning for the assistant";
      socket = "/run/a1990-embed.sock";
      file = embedder.path;
      run = socket: ''
        exec llama-server --host ${socket} --model ${embedder.path} \
          --embeddings --pooling mean --ctx-size 2048 --batch-size 2048 --ubatch-size 2048 \
          --parallel 4 --threads 4 --device none --no-ui
      '';
      extra.MemoryMax = "1G";
    }; }
  ];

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

  # Runs as you, because it reads your mail and writes your reminders.
  systemd.user.services.a1990-assistant = {
    description = "Chat page, privacy filter and tools for the assistant";
    path = [ "/run/current-system/sw" ];
    serviceConfig = {
      ExecStart = "${lib.getExe aid} chat-server 127.0.0.1:7799 /run/a1990-model.sock %t/a1990-assistant.key";
      NoNewPrivileges = true;
      RestrictAddressFamilies = [ "AF_UNIX" "AF_INET" "AF_INET6" ];
      UMask = "0077";
    };
  };

  # Whoever sits at the Mac may start the download without a password.
  security.polkit.extraConfig = ''
    polkit.addRule(function(action, subject) {
      if (action.id == "org.freedesktop.systemd1.manage-units" &&
          action.lookup("unit") == "a1990-model-download.service" &&
          action.lookup("verb") == "start" &&
          subject.active && subject.local && subject.isInGroup("wheel")) {
        return polkit.Result.YES;
      }
    });
  '';
}
