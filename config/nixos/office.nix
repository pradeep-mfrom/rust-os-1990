# LibreOffice is large, so it is not part of the system. Its icon is there from
# the start and downloads it on the first click.
{ config, lib, pkgs, ... }:

let
  open = pkgs.writeShellApplication {
    name = "get-libreoffice";
    runtimeInputs = [ pkgs.zenity config.services.flatpak.package ];
    text = builtins.readFile ./office/open.sh;
  };

  launcher = pkgs.makeDesktopItem {
    # The same name as the real one, which takes its place once installed: apps
    # from the store are looked up before the system's own.
    name = "org.libreoffice.LibreOffice";
    desktopName = "LibreOffice";
    comment = "Documents, spreadsheets and presentations (downloads on first use)";
    exec = "${lib.getExe open} %U";
    icon = "org.libreoffice.LibreOffice";
    categories = [ "Office" ];
    keywords = [ "Word" "Excel" "PowerPoint" "Writer" "Calc" "Impress" ];
    mimeTypes = [
      "application/vnd.oasis.opendocument.text"
      "application/vnd.oasis.opendocument.spreadsheet"
      "application/vnd.oasis.opendocument.presentation"
      "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
      "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
      "application/vnd.openxmlformats-officedocument.presentationml.presentation"
      "application/msword"
      "application/vnd.ms-excel"
      "application/vnd.ms-powerpoint"
      "application/rtf"
    ];
  };
in
{
  environment.systemPackages = [ launcher ];
}
