self:
{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.services.claude-notify;
  toml = pkgs.formats.toml { };
  settings = lib.filterAttrs (_: v: v != null) {
    inherit (cfg) server topic phone;
    token_file = cfg.tokenFile;
    reply_token_file = cfg.replyTokenFile;
    long_turn_secs = cfg.longTurnSecs;
  };
  tokenPath = lib.types.nullOr lib.types.str;
in
{
  options.services.claude-notify = {
    enable = lib.mkEnableOption "claude-notify, Claude Code's notifications and questions on the phone";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.claude-notify;
      defaultText = lib.literalExpression "claude-notify from this flake";
      description = "The claude-notify package.";
    };

    server = lib.mkOption {
      type = lib.types.str;
      example = "https://jupiter.example.ts.net:2587";
      description = "The ntfy server's base URL.";
    };

    topic = lib.mkOption {
      type = lib.types.str;
      default = "claude";
      description = "The ntfy topic notifications and questions are published to.";
    };

    phone = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "cepheus";
      description = ''
        The phone's Tailscale host name. `ask` sends nothing when it is offline; null means its
        reachability is unknown, so `ask` sends nothing either.
      '';
    };

    tokenFile = lib.mkOption {
      type = tokenPath;
      default = null;
      example = "/home/me/.config/claude-notify/token";
      description = ''
        A file holding the ntfy access token that publishes and reads the reply topics. Written by
        hand, outside the store; a relative path is taken from `~/.config/claude-notify`.
      '';
    };

    replyTokenFile = lib.mkOption {
      type = tokenPath;
      default = null;
      example = "/home/me/.config/claude-notify/reply-token";
      description = ''
        A file holding the token the question's buttons carry, one that can only publish to the
        reply topics. `ask` needs it. Written by hand, outside the store.
      '';
    };

    longTurnSecs = lib.mkOption {
      type = lib.types.nullOr lib.types.ints.positive;
      default = null;
      description = ''
        With `[hooks] stop` on (off by default), a turn that ran at least this long sends "turn
        finished" when it ends. Null: the binary's
        default (120).
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    # The hooks and the MCP server run it by name (`claude-notify install` registers them).
    home.packages = [ cfg.package ];
    xdg.configFile."claude-notify/config.toml".source = toml.generate "claude-notify.toml" settings;
  };
}
