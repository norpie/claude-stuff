{
  lib,
  rustPlatform,
  sqlite,
}:

let
  root = ../.;
in
rustPlatform.buildRustPackage {
  pname = "claude-notify";
  version = (lib.importTOML ../crates/claude-notify/Cargo.toml).package.version;

  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../crates
    ];
  };

  cargoLock = import ./cargo-lock.nix;
  # rusqlite's `bundled` feature still links -lsqlite3 under the nix build.
  buildInputs = [ sqlite ];
  cargoBuildFlags = [
    "-p"
    "claude-notify"
  ];
  cargoTestFlags = [
    "-p"
    "claude-notify"
  ];

  meta = {
    description = "Sends Claude Code's notifications and questions to the phone through ntfy";
    mainProgram = "claude-notify";
  };
}
