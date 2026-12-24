# The workspace's Cargo.lock for every package built from it. The tuidom crates are git
# dependencies, which nix can only vendor with a hash; all five come from one checkout.
# Replace the hash with the one nix reports when the tuidom revision changes.
{
  lockFile = ../Cargo.lock;
  outputHashes = {
    "tuidom-0.1.0" = "sha256-IliVHfK8g4mn+TFR48L0iTCi9Qu/qd3MEHpzoOjGkHw=";
    "tuidom-components-0.1.0" = "sha256-IliVHfK8g4mn+TFR48L0iTCi9Qu/qd3MEHpzoOjGkHw=";
    "tuidom-macros-0.1.0" = "sha256-IliVHfK8g4mn+TFR48L0iTCi9Qu/qd3MEHpzoOjGkHw=";
    "tuidom-ui-0.1.0" = "sha256-IliVHfK8g4mn+TFR48L0iTCi9Qu/qd3MEHpzoOjGkHw=";
    "tuidom-ui-macros-0.1.0" = "sha256-IliVHfK8g4mn+TFR48L0iTCi9Qu/qd3MEHpzoOjGkHw=";
  };
}
