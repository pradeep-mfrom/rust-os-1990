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

      # The packages with our changes; the tests take theirs from here.
      motion = import ./motion/overlay.nix;
      pkgs = nixpkgs.legacyPackages.${system}.extend motion;

      kernelPkgs = nixpkgs-kernel.legacyPackages.${system};
      t2Kernel = kernelPkgs.linuxPackagesFor
        (kernelPkgs.callPackage "${nixos-hardware}/apple/t2/pkgs/linux-t2" { });

      apple = mac { boot.kernelPackages = nixpkgs.lib.mkForce t2Kernel; };

      # The Mac's system on the disk and on the USB stick, for a given kernel.
      mac = kernel:
        let
          build = module: nixpkgs.lib.nixosSystem {
            inherit system;
            specialArgs = {
              inherit nixos-hardware;
              installedSystem = installed.config.system.build.toplevel;
            };
            modules = [
              nixos-hardware.nixosModules.apple-t2
              kernel
              { nixpkgs.overlays = [ motion ]; }
              ./configuration.nix
              ./a1990.nix
              module
            ];
          };
          installed = build ./installed.nix;
        in
        {
          inherit installed;
          usb = build ./usb.nix;
        };
    in
    {
      nixosConfigurations = {
        # The real MacBook Pro, as the installer puts it on the disk.
        a1990 = apple.installed;

        # The USB stick: the same desktop without installing, plus the installer.
        usb = apple.usb;

        # The same desktop in a throwaway virtual machine, no Mac needed.
        vm = nixpkgs.lib.nixosSystem {
          inherit system;
          modules = [
            { nixpkgs.overlays = [ motion ]; }
            ./configuration.nix
            ./vm.nix
          ];
        };
      };

      packages.${system} = {
        aid = nixpkgs.legacyPackages.${system}.callPackage ./aid-package.nix { };
        vm = self.nixosConfigurations.vm.config.system.build.vm;
        default = self.packages.${system}.vm;
        usb = self.nixosConfigurations.usb.config.system.build.isoImage;

        # The same stick with the ordinary Linux kernel, for trying out changes in
        # a virtual machine without compiling the Apple one.
        usb-quick = (mac {
          boot.kernelPackages = nixpkgs.lib.mkForce
            nixpkgs.legacyPackages.${system}.linuxPackages;
          boot.initrd.allowMissingModules = true;
        }).usb.config.system.build.isoImage;

        # Starts an image, installs from it and starts the result, in a VM.
        usb-test = nixpkgs.legacyPackages.${system}.callPackage ./tests/usb.nix { };

        # Every part of the Apple kernel, so GitHub can compile it once and keep it.
        kernel = nixpkgs.legacyPackages.${system}.symlinkJoin {
          name = "a1990-kernel";
          paths = map (output: t2Kernel.kernel.${output}) t2Kernel.kernel.outputs;
        };

        # The window manager with our motion, so GitHub compiles it once as well.
        window-manager = pkgs.cosmic-comp;

        # Installs an app from Flathub in a VM; needs the internet.
        store-test =
          (pkgs.testers.runNixOSTest ./tests/store.nix).driver;

        # Downloads the assistant's model in a VM and talks to it; needs the internet.
        assistant-test =
          (pkgs.testers.runNixOSTest ./tests/assistant.nix).driver;
      };

      checks.${system} = {
        # Logs in and opens every everyday app: nix flake check ./config/nixos
        desktop = pkgs.testers.runNixOSTest ./tests/desktop.nix;

        # Pictures of the look, and a check that new accounts get it.
        look = pkgs.testers.runNixOSTest ./tests/look.nix;

        # Windows share the screen and move to their places.
        motion = pkgs.testers.runNixOSTest ./tests/motion.nix;

        # Locks the screen, sleeps and unlocks it again.
        lock = pkgs.testers.runNixOSTest ./tests/lock.nix;
      };
    };
}
