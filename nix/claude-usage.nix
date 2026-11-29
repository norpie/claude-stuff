{
  lib,
  rustPlatform,
  sqlite,
}:

let
  root = ../.;
in
rustPlatform.buildRustPackage {
  pname = "claude-usage";
  version = (lib.importTOML ../crates/claude-usage/Cargo.toml).package.version;

  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../crates
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;
  # rusqlite's `bundled` feature still links -lsqlite3 under the nix build.
  buildInputs = [ sqlite ];
  cargoBuildFlags = [
    "-p"
    "claude-usage"
  ];
  cargoTestFlags = [
    "-p"
    "claude-usage"
  ];

  meta = {
    description = "Records Claude plan usage and predicts when each limit runs out";
    mainProgram = "claude-usage";
    license = lib.licenses.mit;
  };
}
