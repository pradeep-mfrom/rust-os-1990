# The account used in virtual machines only.
{
  users.users.me = {
    isNormalUser = true;
    initialPassword = "test";
    extraGroups = import ../user-groups.nix;
  };
}
