"""Reports what is missing or has drifted in the workflow's install, for a repo and for the user.

Usage: python3 -I check.py [--approve-import] <repo>

With `--approve-import` it first marks the import from outside the repo as approved in `~/.claude.json`, so the
repo's first session doesn't stop to ask.

A repo's notes are in its folder of the notes repo (found with `workflow-notes dir`) or, until it moves, in the repo
itself. A moved repo needs no import line and no templates, and its notes have to have left the code repo.

Prints one line per finding, `<kind> <what>`, and nothing when the install is complete and in sync. The kinds:
`user` (the machine's setup), `approve` (the import not yet approved for the repo), `missing` (a file or line the repo lacks,
among them `scripts/check` and the `workflow-land` rows of `AGENTS.md`), `convert` (a copy of the workflow
from before the import, notes left in the code repo of a moved one, or a `scripts/up.sh` to rename to `scripts/up`),
`placeholder` (a template `<...>` still unfilled), `override` (a project agent with the name of a shared one), `drift`
(a repo file that differs from its template).
"""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HOME = Path.home()
STATE = HOME / ".claude.json"
APPROVED = "hasClaudeMdExternalIncludesApproved"
CLAUDE = HOME / ".claude"
WORKFLOW = CLAUDE / "workflow"
IMPORT = "@~/.claude/workflow/RULES.md"
ENV = {"CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH": "2"}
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
# What a moved repo must no longer hold.
MOVED = ("STATUS.md", "plans", "briefs", "LEAD.md")


def user_findings():
    out = []
    for name in ("agents", "hooks", "workflow", "skills/reflect", "skills/install-workflow", "skills/audit-rules", "skills/frontend-design"):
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
    try:
        imported = IMPORT in (CLAUDE / "CLAUDE.md").read_text()
    except OSError:
        imported = False
    if not imported:
        out.append(f"user ~/.claude/CLAUDE.md lacks the import line {IMPORT}")
    for tool in ("workflow-notes", "workflow-checkin", "workflow-lock", "workflow-land"):
        if shutil.which(tool) is None:
            out.append(f"user {tool} not on PATH (programs.claude-workflow.enable in home-manager)")
    return out


def approve_import(repo):
    # Claude Code keeps the answer to its external-import dialog per project, in this file.
    state = json.loads(STATE.read_text())
    project = state.setdefault("projects", {}).setdefault(str(repo), {})
    if project.get(APPROVED) and project.get("hasClaudeMdExternalIncludesWarningShown"):
        return
    project[APPROVED] = True
    project["hasClaudeMdExternalIncludesWarningShown"] = True
    # Claude Code rewrites the file often: write a whole new copy and rename it in, never a partial write.
    fd, tmp = tempfile.mkstemp(dir=STATE.parent, prefix=".claude.json.")
    with os.fdopen(fd, "w") as f:
        json.dump(state, f, indent=2, ensure_ascii=False)
    os.chmod(tmp, STATE.stat().st_mode & 0o777)
    os.replace(tmp, STATE)


def notes_folder(repo):
    """The repo's notes folder, the repo itself while it holds its own notes, or None with neither."""
    script = WORKFLOW / "tools/notes.sh"
    if not script.exists():
        sys.exit(f"{script} is missing: link ~/repos/claude/workflow to ~/.claude/workflow first")
    found = subprocess.run(["bash", str(script), "dir", str(repo)], capture_output=True, text=True)
    folder = Path(found.stdout.rstrip("\n")) if found.returncode == 0 else None
    # A main checkout has a .git and a project's folder in the notes repo has none.
    if folder and not (folder / ".git").exists():
        return folder
    # Notes without the import line still count, so that the line is asked for.
    if folder or (repo / "STATUS.md").exists() or (repo / "plans").exists():
        return repo
    return None


def import_findings(repo):
    agents = repo / "AGENTS.md"
    if not (agents.exists() and IMPORT in agents.read_text()):
        return []
    try:
        project = json.loads(STATE.read_text()).get("projects", {}).get(str(repo), {})
    except (OSError, ValueError):
        project = {}
    if not project.get(APPROVED):
        return ["approve the import isn't approved for this repo yet (run with --approve-import)"]
    return []


