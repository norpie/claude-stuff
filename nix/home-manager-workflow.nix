self:
{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.programs.claude-workflow;
in
{
  options.programs.claude-workflow = {
    enable = lib.mkEnableOption "the lead-and-workers workflow's commands (workflow-checkin, workflow-watch, workflow-lock, workflow-land, workflow-tmux, workflow-bash-hook, workflow-refuse-prompts, workflow-hook-stats, workflow-slots, workflow-projects, workflow-notes, workflow-lead)";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.claude-workflow;
      defaultText = lib.literalExpression "claude-workflow from this flake";
      description = "The claude-workflow package.";
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];
  };
}
