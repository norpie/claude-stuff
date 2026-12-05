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

  cargoLock = {
    lockFile = ../Cargo.lock;
    # Filled in from the hash nix reports when the tuidom revision changes.
    outputHashes = {
      "tuidom-ui-macros-0.1.0" = "sha256-QKnCnt9iVGIcfHr7PQjZjzRQfvaVqtR8NLe0ACo4jwg=";
      "tuidom-ui-0.1.0" = "sha256-QKnCnt9iVGIcfHr7PQjZjzRQfvaVqtR8NLe0ACo4jwg=";
      "tuidom-macros-0.1.0" = "sha256-QKnCnt9iVGIcfHr7PQjZjzRQfvaVqtR8NLe0ACo4jwg=";
      "tuidom-components-0.1.0" = "sha256-QKnCnt9iVGIcfHr7PQjZjzRQfvaVqtR8NLe0ACo4jwg=";
      "tuidom-0.1.0" = "sha256-QKnCnt9iVGIcfHr7PQjZjzRQfvaVqtR8NLe0ACo4jwg=";
    };
  };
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
