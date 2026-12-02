# Evaluates `homeManagerModules.default` against stand-ins for the few home-manager options it
# sets, so `nix flake check` catches a broken module without home-manager as an input.
{ pkgs, self }:

let
  inherit (pkgs) lib;

  hmStub =
    { lib, ... }:
    {
      options = {
        home.packages = lib.mkOption {
          type = lib.types.listOf lib.types.package;
          default = [ ];
        };
        xdg.configFile = lib.mkOption {
          type = lib.types.attrsOf (lib.types.attrsOf lib.types.anything);
          default = { };
        };
        systemd.user.services = lib.mkOption {
          type = lib.types.attrsOf lib.types.anything;
          default = { };
        };
      };
      config._module.args.pkgs = pkgs;
    };

  eval =
    config:
    (lib.evalModules {
      modules = [
        hmStub
        self.homeManagerModules.default
        config
      ];
    }).config;

  system = pkgs.stdenv.hostPlatform.system;

  full = eval {
    services.claude-usage.enable = true;
    services.claude-notify = {
      enable = true;
      server = "https://jupiter.example.ts.net:2587";
      phone = "cepheus";
      tokenFile = "/home/me/.config/claude-notify/token";
      replyTokenFile = "/home/me/.config/claude-notify/reply-token";
      longTurnSecs = 300;
    };
  };

  minimal = eval {
    services.claude-notify = {
      enable = true;
      server = "https://jupiter.example.ts.net:2587";
    };
  };

  disabled = eval { };

  expectFull = {
    server = "https://jupiter.example.ts.net:2587";
    topic = "claude";
    phone = "cepheus";
    token_file = "/home/me/.config/claude-notify/token";
    reply_token_file = "/home/me/.config/claude-notify/reply-token";
    long_turn_secs = 300;
  };
  expectMinimal = {
    server = "https://jupiter.example.ts.net:2587";
    topic = "claude";
  };

  configFile = c: c.xdg.configFile."claude-notify/config.toml".source;
in
assert lib.assertMsg (
  lib.sort lib.lessThan (map lib.getName full.home.packages) == [
    "claude-notify"
    "claude-usage"
  ]
) "both packages on PATH";
assert lib.assertMsg (full.systemd.user.services ? claude-usage) "claude-usage's daemon kept";
assert lib.assertMsg (
  disabled.home.packages == [ ] && disabled.xdg.configFile == { }
) "nothing when disabled";
{
  # The window app comes in the same package, so the module puts it on PATH beside the daemon.
  claude-usage-app-on-path =
    pkgs.runCommand "claude-usage-app-on-path"
      {
        usage = lib.findFirst (p: lib.getName p == "claude-usage") null full.home.packages;
        withApp = lib.boolToString pkgs.stdenv.hostPlatform.isLinux;
      }
      ''
        test -x "$usage/bin/claude-usage"
        if [ "$withApp" = true ]; then test -x "$usage/bin/claude-usage-app"; fi
        touch $out
      '';

  claude-notify-module =
    pkgs.runCommand "claude-notify-module-check"
      {
        nativeBuildInputs = [ pkgs.python3 ];
        full = configFile full;
        minimal = configFile minimal;
        expectFull = builtins.toJSON expectFull;
        expectMinimal = builtins.toJSON expectMinimal;
      }
      ''
        python3 - <<'EOF'
        import json, os, tomllib
        for name in ("full", "minimal"):
            with open(os.environ[name], "rb") as f:
                got = tomllib.load(f)
            want = json.loads(os.environ["expect" + name.capitalize()])
            assert got == want, f"{name}: {got} != {want}"
        EOF
        touch $out
      '';
}
