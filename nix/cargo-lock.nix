# The workspace's Cargo.lock for every package built from it. The tuidom crates are git
# dependencies, which nix can only vendor with a hash; all five come from one checkout.
# Replace the hash with the one nix reports when the tuidom revision changes.
{
  lockFile = ../Cargo.lock;
  outputHashes = {
    "tuidom-0.1.0" = "sha256-qF3arXqQ3d4S7IHx4LpWSfoF2tykg9uMBKmDTCH7MLc=";
    "tuidom-components-0.1.0" = "sha256-qF3arXqQ3d4S7IHx4LpWSfoF2tykg9uMBKmDTCH7MLc=";
    "tuidom-macros-0.1.0" = "sha256-qF3arXqQ3d4S7IHx4LpWSfoF2tykg9uMBKmDTCH7MLc=";
    "tuidom-ui-0.1.0" = "sha256-qF3arXqQ3d4S7IHx4LpWSfoF2tykg9uMBKmDTCH7MLc=";
    "tuidom-ui-macros-0.1.0" = "sha256-qF3arXqQ3d4S7IHx4LpWSfoF2tykg9uMBKmDTCH7MLc=";
  };
}
