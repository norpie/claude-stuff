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
        # The Android SDK is unfree and its licence must be accepted, so this shell imports nixpkgs
        # again with both allowed rather than allowing them for everything.
        android = import ./nix/android-shell.nix {
          pkgs = import nixpkgs {
            inherit (pkgs.stdenv.hostPlatform) system;
            overlays = [ rust-overlay.overlays.default ];
            config = {
              allowUnfree = true;
              android_sdk.accept_license = true;
            };
          };
          rustToolchain = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
        };

        default = pkgs.mkShell {
          packages = [
            (pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml)
            pkgs.cargo-nextest
            pkgs.nodejs
            pkgs.pkg-config
          ];
          # What Tauri (claude-usage-app) builds and runs against on Linux.
          buildInputs = pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
            pkgs.webkitgtk_4_1
            pkgs.gtk3
            pkgs.libsoup_3
            pkgs.glib
            pkgs.cairo
            pkgs.pango
            pkgs.gdk-pixbuf
            pkgs.atk
            pkgs.openssl
            pkgs.librsvg
          ];
          shellHook = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
            export XDG_DATA_DIRS="${pkgs.gsettings-desktop-schemas}/share/gsettings-schemas/${pkgs.gsettings-desktop-schemas.name}:${pkgs.gtk3}/share/gsettings-schemas/${pkgs.gtk3.name}''${XDG_DATA_DIRS:+:$XDG_DATA_DIRS}"
          '';
        };
      });

      packages = forAllSystems (
        pkgs:
        rec {
          claude-usage = pkgs.callPackage ./nix/claude-usage.nix { };
          claude-notify = pkgs.callPackage ./nix/claude-notify.nix { };
          claude-hub = pkgs.callPackage ./nix/claude-hub.nix { };
          claude-workflow = pkgs.callPackage ./nix/claude-workflow.nix {
            revision = self.rev or self.dirtyRev or "none";
          };
          claude-tui = pkgs.callPackage ./nix/claude-tui.nix { };
          default = claude-usage;
        }
        # The patches' fragments and counts are checked against the x86_64-linux binary only.
        // nixpkgs.lib.optionalAttrs (pkgs.stdenv.hostPlatform.system == "x86_64-linux") {
          claude-code-patched =
            let
              # Claude Code is unfree; allow it and the patched build, nothing else.
              unfreePkgs = import nixpkgs {
                inherit (pkgs.stdenv.hostPlatform) system;
                config.allowUnfreePredicate =
                  pkg:
                  builtins.elem (nixpkgs.lib.getName pkg) [
                    "claude-code"
                    "claude-code-patched"
                  ];
              };
            in
            unfreePkgs.callPackage ./nix/claude-code-patched.nix { };
        }
      );

      homeManagerModules = rec {
        claude-usage = import ./nix/home-manager.nix self;
        claude-notify = import ./nix/home-manager-notify.nix self;
        claude-hub = import ./nix/home-manager-hub.nix self;
        claude-workflow = import ./nix/home-manager-workflow.nix self;
        claude-tui = import ./nix/home-manager-tui.nix self;
        default = {
          imports = [
            claude-usage
            claude-notify
            claude-hub
            claude-workflow
            claude-tui
          ];
        };
      };

      checks = forAllSystems (
        pkgs:
        {
          inherit (self.packages.${pkgs.stdenv.hostPlatform.system})
            claude-usage
            claude-notify
            claude-hub
            claude-workflow
            claude-tui
            ;
        }
        // import ./nix/module-checks.nix { inherit pkgs self; }
      );

      formatter = forAllSystems (pkgs: pkgs.nixfmt-rfc-style);
    };
}
