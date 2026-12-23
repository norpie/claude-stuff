self:
{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.services.claude-hub;
  toml = pkgs.formats.toml { };
  settings = lib.filterAttrs (_: v: v != null && v != [ ]) {
    inherit (cfg)
      listen
      machine
      addresses
      roots
      models
      peers
      ;
    orchestrator_dir = cfg.orchestratorDir;
    default_model = cfg.defaultModel;
    tmux_session = cfg.tmuxSession;
    claude_args = cfg.claudeArgs;
    codex = cfg.codex;
    codex_args = cfg.codexArgs;
    little_coder = cfg.littleCoder;
    little_coder_permission_mode = cfg.littleCoderPermissionMode;
    auto_trust = cfg.autoTrust;
    usage_dir = cfg.usageDir;
    usage_windows = cfg.usageWindows;
  };
  configFile = toml.generate "claude-hub.toml" settings;
in
{
  options.services.claude-hub = {
    enable = lib.mkEnableOption "claude-hub, the session hub the hub mod reports to and clients connect to";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.claude-hub;
      defaultText = lib.literalExpression "claude-hub from this flake";
      description = "The claude-hub package.";
    };

    listen = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "0.0.0.0:47810";
      description = "The TCP address clients connect to over TLS. Null: the hub's default, `0.0.0.0:47810`.";
    };

    addresses = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [
        "192.168.1.20"
        "jupiter.example.ts.net"
      ];
      description = ''
        What clients are told to try, in order: `host`, `host:port` or an IP address. Sent in the
        pairing payload and on every login. Empty: the hub detects its LAN addresses, then
        Tailscale's name and address.
      '';
    };

    machine = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The machine name clients show. Null: the host name.";
    };

    roots = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "~/repos" ];
      description = ''
        Folders clients may browse, make folders in and start sessions under: absolute or `~/`
        paths. Empty: starting sessions is off.
      '';
    };

    orchestratorDir = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "~/notes/orchestrator";
      description = ''
        The folder the machine's orchestrator session runs in: absolute or `~/`; made when
        missing. It needs `roots` to be set. Null: `~/.claude/orchestrator`.
      '';
    };

    peers = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "jupiter" ];
      description = ''
        The machine names of the other hubs this one may dial, so that the two machines'
        orchestrators can message each other. Each is paired once with `claude-hub peer add`, with
        what `claude-hub pair --peer` printed there. Only the dialling machine lists the other.
      '';
    };

    models = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [
        "opus"
        "sonnet"
      ];
      description = "The models a client may pick for a new session. Empty: `opus`, `sonnet`, `haiku`.";
    };

    defaultModel = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The model of a new session that names none. Null: claude's own default.";
    };

    tmuxSession = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = ''
        The tmux session (on the user's default tmux server) new sessions get a window in; made
        when missing. Null: `__ai_claude-hub__`.
      '';
    };

    claudeArgs = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "--dangerously-skip-permissions" ];
      description = ''
        Arguments added to every `claude` the hub starts, after its own (`--session-id`,
        `--model`, `--agent`). None may hold a single quote or a backslash.
      '';
    };

    codex = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "codex";
      description = ''
        The codex command, run by the hub as `codex app-server` for Codex sessions, which spend
        that account's plan. Null: no Codex.
      '';
    };

    codexArgs = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Arguments added after `app-server`.";
    };

    littleCoder = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "little-coder";
      description = ''
        The little-coder command, which the hub runs once per little-coder session, as
        `little-coder --mode rpc`. Null: no little-coder.
      '';
    };

    littleCoderPermissionMode = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "manual";
      description = ''
        Passed to little-coder as `LITTLE_CODER_PERMISSION_MODE`; `manual` makes it ask before
        commands and writes. Null: little-coder's own setting decides, which may be to accept
        everything.
      '';
    };

    autoTrust = lib.mkOption {
      type = lib.types.nullOr lib.types.bool;
      default = null;
      description = ''
        Whether the hub answers claude's "trust this folder?" dialog in the sessions it starts (under
        `roots`, or in `orchestratorDir`). Null: the hub's default, true.
      '';
    };

    usageDir = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "~/.local/state/claude-usage";
      description = ''
        The claude-usage daemon's state directory, whose figures the hub forwards to clients.
        Null: the daemon's default, `$XDG_STATE_HOME/claude-usage` or
        `~/.local/state/claude-usage`.
      '';
    };

    usageWindows = lib.mkOption {
      type = lib.types.nullOr lib.types.ints.positive;
      default = null;
      description = "Weekly windows of usage history sent to clients, counting the current one. Null: 4.";
    };
  };

  config = lib.mkIf cfg.enable {
    # `claude-hub pair` and `claude-hub clients` talk to the running hub.
    home.packages = [ cfg.package ];
    xdg.configFile = lib.mkIf (settings != { }) {
      "claude-hub/config.toml".source = configFile;
    };

    systemd.user.services.claude-hub = {
      Unit = {
        Description = "Claude Code session hub";
        X-Restart-Triggers = lib.optional (settings != { }) "${configFile}";
      };
      Service = {
        # Address detection runs `tailscale`, and starting sessions `tmux` and `systemd-run`, from
        # the user manager's PATH; `claude` is typed into the user's own shell in the new pane.
        ExecStart = "${lib.getExe cfg.package} serve";
        Restart = "on-failure";
        RestartSec = 5;
      };
      Install.WantedBy = [ "default.target" ];
    };
  };
}
