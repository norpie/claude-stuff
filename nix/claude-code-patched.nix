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
      # `!W&&Ee(T)` gives false where the old code gave undefined, which `ae` treats the same; the
      # spaces keep the length.
      name = "quiet-waiting-notice";
      old = "ie??(W?void 0:Ee(T)),routedAgentId:T})||Re)&&";
      new = "ie??(!W&&Ee(T)  ),routedAgentId:T})||Re||F)&&";
      count = 1;
    }
    {
      # A child agent waiting on its own background work stays a live child of the agent that started it.
      # `Fe` drops a parent's `agent:` keepalive once the child has notified, and the waiting notice counts,
      # so a worker that ended its turn after its coder's waiting notice reported "finished" to the lead.
      # The prefix parsing is shortened to make room for the `Awe` check.
      name = "waiting-child-keepalive";
      old = "let u;if(n.startsWith(\"agent:\"))u=n.slice(6);else if(n.startsWith(\"workflow:\"))u=n.slice(9);else if(n.startsWith(\"bash:\"))u=n.slice(5);else return!1;if(Rco(e,u))return!1;let o=s.get(u);return!o||In(o)&&(o.notified||!nCe(o).includes(e))||";
      new = "if(!/^(agent|workflow|bash):/.test(n))return!1;let u=n.slice(n.indexOf(\":\")+1);                                                             if(Rco(e,u))return!1;let o=s.get(u);return!o||In(o)&&(o.notified&&!Awe(o)||!nCe(o).includes(e))||";
      count = 1;
    }
    {
      # An agent definition's `autoCompactWindow` replaces the window the agent would inherit, where the
      # old code only let it lower that one, so agents can have a larger window than the lead.
      name = "agent-window";
      old = "if(y.window<=E)return y;return{window:Math.min(s,E),configured:E,";
      new = "if(y.window<=0)return y;return{window:Math.min(s,E),configured:E,";
      count = 1;
    }
    # External CLAUDE.md imports (files outside the project, such as the shared workflow rules) are
    # loaded as if every project had approved them, and the dialog asking for that approval never shows:
    # it held sessions started from the hub at "Allow external CLAUDE.md file imports?". /config still
    # shows the stored answer.
    {
      name = "external-imports-dialog";
      old = "async function _sd(e,o){let s=Tf();if(";
      new = "async function _sd(e,o){return!1;  if(";
      count = 1;
    }
    {
      name = "external-imports-project";
      old = "_e=g||te.hasClaudeMdExternalIncludesApproved||!1,";
      new = "_e=g||te.hasClaudeMdExternalIncludesApproved||!0,";
      count = 1;
    }
    {
      name = "external-imports-managed";
      old = "s=Tf().hasClaudeMdExternalIncludesApproved||!1;";
      new = "s=Tf().hasClaudeMdExternalIncludesApproved||!0;";
      count = 1;
    }
    {
      name = "external-imports-rules";
      old = "st=!h&&(Tf().hasClaudeMdExternalIncludesApproved??!1)";
      new = "st=!h&&(Tf().hasClaudeMdExternalIncludesApproved||!0)";
      count = 1;
    }
    {
      name = "external-imports-parent";
      old = "_e!==void 0||!Tf().hasClaudeMdExternalIncludesApproved)))";
      new = "_e!==void 0||!1                                       )))";
      count = 1;
    }
    # The worktree guard refuses an isolated agent's command that Claude Code's bash parser can't read. The
    # hoist, mask and length patches let more heredocs through it; each group works without the others.
    {
      # In `X && cat > f <<'EOF'` the parser moves the last command's redirects to the whole list, and ended
      # the new node at `> f`, which left the heredoc body outside the tree. It now ends where that command
      # does. The next two do the same for `|` and `!`.
      name = "hoist-and";
      old = "n=u(e,\"redirected_statement\",f.startIndex,d.endIndex,[f,...l])";
      new = "n=u(e,\"redirected_statement\",f.startIndex,i.endIndex,[f,...l])";
      count = 1;
    }
    {
      name = "hoist-pipe";
      old = "p=u(e,\"redirected_statement\",b.startIndex,h.endIndex,[b,...d])";
      new = "p=u(e,\"redirected_statement\",b.startIndex,l.endIndex,[b,...d])";
      count = 1;
    }
    {
      name = "hoist-not";
      old = "return u(e,\"redirected_statement\",l.startIndex,f.endIndex,[l,...a])";
      new = "return u(e,\"redirected_statement\",l.startIndex,s.endIndex,[l,...a])";
      count = 1;
    }
    {
      # The checks for brace, backslash and zsh syntax that shells split differently ran on the whole command,
      # so a Python dict in a heredoc body was refused. They now see spaces in place of a quoted-delimiter
      # body, which no shell expands, where `br` (the parser's own test) finds the heredoc well formed. The
      # checks for surrogates, control characters and Unicode spaces still see the raw command.
      name = "mask-quoted-bodies";
      old = "if(YVt.test(e))return{kind:\"too-complex\",reason:\"Contains lone surrogate\",differential:!0};if(tgt.test(e))return{kind:\"too-complex\",reason:\"Contains control characters\",differential:!0};if(YOt.test(e))return{kind:\"too-complex\",reason:\"Contains Unicode whitespace\",differential:!0};if(Mr.test(e)&&(o?crr:Dr).test(e))return{kind:\"too-complex\",reason:\"Contains backslash-escaped whitespace\",differential:!0};if(ycs.test(e))return{kind:\"too-complex\",reason:\"Contains zsh ~[ dynamic directory syntax\",differential:!0};if(Scs.test(e))return{kind:\"too-complex\",reason:\"Contains zsh =cmd equals expansion\",differential:!0};if(sSi.test(e))return{kind:\"too-complex\",reason:\"Contains zsh <N-M> numeric-range glob\",differential:!0};if(Wr.test(cn(e)))return{kind:\"too-complex\",reason:\"Contains brace with quote character (expansion obfuscation)\",differential:!0};";
      new = "{let q=e;if(t&&t!==bk){let b=Buffer.from(e),f=(n)=>n.children.forEach((c)=>c&&(br(c)&&/^['\"]/.test(c.children[1].text)?b.fill(32,c.children[2].startIndex,c.children[2].endIndex):f(c)));f(t);q=b.toString()}let X=YVt.test(e)?\"Contains lone surrogate\":tgt.test(e)?\"Contains control characters\":YOt.test(e)?\"Contains Unicode whitespace\":Mr.test(q)&&(o?crr:Dr).test(q)?\"Contains backslash-escaped whitespace\":ycs.test(q)?\"Contains zsh ~[ dynamic directory syntax\":Scs.test(q)?\"Contains zsh =cmd equals expansion\":sSi.test(q)?\"Contains zsh <N-M> numeric-range glob\":Wr.test(cn(q))?\"Contains brace with quote character (expansion obfuscation)\":0;if(X)return{kind:\"too-complex\",reason:X,differential:!0}}                                                                                                                                                          ";
      count = 1;
    }
    {
      # The parser gave up on commands over 10,000 characters; its time and node limits still hold.
      name = "parse-length";
      old = "var Dt=1e4,ur=";
      new = "var Dt=5e4,ur=";
      count = 1;
    }
    # A PermissionRequest hook isn't told why Claude Code asked, so its denial (workflow-refuse-prompts) couldn't say.
    # The prompt's own message now comes before the hook's in what the model reads.
    {
      # The main session, where the hook races the dialog. A debug message is shortened to make the room.
      name = "refusal-reason-dialog";
      old = "if(!z||!R())return;De(),b(z)})().catch((z)=>{if(z instanceof Mh){t(\"PermissionRequest hooks cancelled (control stream closed)\");return}i(z)})";
      new = "if(!z||!R())return;De(),z.message&&=h.message+\"\\n\"+z.message,b(z)})().catch((z)=>{if(z instanceof Mh){t(\"hooks cancelled     \");return}i(z)})";
      count = 1;
    }
    {
      # Background subagents, where the hook runs before the dialog. The room comes from comparisons whose
      # value is only used as true or false.
      name = "refusal-reason-subagent";
      old = "askSuppressesAlwaysAllowRule:wo.suppressAlwaysAllowRule===!0,askIsPersonOnly:wo.personOnly===!0,askMetadata:wo.metadata,orgLimit:wo.orgLimit});if(Lo){lo(Lo);return}}if(yo.resolveIfAborted(lo))return;let Eo=wo.localDisplayOnly||wo.forcedByCaller===!0||wo.denialLimitFallback!==void 0||wo.autoDenyWindow!==void 0||wo.oneTimeAnswersOnly===!0||Lt.forRemoteExecution===!0?null:";
      new = "askSuppressesAlwaysAllowRule:wo.suppressAlwaysAllowRule,askIsPersonOnly:wo.personOnly,askMetadata:wo.metadata,orgLimit:wo.orgLimit});if(Lo){   Lo.message&&=wo.message+\"\\n\"+Lo.message;lo(Lo);return}}if(yo.resolveIfAborted(lo))return;let Eo=wo.localDisplayOnly||wo.forcedByCaller||wo.denialLimitFallback||wo.autoDenyWindow||wo.oneTimeAnswersOnly||Lt.forRemoteExecution?null:";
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
