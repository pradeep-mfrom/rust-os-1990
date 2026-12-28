# Keeps the assistant's search up to date with the folders you chose in its
# window. PDFs, scans and office files become text here, without any network.
{ pkgs, ... }:

let
  aid = pkgs.callPackage ./aid-package.nix { };

  # Turns PDFs, scans and office files into text. The package brings the data to
  # read scans in every language, a whole gigabyte; this one reads English.
  lit = pkgs.runCommand "liteparse-english" { } ''
    install -Dm755 ${pkgs.liteparse}/bin/.lit-wrapped $out/libexec/lit
    mkdir $out/bin
    {
      echo "#!${pkgs.runtimeShell}"
      grep "^export PDFIUM_LIB_PATH=" ${pkgs.liteparse}/bin/lit
      echo "export TESSDATA_PREFIX=$out/share/tessdata"
      echo "exec $out/libexec/lit \"\$@\""
    } > $out/bin/lit
    chmod +x $out/bin/lit
    install -Dm444 ${pkgs.tesseract.languages.eng} $out/share/tessdata/eng.traineddata
  '';
in
{
  systemd.user.services.a1990-documents = {
    description = "Read the folders the assistant may search";
    unitConfig = {
      ConditionPathExists = "%h/.config/aid/folders";
      ConditionUser = "!@system";
    };
    path = [ lit ];
    serviceConfig = {
      Type = "oneshot";
      ExecStart = "${aid}/bin/aid documents update";
      NoNewPrivileges = true;
      RestrictAddressFamilies = [ "AF_UNIX" ];
      Nice = 15;
      IOSchedulingClass = "idle";
    };
  };
  systemd.user.timers.a1990-documents = {
    description = "Read the folders the assistant may search regularly";
    wantedBy = [ "timers.target" ];
    timerConfig = {
      OnStartupSec = "5min";
      OnUnitInactiveSec = "30min";
    };
  };
}
