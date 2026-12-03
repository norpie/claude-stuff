# The commands of `nix develop .#android`: `claude-app-apk` builds and signs the APK,
# `claude-app-install` puts it on the phone attached to adb and starts it.
{
  writeShellApplication,
  symlinkJoin,
  buildToolsVersion,
}:
let
  common = ''
    root=$(git rev-parse --show-toplevel)
    apk="$root/target/claude-app.apk"
  '';

  apk = writeShellApplication {
    name = "claude-app-apk";
    text = ''
      ${common}
      : "''${ANDROID_HOME:?run this inside nix develop .#android}"
      tools="$ANDROID_HOME/build-tools/${buildToolsVersion}"

      # The key stays outside the repo. Made on first use; keep it, since a phone only takes an
      # update signed with the key it was installed with.
      keystore=''${CLAUDE_APP_KEYSTORE:-''${XDG_DATA_HOME:-$HOME/.local/share}/claude-app/release.jks}
      pass=''${CLAUDE_APP_KEYSTORE_PASS:-''${keystore%.jks}.pass}
      if [ ! -f "$keystore" ]; then
        (
          umask 077
          mkdir -p "$(dirname "$keystore")"
          head -c 24 /dev/urandom | base64 > "$pass"
          keytool -genkeypair -keystore "$keystore" -storetype PKCS12 -alias claude-app \
            -keyalg RSA -keysize 4096 -validity 36500 -dname "CN=claude-app" \
            -storepass:file "$pass" -keypass:file "$pass"
        )
        echo "made a signing key: $keystore (password in $pass); back both up"
      fi

      cd "$root/crates/claude-app"
      cargo tauri android build --apk --target aarch64 "$@"

      unsigned=gen/android/app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk
      aligned=$(mktemp --suffix=.apk)
      trap 'rm -f "$aligned"' EXIT
      "$tools/zipalign" -f -p 4 "$unsigned" "$aligned"
      mkdir -p "$(dirname "$apk")"
      # v2 and v3 cover minSdk 24; a v4 signature would leave an .idsig beside the APK, which makes
      # adb try an incremental install.
      "$tools/apksigner" sign --ks "$keystore" --ks-pass "file:$pass" --ks-key-alias claude-app \
        --v4-signing-enabled false --out "$apk" "$aligned"
      "$tools/apksigner" verify "$apk"
      echo "$apk"
    '';
  };

  install = writeShellApplication {
    name = "claude-app-install";
    text = ''
      ${common}
      adb install -r "$apk"
      adb shell monkey -p local.claude.app -c android.intent.category.LAUNCHER 1 > /dev/null 2>&1
    '';
  };
in
symlinkJoin {
  name = "claude-app-scripts";
  paths = [
    apk
    install
  ];
}
