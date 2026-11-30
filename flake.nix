{
  description = "Rust workspace";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
      ...
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];
      forAllSystems =
        f:
        nixpkgs.lib.genAttrs systems (
          system:
          f (
            import nixpkgs {
              inherit system;
              overlays = [ rust-overlay.overlays.default ];
            }
          )
        );
    in
    {
      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          packages = [
            (pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml)
            pkgs.cargo-nextest
            pkgs.pkg-config
          ];
        };
      });

      packages = forAllSystems (pkgs: rec {
        claude-usage = pkgs.callPackage ./nix/claude-usage.nix { };
        claude-notify = pkgs.callPackage ./nix/claude-notify.nix { };
        default = claude-usage;
      });

      homeManagerModules = rec {
        claude-usage = import ./nix/home-manager.nix self;
        claude-notify = import ./nix/home-manager-notify.nix self;
        default = {
          imports = [
            claude-usage
            claude-notify
          ];
        };
      };

      checks = forAllSystems (
        pkgs:
        {
          inherit (self.packages.${pkgs.stdenv.hostPlatform.system}) claude-usage claude-notify;
        }
        // import ./nix/module-checks.nix { inherit pkgs self; }
      );

      formatter = forAllSystems (pkgs: pkgs.nixfmt-rfc-style);
    };
}
