{
  lib,
  rustPlatform,
}:

let
  root = ../.;
in
rustPlatform.buildRustPackage {
  pname = "claude-hub";
  version = (lib.importTOML ../crates/claude-hub/Cargo.toml).package.version;

  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../crates
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [
    "-p"
    "claude-hub"
  ];
  cargoTestFlags = [
    "-p"
    "claude-hub"
  ];

  meta = {
    description = "Collects Claude Code sessions on a machine and serves them to paired clients";
    mainProgram = "claude-hub";
  };
}
