{
  lib,
  rustPlatform,
  sqlite,
  git,
}:

rustPlatform.buildRustPackage {
  pname = "claude-tui";
  version = (lib.importTOML ../crates/claude-tui/Cargo.toml).package.version;

  src = import ./workspace-src.nix {
    inherit lib;
    crates = [
      "agent-codex"
      "agent-pi"
      "claude-tui"
      "claude-hub"
      "claude-transcript"
      "claude-usage"
      "hub-protocol"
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
  # The image and queue tests set process environment variables, which is only safe with one test per
  # process.
  useNextest = true;
  cargoTestFlags = [
    "-p"
    "claude-tui"
  ];

  meta = {
    description = "A terminal view of Claude Code sessions across paired hubs";
    mainProgram = "claude-tui";
  };
}
