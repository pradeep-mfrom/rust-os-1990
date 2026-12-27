{
  description = "A1990 Rust-First Local-Only AI OS (MacBook Pro A1990, T2)";

  inputs = {
    # Stable release branch: security fixes without the churn of unstable.
    nixpkgs.url = "https://channels.nixos.org/nixos-26.11/nixexprs.tar.xz";
    # The Apple T2 kernel takes hours to compile, so it is built from its own
    # pinned copy. Everyday updates move `nixpkgs` and leave the kernel alone.
    # The kernel changes only with: nix flake update nixpkgs-kernel nixos-hardware
    nixpkgs-kernel.url = "https://releases.nixos.org/nixos/26.11/nixos-26.11.3468.a70507a5bf7d/nixexprs.tar.xz";
    nixos-hardware = {
      url = "github:NixOS/nixos-hardware/master";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, nixpkgs-kernel, nixos-hardware, ... }:
    let
      system = "x86_64-linux";

      kernelPkgs = nixpkgs-kernel.legacyPackages.${system};
      t2Kernel = kernelPkgs.linuxPackagesFor
        (kernelPkgs.callPackage "${nixos-hardware}/apple/t2/pkgs/linux-t2" { });

      appleModules = [
        nixos-hardware.nixosModules.apple-t2
        { boot.kernelPackages = nixpkgs.lib.mkForce t2Kernel; }
      ];
    in
    {
      nixosConfigurations = {
        # The real MacBook Pro. Needs hardware-configuration.nix (see INSTALL.md).
        a1990 = nixpkgs.lib.nixosSystem {
          inherit system;
          modules = appleModules ++ [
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

        # Every part of the Apple kernel, so GitHub can compile it once and keep it.
        kernel = nixpkgs.legacyPackages.${system}.symlinkJoin {
          name = "a1990-kernel";
          paths = map (output: t2Kernel.kernel.${output}) t2Kernel.kernel.outputs;
        };

        # Installs an app from Flathub in a VM; needs the internet.
        store-test =
          (nixpkgs.legacyPackages.${system}.testers.runNixOSTest ./tests/store.nix).driver;
      };

      # Logs in and opens every everyday app: nix flake check ./config/nixos
      checks.${system}.desktop =
        nixpkgs.legacyPackages.${system}.testers.runNixOSTest ./tests/desktop.nix;
    };
}
