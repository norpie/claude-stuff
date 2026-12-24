# The lead-and-workers workflow's shared commands: `workflow-checkin`, `workflow-watch`, `workflow-lock`, `workflow-land`,
# `workflow-tmux`, `workflow-bash-hook`, `workflow-refuse-prompts`, `workflow-hook-stats`, `workflow-slots`,
# `workflow-projects`, `workflow-notes`, `workflow-lead` and `workflow-overview`.
{
  lib,
  stdenv,
  bash,
  writeShellApplication,
  writeShellScript,
  symlinkJoin,
  coreutils,
  findutils,
  gawk,
  git,
  gnugrep,
  gnused,
  inotify-tools,
  jq,
  tmux,
  util-linux,
  # The commit of the flake, which `workflow-overview` compares with the pushed one.
  revision ? "none",
}:
let
  inputs = [
    coreutils
    findutils
    gawk
    git
    gnugrep
    gnused
    inotify-tools
    jq
    tmux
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
  workflowSlots = writeShellApplication {
    name = "workflow-slots";
    runtimeInputs = inputs;
    text = builtins.readFile ../workflow/tools/slots.sh;
  };
  workflowProjects = writeShellApplication {
    name = "workflow-projects";
    runtimeInputs = inputs;
    text = builtins.readFile ../workflow/tools/projects.sh;
  };
  workflowTmux = writeShellApplication {
    name = "workflow-tmux";
    runtimeInputs = inputs;
    text = builtins.readFile ../workflow/tools/tmux.sh;
  };
  workflowNotes = writeShellApplication {
    name = "workflow-notes";
    runtimeInputs = inputs;
    text = ''
      workflow_status_template=${../workflow/STATUS.md}
      workflow_plan_template=${../workflow/plans/PLAN.md}
    ''
    + builtins.readFile ../workflow/tools/notes.sh;
  };
  workflowCheckin = writeShellApplication {
    name = "workflow-checkin";
    runtimeInputs = inputs ++ [
      workflowSlots
      workflowNotes
    ];
    text = builtins.readFile ../workflow/tools/checkin.sh;
  };
  tested = symlinkJoin {
    name = "claude-workflow";
    paths = [
      workflowCheckin
      (writeShellApplication {
        name = "workflow-watch";
        runtimeInputs = inputs;
        text = builtins.readFile ../workflow/tools/watch.sh;
      })
      (withTools "workflow-lock" ../workflow/tools/lock.sh)
      (withTools "workflow-land" ../workflow/tools/land.sh)
      workflowTmux
      (writeShellApplication {
        name = "workflow-bash-hook";
        runtimeInputs = inputs;
        text = builtins.readFile ../workflow/tools/bash-hook.sh;
      })
      (writeShellApplication {
        name = "workflow-refuse-prompts";
        runtimeInputs = inputs;
        text = builtins.readFile ../workflow/tools/refuse-prompts.sh;
      })
      (writeShellApplication {
        name = "workflow-hook-stats";
        runtimeInputs = inputs;
        text = builtins.readFile ../workflow/tools/hook-stats.sh;
      })
      workflowSlots
      workflowProjects
      workflowNotes
      # `claude` comes from the caller's PATH.
      (writeShellApplication {
        name = "workflow-lead";
        runtimeInputs = inputs ++ [
          workflowProjects
          workflowSlots
          workflowTmux
        ];
        text = builtins.readFile ../workflow/tools/lead.sh;
      })
      # `systemctl` and `ssh` come from the caller's PATH.
      (writeShellApplication {
        name = "workflow-overview";
        runtimeInputs = inputs ++ [
          workflowCheckin
          workflowProjects
          workflowSlots
        ];
        text = builtins.readFile ../workflow/tools/overview.sh;
      })
    ];
    # `--load` isn't checked here: the sandbox has no systemd.
    postBuild = lib.optionalString stdenv.hostPlatform.isLinux ''
      export PATH=${lib.makeBinPath inputs}:$PATH
      ${lib.getExe bash} ${../workflow/tools/lock-test.sh} $out/bin/workflow-lock
      ${lib.getExe bash} ${../workflow/tools/land-test.sh} $out/bin/workflow-land
      ${lib.getExe bash} ${../workflow/tools/checkin-test.sh} $out/bin/workflow-checkin $out/bin/workflow-slots $out/bin/workflow-notes
      ${lib.getExe bash} ${../workflow/tools/watch-test.sh} $out/bin/workflow-watch
      ${lib.getExe bash} ${../workflow/tools/tmux-test.sh} $out/bin/workflow-tmux
      ${lib.getExe bash} ${../workflow/tools/bash-hook-test.sh} $out/bin/workflow-bash-hook $out/bin/workflow-hook-stats ${../workflow/tools/bash-hook.sh}
      ${lib.getExe bash} ${../workflow/tools/refuse-prompts-test.sh} $out/bin/workflow-refuse-prompts $out/bin/workflow-hook-stats ${../workflow/tools/refuse-prompts.sh}
      ${lib.getExe bash} ${../workflow/tools/slots-test.sh} $out/bin/workflow-slots
      ${lib.getExe bash} ${../workflow/tools/projects-test.sh} $out/bin/workflow-projects
      ${lib.getExe bash} ${../workflow/tools/notes-test.sh} $out/bin/workflow-notes ${../workflow}/tools/notes.sh
      ${lib.getExe bash} ${../workflow/tools/lead-test.sh} $out/bin/workflow-lead
      ${lib.getExe bash} ${../workflow/tools/overview-test.sh} $out/bin/workflow-overview
    '';
  };
  # The revision is added outside the tested package, so that a new commit runs no test again.
  overview = writeShellScript "workflow-overview" ''
    export WORKFLOW_OVERVIEW_INSTALLED=''${WORKFLOW_OVERVIEW_INSTALLED-${revision}}
    exec ${tested}/bin/workflow-overview "$@"
  '';
in
symlinkJoin {
  name = "claude-workflow";
  paths = [ tested ];
  postBuild = ''
    ln -sfn ${overview} $out/bin/workflow-overview
  '';
}
