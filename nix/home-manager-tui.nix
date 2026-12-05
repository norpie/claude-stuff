self:
{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.programs.claude-tui;
in
{
  options.programs.claude-tui = {
    enable = lib.mkEnableOption "claude-tui, the terminal board of every Claude Code session across the paired hubs";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.claude-tui;
      defaultText = lib.literalExpression "claude-tui from this flake";
      description = "The claude-tui package.";
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];
  };
}
