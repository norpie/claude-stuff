# `nix develop .#android`: what `crates/claude-app` needs to build its Android APK. `pkgs` must come
# with `config.android_sdk.accept_license = true` and `allowUnfree` (the SDK is unfree).
{ pkgs, rustToolchain }:
let
  # The versions the build asks for: Gradle can't install missing components into the read-only
  # store, so these must match. The app (gen/android, from the Tauri CLI's template) compiles
  # against 37, the `tauri-android` library inside the tauri crate against 36.
  platformVersions = [
    "36"
    "37.0"
  ];
  buildToolsVersion = "36.0.0";
  ndkVersion = "29.0.14206865";

  android = pkgs.androidenv.composeAndroidPackages {
    inherit platformVersions;
    buildToolsVersions = [ buildToolsVersion ];
    includeNDK = true;
    ndkVersions = [ ndkVersion ];
    includeEmulator = false;
    includeSystemImages = false;
    includeSources = false;
    includeCmake = false;
  };
  sdk = "${android.androidsdk}/libexec/android-sdk";
  jdk = pkgs.jdk21;

  # `cargo tauri android init` wants all four and calls rustup (absent here) for any missing.
  rust = rustToolchain.override {
    targets = [
      "aarch64-linux-android"
      "armv7-linux-androideabi"
      "i686-linux-android"
      "x86_64-linux-android"
    ];
  };

  scripts = pkgs.callPackage ./android-scripts.nix {
    inherit buildToolsVersion;
  };
in
pkgs.mkShell {
  packages = [
    rust
    pkgs.cargo-tauri
    android.androidsdk
    android.platform-tools
    jdk
    scripts
  ];

  ANDROID_HOME = sdk;
  ANDROID_SDK_ROOT = sdk;
  NDK_HOME = "${sdk}/ndk/${ndkVersion}";
  JAVA_HOME = jdk.home;
  # Gradle fetches aapt2 from Maven as a generic Linux binary, which doesn't run on NixOS; the SDK's
  # own runs.
  # Dictation's speech recognizer: sherpa-onnx has no Android artifact on a Maven repository, so its
  # release AAR (onnxruntime linked in statically) is pinned here; the Gradle build reads this path.
  SHERPA_ONNX_AAR = pkgs.fetchurl {
    url = "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.4/sherpa-onnx-static-link-onnxruntime-2.0.4.aar";
    hash = "sha256-CopzOu7E2ijwoiN1YG7hx9i5xxJbq9cHqaDU46OXUIc=";
  };
  GRADLE_OPTS ="-Dorg.gradle.project.android.aapt2FromMavenOverride=${sdk}/build-tools/${buildToolsVersion}/aapt2";
}
