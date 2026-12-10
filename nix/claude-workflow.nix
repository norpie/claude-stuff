# The lead-and-workers workflow's shared commands: `workflow-checkin`, `workflow-lock` and `workflow-land`.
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
  # `tools` lets the script give the commands it runs the caller's PATH.
  withTools =
    name: file:
    writeShellApplication {
      inherit name;
      runtimeInputs = inputs;
      text = ''
        tools=${lib.makeBinPath inputs}
      ''
      + builtins.readFile file;
    };
in
symlinkJoin {
  name = "claude-workflow";
  paths = [
    (writeShellApplication {
      name = "workflow-checkin";
      runtimeInputs = inputs;
      text = builtins.readFile ../workflow/tools/checkin.sh;
    })
    (withTools "workflow-lock" ../workflow/tools/lock.sh)
    (withTools "workflow-land" ../workflow/tools/land.sh)
  ];
  # `--load` isn't checked here: the sandbox has no systemd.
  postBuild = lib.optionalString stdenv.hostPlatform.isLinux ''
    export PATH=${lib.makeBinPath inputs}:$PATH
    ${lib.getExe bash} ${../workflow/tools/lock-test.sh} $out/bin/workflow-lock
    ${lib.getExe bash} ${../workflow/tools/land-test.sh} $out/bin/workflow-land
    ${lib.getExe bash} ${../workflow/tools/checkin-test.sh} $out/bin/workflow-checkin
  '';
}
