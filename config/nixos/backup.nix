# Encrypted backups to a USB drive, a network folder or a cloud account, with the
# "Backups" app. It keeps backing up on its own once you pick a place and turn on
# "Back up automatically".
{ pkgs, ... }:

{
  environment.systemPackages = [ pkgs.deja-dup ];

  # The app keeps the backup password in the login keyring.
  services.gnome.gnome-keyring.enable = true;
  # Lets it find USB drives and network folders.
  services.gvfs.enable = true;

  programs.dconf = {
    enable = true;
    profiles.user.databases = [
      {
        settings."org/gnome/deja-dup" = {
          periodic-period = pkgs.lib.gvariant.mkInt32 1; # daily instead of weekly
          delete-after = pkgs.lib.gvariant.mkInt32 182; # keep about six months
          exclude-list = [
            "$TRASH"
            "$DOWNLOAD"
            "$HOME/.cache"
            "$HOME/.local/share/containers"
          ];
        };
      }
    ];
  };
}
