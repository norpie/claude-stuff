# claude: the lead's additions

The lead reads `~/.claude/workflow/LEAD.md` first (shared by every repo that uses the workflow); this adds what
is specific to this repo and wins where the two differ.

- **Installing the app on the user's devices** (the S24 and the Redmi Pad Pro): a landing that changes the app
  would normally be an action item for the user. When a device answers on adb over Wi-Fi
  (`adb connect 192.168.1.105:5555` for the S24, `adb connect 192.168.1.38:5555` for the tablet), the lead
  instead builds the APK from `main` once a batch has landed and passed on the Note20, installs it there with
  `ANDROID_SERIAL` set to that device's address, then disconnects. Only for a device that doesn't answer does
  the install go to the queue as an action. The tablet refuses adb installs
  (`INSTALL_FAILED_USER_RESTRICTED`) unless "Install via USB" is on in its developer options.
  Its address changes when it rejoins the Wi-Fi with a new random MAC (12-09: from .221 to .38 within the
  hour), so if it doesn't answer, ask the user for the current one.
- **Changes to the shared workflow** (`workflow/RULES.md`, `workflow/LEAD.md`, `claude-config/`) reach every
  repo's sessions at their next start. Running sessions keep what they loaded, so after a change to an agent's
  hook, say which sessions to restart.
