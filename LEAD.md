# claude: the lead's additions

The lead reads `~/.claude/workflow/LEAD.md` first (shared by every repo that uses the workflow); this adds what
is specific to this repo and wins where the two differ.

- **Installing the app on the user's devices** (the S24 and the Redmi Pad Pro): a landing that changes the app
  would normally be an action item for the user. When a device answers on adb over Wi-Fi
  (`adb connect 192.168.1.105:5555` for the S24, `adb connect 192.168.1.97:5555` for the tablet), the lead
  instead builds the APK from `main` once a batch has landed and passed on the Note20, installs it there with
  `ANDROID_SERIAL` set to that device's address, then disconnects. Only for a device that doesn't answer does
  the install go to the queue as an action. The tablet refuses adb installs
  (`INSTALL_FAILED_USER_RESTRICTED`) unless "Install via USB" is on in its developer options.
  If it doesn't answer, its address may have changed or a restart may have turned wireless adb off.
- **Changes to the shared workflow** (`workflow/RULES.md`, `workflow/LEAD.md`, `claude-config/`) reach every
  repo's sessions at their next start. Running sessions keep what they loaded, so after a change to an agent's
  hook, say which sessions to restart.
- **Before posting or updating `deploy`**, build the user's system with this checkout in place:
  `workflow-lock --build nix build ~/repos/nix#nixosConfigurations.jupiter.config.system.build.toplevel
  --override-input claude-stuff path:/home/norpie/repos/claude`. The repo's own pin doesn't show what their
  switch builds. (12-14 20:44: the switch failed on a patch for 2.1.332 after `deploy` went out at 20:14.)
