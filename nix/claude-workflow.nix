# The lead-and-workers workflow's shared commands: `workflow-checkin` and `workflow-lock`.
{
  writeShellApplication,
  symlinkJoin,
  coreutils,
  findutils,
  gawk,
  git,
  gnugrep,
  gnused,
  jq,
  util-linux,
}:
let
  inputs = [
    coreutils
    findutils
    gawk
    git
    gnugrep
    gnused
    jq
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
