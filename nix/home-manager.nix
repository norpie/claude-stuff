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
  };

  config = lib.mkIf cfg.enable {
    # On PATH for the waybar module (`claude-usage waybar`).
    home.packages = [ cfg.package ];

    systemd.user.services.claude-usage = {
      Unit.Description = "Claude usage monitor";
      Service = {
        ExecStart = "${lib.getExe cfg.package} daemon --interval ${toString cfg.interval}";
        Restart = "on-failure";
        RestartSec = 30;
      };
      Install.WantedBy = [ "default.target" ];
    };
  };
}
