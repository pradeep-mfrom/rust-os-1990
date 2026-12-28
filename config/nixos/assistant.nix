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

  # The pinned list of model files, which `aid models` downloads from.
  models = (lib.importTOML ../../models.toml).models;
  path = role: "/models/${(lib.findFirst (model: model.role == role) null models).file}";
  lean = lib.filter (model: model.profile == "lean") models;
  size = lib.foldl' (sum: model: sum + model.size) 0 lean;

  # Only for sound we recorded ourselves, so without the video tools.
  whisper = pkgs.whisper-cpp.override {
    withFFmpegSupport = false;
    withSDL = false;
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
    runtimeInputs = [ pkgs.glib.bin pkgs.zenity window ];
    runtimeEnv = {
      # The download is complete when every file is there.
      A1990_MODELS = lib.concatMapStringsSep " " (model: "/models/${model.file}") lean;
      A1990_MODELS_SIZE = "${toString (size / 1000000000)}.${toString (lib.mod (size / 100000000) 10)} GB";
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

  # Super+V talks to the assistant. Settings lists it with the other shortcuts.
  shortcut = pkgs.writeTextDir "share/cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom" ''
    {
        (modifiers: [Super], key: "v", description: Some("Talk to the assistant")): Spawn("assistant --talk"),
    }
  '';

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
  modelService = { name, description, socket, file, run, unit ? { }, extra ? { } }: {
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
      } // unit;
      environment.XDG_CACHE_HOME = "/run/aid/cache"; # in memory
      serviceConfig = lib.recursiveUpdate (confined // {
        ExecStart = lib.getExe (pkgs.writeShellApplication {
          inherit name;
          runtimeInputs = [ pkgs.llama-cpp-vulkan ];
          text = run "/run/aid/${name}.sock";
        });
        # The last run leaves its socket behind, and would then be in the way.
        ExecStartPre = "${pkgs.coreutils}/bin/rm -f /run/aid/${name}.sock";
        # The door opens once somebody listens behind it.
        ExecStartPost = "${pkgs.bash}/bin/sh -c 'until [ -S /run/aid/${name}.sock ]; do ${pkgs.coreutils}/bin/sleep 0.05; done'";
        PrivateNetwork = true;
        RestrictAddressFamilies = [ "AF_UNIX" ];
        ReadWritePaths = [ "/run/aid" ];
        MemoryMax = "6G";
      }) extra;
    };
  };

  languageModel = { name, description, role, unit ? { }, extra ? { } }: modelService {
    inherit name description unit;
    socket = "/run/${name}.sock";
    file = path role;
    run = socket: ''
      # Only the Radeon's driver, so the model never lands on the Intel GPU or a
      # software renderer. Without a Radeon it runs on the processor.
      export VK_DRIVER_FILES=/run/opengl-driver/share/vulkan/icd.d/radeon_icd.x86_64.json
      gpu=()
      for supply in /sys/class/power_supply/*/online; do
        # On battery the Radeon stays asleep, because it draws a lot of power.
        if [ -e "$supply" ] && [ "$(cat "$supply")" = 0 ]; then gpu=(--device none); fi
      done
      exec llama-server --host ${socket} --model ${path role} \
        --ctx-size 8192 --parallel 1 --no-ui --jinja "''${gpu[@]}"
    '';
    # The graphics cards and nothing else.
    extra = {
      PrivateDevices = false;
      DevicePolicy = "closed";
      DeviceAllow = [ "char-drm rw" ];
      SupplementaryGroups = [ "render" "video" ];
    } // extra;
  };
in
{
  environment.systemPackages = [ open launcher shortcut ];

  imports = [
    { systemd = languageModel {
      name = "a1990-model";
      description = "Language model for the assistant";
      role = "chat";
    }; }
    # Only for those who ran: sudo aid models fetch --profile full
    { systemd = languageModel {
      name = "a1990-model-large";
      description = "Larger language model for the assistant";
      role = "chat-large";
      # There is memory for one of them at a time.
      unit.Conflicts = "a1990-model.service";
      extra.MemoryMax = "9G";
    }; }
    { systemd = modelService {
      name = "a1990-embed";
      description = "Search by meaning for the assistant";
      socket = "/run/a1990-embed.sock";
      file = path "embedder";
      run = socket: ''
        exec llama-server --host ${socket} --model ${path "embedder"} \
          --embeddings --pooling mean --ctx-size 2048 --batch-size 2048 --ubatch-size 2048 \
          --parallel 4 --threads 4 --device none --no-ui
      '';
      extra.MemoryMax = "1G";
    }; }
  ];

  # Files that are already there are skipped, so this also completes an old set.
  systemd.services.a1990-model-download = {
    description = "Download the assistant's models";
    wants = [ "network-online.target" ];
    after = [ "network-online.target" ];
    path = [ pkgs.curl pkgs.gnutar pkgs.bzip2 ];
    script = "exec ${lib.getExe aid} models fetch --profile lean";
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
    path = [
      "/run/current-system/sw"
      pkgs.pipewire # the microphone and the loudspeaker
      whisper
      pkgs.sherpa-onnx
    ];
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
