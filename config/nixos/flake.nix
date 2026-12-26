{
  description = "A1990 Rust-First Local-Only AI OS (MacBook Pro A1990, T2)";

  inputs = {
    # Stable release branch: security fixes without the churn of unstable.
    nixpkgs.url = "https://channels.nixos.org/nixos-26.11/nixexprs.tar.xz";
    nixos-hardware = {
      url = "github:NixOS/nixos-hardware/master";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, nixos-hardware, ... }:
    let
      system = "x86_64-linux";
    in
    {
      nixosConfigurations = {
        # The real MacBook Pro. Needs hardware-configuration.nix (see INSTALL.md).
        a1990 = nixpkgs.lib.nixosSystem {
          inherit system;
          modules = [
            nixos-hardware.nixosModules.apple-t2
            ./configuration.nix
            ./a1990.nix
          ];
        };

        # The same desktop in a throwaway virtual machine, no Mac needed.
        vm = nixpkgs.lib.nixosSystem {
          inherit system;
          modules = [
            ./configuration.nix
            ./vm.nix
          ];
        };
      };

      packages.${system} = {
        aid = nixpkgs.legacyPackages.${system}.callPackage ./aid-package.nix { };
        vm = self.nixosConfigurations.vm.config.system.build.vm;
        default = self.packages.${system}.vm;

        # Installs an app from Flathub in a VM; needs the internet.
        store-test =
          (nixpkgs.legacyPackages.${system}.testers.runNixOSTest ./tests/store.nix).driver;
      };

      # Logs in and opens every everyday app: nix flake check ./config/nixos
      checks.${system}.desktop =
        nixpkgs.legacyPackages.${system}.testers.runNixOSTest ./tests/desktop.nix;
    };
}
