{
  lib,
  rustPlatform,
  sqlite,
  git,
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
  # The tests run a hub, which reads usage through claude-usage; rusqlite's `bundled` feature still
  # links -lsqlite3 under the nix build.
  buildInputs = [ sqlite ];
  # The git view's tests build repos with the git binary.
  nativeCheckInputs = [ git ];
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
