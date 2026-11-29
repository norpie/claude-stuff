self:
{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.services.claude-usage;
in
{
  options.services.claude-usage = {
    enable = lib.mkEnableOption "the Claude usage monitor daemon";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.claude-usage;
      defaultText = lib.literalExpression "claude-usage from this flake";
      description = "The claude-usage package.";
    };

    interval = lib.mkOption {
      type = lib.types.ints.positive;
      default = 300;
      description = "Seconds between polls of the usage endpoint.";
    };

    sharedDir = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "/home/me/persist/claude-usage";
      description = ''
        An absolute path to a directory synced between machines (syncthing). Each daemon writes its buckets and
        readings to `<sharedDir>/<hostname>/`, forecasts from every host's, and skips its poll
        when another host read the usage recently. Null: this machine alone.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    # On PATH for the waybar module (`claude-usage waybar`).
    home.packages = [ cfg.package ];

    systemd.user.services.claude-usage = {
      Unit.Description = "Claude usage monitor";
      Service = {
        ExecStart = lib.concatStringsSep " " (
          [
            (lib.getExe cfg.package)
            "daemon"
            "--interval"
            (toString cfg.interval)
          ]
          ++ lib.optionals (cfg.sharedDir != null) [
            "--shared-dir"
            (lib.escapeShellArg cfg.sharedDir)
          ]
        );
        Restart = "on-failure";
        RestartSec = 30;
      };
      Install.WantedBy = [ "default.target" ];
    };
  };
}
