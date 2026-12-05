# claude: the lead's additions

The lead reads `~/.claude/workflow/LEAD.md` first (shared by every repo that uses the workflow); this adds what
is specific to this repo and wins where the two differ.

- **Installing the app on the S24**: a landing that changes the app would normally be an action item for the
  user. When the S24 answers on adb over Wi-Fi (`adb connect 192.168.1.105:<port>`), the lead
  instead builds the APK from `main` once a batch has landed and passed on the Note20, installs it there with
  `ANDROID_SERIAL` set to the S24's address, then disconnects. Only if the S24 doesn't answer does the install
  go to the queue as an action.
- **Changes to the shared workflow** (`workflow/RULES.md`, `workflow/LEAD.md`, `claude-config/`) reach every
  repo's sessions at their next start. Running sessions keep what they loaded, so after a change to an agent's
  hook, say which sessions to restart.
