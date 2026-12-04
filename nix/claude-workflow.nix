# The lead-and-workers workflow's shared commands: `workflow-checkin` and `workflow-lock`.
{
  writeShellApplication,
  symlinkJoin,
  coreutils,
  gawk,
  git,
  gnugrep,
  gnused,
  util-linux,
}:
let
  inputs = [
    coreutils
    gawk
    git
    gnugrep
    gnused
    util-linux
  ];
in
symlinkJoin {
  name = "claude-workflow";
  paths = [
    (writeShellApplication {
      name = "workflow-checkin";
      runtimeInputs = inputs;
      text = builtins.readFile ../workflow/tools/checkin.sh;
    })
    (writeShellApplication {
      name = "workflow-lock";
      runtimeInputs = inputs;
      text = builtins.readFile ../workflow/tools/lock.sh;
    })
  ];
}
