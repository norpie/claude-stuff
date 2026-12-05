{
  lib,
  rustPlatform,
}:

let
  root = ../.;
in
rustPlatform.buildRustPackage {
  pname = "claude-tui";
  version = (lib.importTOML ../crates/claude-tui/Cargo.toml).package.version;

  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../crates
    ];
  };

  cargoLock = import ./cargo-lock.nix;
  cargoBuildFlags = [
    "-p"
    "claude-tui"
  ];
  cargoTestFlags = [
    "-p"
    "claude-tui"
  ];

  meta = {
    description = "A terminal view of Claude Code sessions across paired hubs";
    mainProgram = "claude-tui";
  };
}
