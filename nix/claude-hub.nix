{
  lib,
  rustPlatform,
  sqlite,
  git,
}:

rustPlatform.buildRustPackage {
  pname = "claude-hub";
  version = (lib.importTOML ../crates/claude-hub/Cargo.toml).package.version;

  src = import ./workspace-src.nix {
    inherit lib;
    crates = [
      "agent-codex"
      "agent-pi"
      "claude-hub"
      "claude-usage"
      "hub-protocol"
    ];
  };

  cargoLock = import ./cargo-lock.nix;
  # The usage figures come through the claude-usage library; rusqlite's `bundled` feature still
  # links -lsqlite3 under the nix build.
  buildInputs = [ sqlite ];
  # The git reader's tests build repos with the git binary.
  nativeCheckInputs = [ git ];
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
