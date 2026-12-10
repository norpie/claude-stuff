# The lead-and-workers workflow's shared commands: `workflow-checkin` and `workflow-lock`.
{
  lib,
  stdenv,
  bash,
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
      text = ''
        tools=${lib.makeBinPath inputs}
      ''
      + builtins.readFile ../workflow/tools/lock.sh;
    })
  ];
  # `--load` isn't checked here: the sandbox has no systemd.
  postBuild = lib.optionalString stdenv.hostPlatform.isLinux ''
    PATH=${lib.makeBinPath inputs}:$PATH ${lib.getExe bash} ${../workflow/tools/lock-test.sh} $out/bin/workflow-lock
  '';
}
