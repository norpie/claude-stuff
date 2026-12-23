"""agents.py <repo path under ~/repos>: takes the import and "Read first" out of AGENTS.md, and the private details."""
import re, sys
from pathlib import Path

REPOS = Path("/home/norpie/repos")
CONTRACT = "/home/norpie/repos/notes/dc/ky-group/ky-asset-management/plans/PLAN.md"
LAYOUT = "This file's Layout section is the code map."
OLD_CONTRACT = ("/home/norpie/repos/dc/ky-group/ky-asset-management/plans/PLAN.md", CONTRACT)

# The paragraph that replaces "Read first": only what it said about the code.
READ = {
    "dc/ky-group/ky-asset-management": LAYOUT,
    "dc/ky-group/ky-auth": LAYOUT,
    "dc/ky-group/ky-notify": LAYOUT,
    "dc/ky-group/ky-dev": "",
    "dc/ky-group/ky-legal": "This file's Layout section is the code map, and `GOAL.md` is the design.",
    "dc/ky-group/ky-commodity-exchange-new": "`docs/code.md` is the code map, and `DESIGN.md` is the design.",
    "dc/mods/dc-utils": "",
    "dc/mods/dc-utils-extended": "",
    "dc/tools/dc-forums": "This file's Architecture and Data behavior sections are the code map, and `GUIDE.md` is the full reference.",
    "keyboard": "The working notes (`STATUS.md`, `plans/`, `briefs/`, `LEAD.md`) are in the notes repo; `workflow-notes dir`\n"
                "prints the folder. `README.md` is the design. **The lead** (the session that talks to the user) also reads\n"
                "`LEAD.md` there.",
    "ky-components": "",
    "seer": "`docs/code.md` is the code map.",
    "xr": "`docs/code.md` is the code map, and `docs/calibration.md` is the sensor-calibration record.",
    "tuidom": "`docs/code.md` is the code map, and `README.md` is the design. Older plans and roadmaps are in `.plans/`\n"
              "(gitignored); an open one moves into the notes' `plans/` when it is picked up.",
    "constellation": "@docs/NAVIGATION.md is the code map, @docs/FEATURES.md the implementation status and @docs/COMPONENTS.md\n"
                     "the planned components. `README.md` is the design.",
    "coexist": "`docs/code.md` is the code map. `README.md` is the design, and `docs/research.md` holds the decisions and\n"
               "prior art behind it.",
    "hearth": "`docs/code.md` is the code map. `docs/design.md` is the design; `QUESTIONS.md` holds the questions still open.\n"
              "`reference/` (git-ignored) has SillyTavern and Marinara-Engine checkouts for comparing behavior; both are\n"
              "AGPL, so copy no code from them.",
    "image-editor": "`docs/code.md` is the code map. `docs/overview.md` is the design, and `research/` holds the research\n"
                    "behind it.",
}
EDITS = {
    "dc/ky-group/ky-auth": [OLD_CONTRACT],
    "dc/ky-group/ky-notify": [OLD_CONTRACT],
    "dc/ky-group/ky-commodity-exchange-new": [
        ("../ky-asset-management/plans/PLAN.md", CONTRACT),
        ("reached at `https://jupiter.tail9cc75d.ts.net:8443`.", "reached over the tailnet on port 8443 (the address is in the notes' `PRIVATE.md`)."),
    ],
    "dc/ky-group/ky-dev": [
        ("(192.168.1.94 or 100.125.116.5)", "(jupiter's LAN or tailnet address, both in the notes' `PRIVATE.md`)"),
        ("Custom: `100.125.116.5`,", "Custom: jupiter's tailnet address,"),
        ("forwards `ky.test` to 192.168.1.94 (", "forwards `ky.test` to jupiter's LAN address (`<lan ip>` below) ("),
        ("192.168.1.94", "<lan ip>"),
    ],
    "hearth": [("(`adb -s R5CN807MWEY`, `--need note20`)", "(`--need note20`; its serial is in the notes' `PRIVATE.md`)")],
    "image-editor": [("(an S24 at `192.168.1.105` and a Redmi Pad Pro tablet at `192.168.1.97`, adb over\n  Wi-Fi on port 5555)",
                      "(a phone and a tablet; their addresses are in the notes' `PRIVATE.md`)")],
}

rel = sys.argv[1]
f = REPOS / rel / "AGENTS.md"
s = f.read_text()
if rel != "keyboard":
    assert s.count("@~/.claude/workflow/RULES.md\n\n") == 1
    s = s.replace("@~/.claude/workflow/RULES.md\n\n", "")
para = READ[rel]
s, n = re.subn(r"^Read first, in this order:.*?\n\n", lambda m: para + "\n\n" if para else "", s, flags=re.S | re.M)
assert n == 1
for old, new in EDITS.get(rel, []):
    assert old in s, old
    s = s.replace(old, new)
assert not re.search(r"192\.168|\b100\.\d+\.\d+\.\d+|R5CN|ts\.net|workflow/RULES\.md", s)
f.write_text(s)