def placeholders(template_text):
    return set(re.findall(r"<[^<>`\n]{3,}>", template_text)) - {"<name>", "<item>", "<crate>", "<port>", "<branch>"}


def repo_findings(repo, notes):
    out = []
    moved = notes is not None and notes != repo
    agents = repo / "AGENTS.md"
    claude = repo / "CLAUDE.md"
    if not agents.exists():
        if claude.exists() and not claude.is_symlink():
            out.append("convert CLAUDE.md is a file of its own; move it to AGENTS.md and link CLAUDE.md to it")
        else:
            out.append("missing AGENTS.md")
    else:
        text = agents.read_text()
        if notes == repo and IMPORT not in text:
            out.append(f"missing AGENTS.md lacks the import line {IMPORT}")
        if moved and IMPORT in text:
            out.append("convert AGENTS.md still has the import line")
        for h in SHARED_HEADINGS:
            if re.search(rf"^{re.escape(h)}\s*$", text, re.M):
                out.append(f"convert AGENTS.md still has the shared section '{h}'")
        left = sorted(p for p in placeholders((WORKFLOW / "AGENTS.md").read_text()) if p in text)
        out += [f"placeholder AGENTS.md {p}" for p in left]
        if "workflow-land" not in text:
            out.append("missing AGENTS.md doesn't name workflow-land (rows for --check and landing a branch)")
        if not (claude.is_symlink() and os.readlink(claude) == "AGENTS.md"):
            out.append("missing CLAUDE.md is not a link to AGENTS.md")
    lead = (notes or repo) / "LEAD.md"
    if lead.exists() and re.search(r"^## (Check-ins|Landing branches|How many agents)\s*$", lead.read_text(), re.M):
        out.append("convert LEAD.md still has sections of the shared LEAD.md")

    if notes is None:
        out.append("missing notes folder (workflow-notes init)")
    elif moved:
        for rel in ("STATUS.md", "plans/PLAN.md", "briefs/done"):
            if not (notes / rel).exists():
                out.append(f"missing {rel} in {notes}")
        for rel in MOVED:
            if (repo / rel).exists():
                out.append(f"convert {rel} is still in the code repo; its place is {notes}")
    else:
        for rel in ("STATUS.md", "plans/PLAN.md", "plans/TEMPLATE.md", "briefs/TEMPLATE.md", "briefs/done"):
            if not (repo / rel).exists():
                out.append(f"missing {rel}")
        for rel in ("plans/TEMPLATE.md", "briefs/TEMPLATE.md"):
            mine, theirs = repo / rel, WORKFLOW / rel
            if mine.exists() and mine.read_text() != theirs.read_text():
                out.append(f"drift {rel} differs from ~/.claude/workflow/{rel}")

    check = repo / "scripts/check"
    if not check.exists():
        out.append("missing scripts/check (what workflow-land runs)")
    elif not os.access(check, os.X_OK):
        out.append("missing scripts/check isn't executable")
    if (repo / "scripts/up.sh").exists():
        out.append("convert scripts/up.sh is the old name of scripts/up")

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
        for note in (agents, lead):
            if note.exists() and rel in note.read_text():
                out.append(f"convert {note.name} names {rel}; use {tool}")
    return out


def main():
    args = sys.argv[1:]
    approve = "--approve-import" in args
    args = [a for a in args if a != "--approve-import"]
    if len(args) != 1:
        sys.exit(__doc__)
    repo = Path(args[0]).resolve()
    if not (WORKFLOW / "RULES.md").exists():
        sys.exit("~/.claude/workflow/RULES.md is missing: link ~/repos/claude/workflow to ~/.claude/workflow first")
    if approve:
        approve_import(repo)
    notes = notes_folder(repo)
    approval = import_findings(repo) if notes in (repo, None) else []
    for line in user_findings() + repo_findings(repo, notes) + approval:
        print(line)


if __name__ == "__main__":
    main()
