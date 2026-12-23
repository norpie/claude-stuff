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
    programs.claude-workflow.enable = true;
    programs.claude-tui.enable = true;
    services.claude-notify = {
      enable = true;
      server = "https://jupiter.example.ts.net:2587";
      phone = "cepheus";
      tokenFile = "/home/me/.config/claude-notify/token";
      replyTokenFile = "/home/me/.config/claude-notify/reply-token";
      longTurnSecs = 300;
    };
    services.claude-hub = {
      enable = true;
      listen = "0.0.0.0:47811";
      machine = "box";
      addresses = [
        "192.168.1.20"
        "box.example.ts.net:47811"
      ];
      roots = [ "~/repos" ];
      orchestratorDir = "~/notes/orchestrator";
      peers = [ "mars" ];
      models = [
        "opus"
        "haiku"
      ];
      defaultModel = "opus";
      tmuxSession = "hub";
      claudeArgs = [ "--dangerously-skip-permissions" ];
      codex = "/run/current-system/sw/bin/codex";
      codexArgs = [
        "-c"
        "model_reasoning_effort=low"
      ];
      littleCoder = "/run/current-system/sw/bin/little-coder";
      littleCoderPermissionMode = "manual";
      autoTrust = false;
      usageDir = "~/.local/state/claude-usage";
      usageWindows = 2;
    };
  };

  minimal = eval {
    services.claude-notify = {
      enable = true;
      server = "https://jupiter.example.ts.net:2587";
    };
    services.claude-hub.enable = true;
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

  expectHub = {
    listen = "0.0.0.0:47811";
    machine = "box";
    addresses = [
      "192.168.1.20"
      "box.example.ts.net:47811"
    ];
    roots = [ "~/repos" ];
    orchestrator_dir = "~/notes/orchestrator";
    peers = [ "mars" ];
    models = [
      "opus"
      "haiku"
    ];
    default_model = "opus";
    tmux_session = "hub";
    claude_args = [ "--dangerously-skip-permissions" ];
    codex = "/run/current-system/sw/bin/codex";
    codex_args = [
      "-c"
      "model_reasoning_effort=low"
    ];
    little_coder = "/run/current-system/sw/bin/little-coder";
    little_coder_permission_mode = "manual";
    auto_trust = false;
    usage_dir = "~/.local/state/claude-usage";
    usage_windows = 2;
  };
  hubService = c: c.systemd.user.services.claude-hub;
  hubConfig = full.xdg.configFile."claude-hub/config.toml".source;
in
assert lib.assertMsg (
  lib.sort lib.lessThan (map lib.getName full.home.packages) == [
    "claude-hub"
    "claude-notify"
    "claude-tui"
    "claude-usage"
    "claude-workflow"
  ]
) "every package on PATH";
assert lib.assertMsg (full.systemd.user.services ? claude-usage) "claude-usage's daemon kept";
assert lib.assertMsg (
  disabled.home.packages == [ ]
  && disabled.xdg.configFile == { }
  && disabled.systemd.user.services == { }
) "nothing when disabled";
assert lib.assertMsg (
  !(minimal.xdg.configFile ? "claude-hub/config.toml")
  && (hubService minimal).Unit.X-Restart-Triggers == [ ]
) "no hub config file when every option is the default";
assert lib.assertMsg (
  (hubService full).Unit.X-Restart-Triggers == [ "${hubConfig}" ]
) "the hub restarts when its config changes";
{
  # The service runs `claude-hub serve` from the package, and the config file holds the options set.
  claude-hub-module =
    pkgs.runCommand "claude-hub-module-check"
      {
        nativeBuildInputs = [ pkgs.python3 ];
        config = hubConfig;
        expect = builtins.toJSON expectHub;
        execStart = (hubService minimal).Service.ExecStart;
        wantedBy = builtins.toJSON (hubService minimal).Install.WantedBy;
      }
      ''
        python3 - <<'EOF'
        import json, os, shlex, tomllib
        with open(os.environ["config"], "rb") as f:
            got = tomllib.load(f)
        want = json.loads(os.environ["expect"])
        assert got == want, f"{got} != {want}"
        exe, *args = shlex.split(os.environ["execStart"])
        assert os.access(exe, os.X_OK), exe
        assert exe.endswith("/bin/claude-hub"), exe
        assert args == ["serve"], args
        assert json.loads(os.environ["wantedBy"]) == ["default.target"]
        EOF
        touch $out
      '';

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
