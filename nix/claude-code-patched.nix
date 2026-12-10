# nixpkgs' Claude Code with same-length patches to the JS in its Bun executable. Each patch names the
# fragment it replaces and how many times it occurs; the build fails on any other count, so an update
# that moves or renames a fragment breaks the build instead of shipping without the patch.
{
  stdenvNoCC,
  writeText,
  python3,
  claude-code,
}:
let
  patches = [
    {
      # Shows in `claude --version`, so a patched build can be told apart.
      name = "version";
      old = "(Claude Code)";
      new = "(CC, patched)";
      count = 3;
    }
    {
      # A subagent's "waiting on its own background work" notice (`an`) is queued for its recipient as a
      # quiet notice (shown at the next turn, starting none), like Claude Code's own handback pointers.
      # `!ln&&fr(ys)` gives false where the old code gave undefined, which `vit` treats the same; the
      # space keeps the length.
      name = "quiet-waiting-notice";
      old = "Or??(ln?void 0:fr(ys)),routedAgentId:ys})||qo)&&";
      new = "Or??(!ln&&fr(ys) ),routedAgentId:ys})||qo||an)&&";
      count = 1;
    }
    {
      # An agent definition's `autoCompactWindow` replaces the window the agent would inherit, where the
      # old code only let it lower that one, so agents can have a larger window than the lead.
      name = "agent-window";
      old = "if(y.window<=k)return y;return{window:Math.min(o,k),configured:k,";
      new = "if(y.window<=0)return y;return{window:Math.min(o,k),configured:k,";
      count = 1;
    }
  ];
in
stdenvNoCC.mkDerivation {
  pname = "claude-code-patched";
  inherit (claude-code) version;

  dontUnpack = true;
  dontBuild = true;
  # The executable is already patched for nix in `claude-code`; stripping or rewriting its ELF would
  # damage the Bun payload.
  dontFixup = true;

  nativeBuildInputs = [ python3 ];

  installPhase = ''
    runHook preInstall
    mkdir -p $out/bin
    cp ${claude-code}/bin/.claude-wrapped $out/bin/.claude-wrapped
    chmod u+w $out/bin/.claude-wrapped
    python3 -I ${./claude-code-patches/apply.py} $out/bin/.claude-wrapped \
      ${writeText "claude-code-patches.json" (builtins.toJSON patches)}
    chmod 555 $out/bin/.claude-wrapped
    substitute ${claude-code}/bin/claude $out/bin/claude \
      --replace-fail ${claude-code}/bin/.claude-wrapped $out/bin/.claude-wrapped
    # nixpkgs prefixes LD_LIBRARY_PATH with alsa-lib for voice mode, unused here; the export reached every
    # command Claude runs.
    sed -i '/LD_LIBRARY_PATH/d' $out/bin/claude
    chmod 555 $out/bin/claude
    runHook postInstall
  '';

  doInstallCheck = true;
  installCheckPhase = ''
    runHook preInstallCheck
    HOME=$TMPDIR $out/bin/claude --version | grep -F "${claude-code.version} (CC, patched)"
    ! grep -q -e alsa-lib -e LD_LIBRARY_PATH $out/bin/claude
    runHook postInstallCheck
  '';

  meta = claude-code.meta // {
    description = "Claude Code with local patches";
  };
}
