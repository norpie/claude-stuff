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
    inherit (cfg) listen machine addresses;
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
        # Address detection runs `tailscale` from the user manager's PATH.
        ExecStart = "${lib.getExe cfg.package} serve";
        Restart = "on-failure";
        RestartSec = 5;
      };
      Install.WantedBy = [ "default.target" ];
    };
  };
}
