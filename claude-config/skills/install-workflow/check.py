"""Reports what is missing or has drifted in the workflow's install, for a repo and for the user.

Usage: python3 -I check.py <repo>

Prints one line per finding, `<kind> <what>`, and nothing when the install is complete and in sync. The kinds:
`user` (the machine's setup), `missing` (a file or line the repo lacks), `convert` (a copy of the workflow
from before the import), `placeholder` (a template `<...>` still unfilled), `override` (a project agent with
the name of a shared one), `drift` (a repo file that differs from its template).
"""

import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

HOME = Path.home()
CLAUDE = HOME / ".claude"
WORKFLOW = CLAUDE / "workflow"
IMPORT = "@~/.claude/workflow/RULES.md"
ENV = {
    "BASH_MAX_TIMEOUT_MS": "2700000",
    "BASH_DEFAULT_TIMEOUT_MS": "120000",
    "CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH": "2",
}
# Headings of the shared rules: a repo's AGENTS.md with one of these still holds a copy of them.
SHARED_HEADINGS = (
    "## Plans and status",
    "## Rules",
    "## Working in parallel",
    "## When work is stuck",
    "## Settings the template assumes",
    "## Settings the notes assume",
)
# Copies the repo kept from before the tools were packaged.
OLD_TOOLS = {"tools/checkin.sh": "workflow-checkin", "tools/lock.sh": "workflow-lock"}
NOTES = ("AGENTS.md", "LEAD.md")


def user_findings():
    out = []
    for name in ("agents", "hooks", "workflow", "skills/reflect", "skills/install-workflow"):
        if not (CLAUDE / name).exists():
            out.append(f"user ~/.claude/{name} is missing (link it from ~/repos/claude)")
    try:
        env = json.loads((CLAUDE / "settings.json").read_text()).get("env", {})
    except (OSError, ValueError) as e:
        env = {}
        out.append(f"user ~/.claude/settings.json unreadable: {e}")
    for key, want in ENV.items():
        if env.get(key) != want:
            out.append(f"user settings env {key} is {env.get(key)!r}, want {want!r}")
    for tool in ("workflow-checkin", "workflow-lock"):
        if shutil.which(tool) is None:
            out.append(f"user {tool} not on PATH (programs.claude-workflow.enable in home-manager)")
    return out


def placeholders(template_text):
    return set(re.findall(r"<[^<>`\n]{3,}>", template_text)) - {"<name>", "<item>", "<crate>", "<port>"}


def repo_findings(repo):
    out = []
    agents = repo / "AGENTS.md"
    claude = repo / "CLAUDE.md"
    if not agents.exists():
        if claude.exists() and not claude.is_symlink():
            out.append("convert CLAUDE.md is a file of its own; move it to AGENTS.md and link CLAUDE.md to it")
        else:
            out.append("missing AGENTS.md")
    else:
        text = agents.read_text()
        if IMPORT not in text:
            out.append(f"missing AGENTS.md lacks the import line {IMPORT}")
        for h in SHARED_HEADINGS:
            if re.search(rf"^{re.escape(h)}\s*$", text, re.M):
                out.append(f"convert AGENTS.md still has the shared section '{h}'")
        left = sorted(p for p in placeholders((WORKFLOW / "AGENTS.md").read_text()) if p in text)
        out += [f"placeholder AGENTS.md {p}" for p in left]
        if not (claude.is_symlink() and os.readlink(claude) == "AGENTS.md"):
            out.append("missing CLAUDE.md is not a link to AGENTS.md")
    lead = repo / "LEAD.md"
    if lead.exists() and re.search(r"^## (Check-ins|Landing branches|How many agents)\s*$", lead.read_text(), re.M):
        out.append("convert LEAD.md still has sections of the shared LEAD.md")

    for rel in ("STATUS.md", "plans/PLAN.md", "plans/TEMPLATE.md", "briefs/TEMPLATE.md", "briefs/done"):
        if not (repo / rel).exists():
            out.append(f"missing {rel}")
    for rel in ("plans/TEMPLATE.md", "briefs/TEMPLATE.md"):
        mine, theirs = repo / rel, WORKFLOW / rel
        if mine.exists() and mine.read_text() != theirs.read_text():
            out.append(f"drift {rel} differs from ~/.claude/workflow/{rel}")

    ignored = subprocess.run(
        ["git", "-C", str(repo), "check-ignore", "-q", ".claude/worktrees/x"], capture_output=True
    )
    if ignored.returncode != 0:
        out.append("missing .gitignore lacks .claude/worktrees/")

    shared = {p.stem for p in (CLAUDE / "agents").glob("*.md")}
    for p in sorted((repo / ".claude/agents").glob("*.md")):
        if p.stem in shared:
            same = p.read_text() == (CLAUDE / "agents" / p.name).read_text()
            out.append(f"override .claude/agents/{p.name} {'is identical to' if same else 'differs from'} the shared one")
    hook = repo / ".claude/hooks/spawn-helpers-only.sh"
    if hook.exists():
        out.append("convert .claude/hooks/spawn-helpers-only.sh is a copy of the shared hook")
    for rel, tool in OLD_TOOLS.items():
        if (repo / rel).exists():
            out.append(f"convert {rel} is a copy of {tool}")
        for note in NOTES:
            if (repo / note).exists() and rel in (repo / note).read_text():
                out.append(f"convert {note} names {rel}; use {tool}")
    return out


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    repo = Path(sys.argv[1]).resolve()
    if not (WORKFLOW / "RULES.md").exists():
        sys.exit("~/.claude/workflow/RULES.md is missing: link ~/repos/claude/workflow to ~/.claude/workflow first")
    for line in user_findings() + repo_findings(repo):
        print(line)


if __name__ == "__main__":
    main()
