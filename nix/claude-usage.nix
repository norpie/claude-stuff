{
  lib,
  stdenv,
  rustPlatform,
  sqlite,
  pkg-config,
  wrapGAppsHook3,
  webkitgtk_4_1,
  gtk3,
  libsoup_3,
  glib,
  cairo,
  pango,
  gdk-pixbuf,
  atk,
  openssl,
  librsvg,
  gsettings-desktop-schemas,
}:

let
  root = ../.;
  # The window app (Tauri on webkitgtk) is built on Linux only; elsewhere the package is the daemon alone.
  withApp = stdenv.hostPlatform.isLinux;
  crates = [ "claude-usage" ] ++ lib.optional withApp "claude-usage-app";
  packageFlags = lib.concatMap (c: [
    "-p"
    c
  ]) crates;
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

  cargoLock = import ./cargo-lock.nix;

  nativeBuildInputs = lib.optionals withApp [
    pkg-config
    wrapGAppsHook3
  ];
  # rusqlite's `bundled` feature still links -lsqlite3 under the nix build.
  buildInputs = [
    sqlite
  ]
  ++ lib.optionals withApp [
    webkitgtk_4_1
    gtk3
    libsoup_3
    glib
    cairo
    pango
    gdk-pixbuf
    atk
    openssl
    librsvg
    gsettings-desktop-schemas
  ];

  cargoBuildFlags = packageFlags;
  cargoTestFlags = packageFlags;

  # Only the app gets the GTK wrapper (schemas, GIO modules, pixbuf loaders); the daemon runs as a systemd
  # service and needs none of it.
  dontWrapGApps = true;
  postFixup = lib.optionalString withApp ''
    wrapGApp $out/bin/claude-usage-app
  '';

  meta = {
    description = "Records Claude plan usage and predicts when each limit runs out";
    mainProgram = "claude-usage";
  };
}
