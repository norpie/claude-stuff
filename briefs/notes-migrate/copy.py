"""copy.py <repo path under ~/repos> <file with `git ls-files -z` of its notes> [--keep-templates]

Copies one repo's tracked notes into the notes repo: images to files/<brief>/ with their links updated,
STATUS.md last. Prints a summary and writes <list>.commit, the NUL-separated full paths to commit.
"""
import fnmatch, os, re, shutil, sys
from collections import Counter
from pathlib import Path

REPOS = Path("/home/norpie/repos")
rel, lst = sys.argv[1], Path(sys.argv[2])
keep_templates = "--keep-templates" in sys.argv
src, dst = REPOS / rel, REPOS / "notes" / rel
IMG = {".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".mp4", ".webm"}
paths = [p for p in lst.read_bytes().decode().split("\0") if p]
assert "STATUS.md" in paths
assert not (dst / "STATUS.md").exists(), "already moved"

stems = sorted({Path(p).stem for p in paths if re.fullmatch(r"briefs/(done/)?[^/]+\.md", p)}, key=len, reverse=True)
odd = Counter()


def folder_for(name):
    """The brief a loose image belongs to: the longest brief name that starts its own."""
    for s in stems:
        if name == s or name.startswith((s + "-", s + ".", s + "_")):
            return s
    return None


def image_target(p):
    m = re.match(r"briefs/(?:done/)?(.+)", p)
    if not m:
        return "files/" + p
    rest = m[1]
    if "/" in rest:
        return "files/" + rest
    d = folder_for(rest)
    if d is None:
        d = rest.split("-")[0].split(".")[0]
        odd[d] += 1
    return f"files/{d}/{rest}"


images = {p: image_target(p) for p in paths if Path(p).suffix.lower() in IMG}
assert len(set(images.values())) == len(images), "two images share a target"
text = [p for p in paths if p not in images and p != "STATUS.md"]
if not keep_templates:
    text = [p for p in text if p not in ("plans/TEMPLATE.md", "briefs/TEMPLATE.md")]


def strip(p):
    return re.sub(r"^briefs/(done/)?", "", p)


by_name = {strip(p): t for p, t in images.items() if p.startswith("briefs/")}
image_dirs, text_dirs = set(), set()
for group, acc in ((by_name, image_dirs), ([strip(p) for p in text if p.startswith("briefs/")], text_dirs)):
    for n in group:
        while "/" in n:
            n = n.rsplit("/", 1)[0]
            acc.add(n)
only_images = image_dirs - text_dirs
changed, left = Counter(), []


def expand(pattern):
    m = re.search(r"\{([^{}]*)\}", pattern)
    if not m:
        return [pattern]
    return [x for o in m[1].split(",") for x in expand(pattern[: m.start()] + o + pattern[m.end():])]


def fix(m):
    name = m[1]
    bare = name.rstrip("/.")
    if bare in only_images:
        changed["dir"] += 1
        return "files/" + name
    if not re.search(r"\.(png|jpe?g|gif|webp|bmp|mp4|webm)$", name):
        return m[0]
    globs = [re.sub(r"<[^>]*>", "*", g) for g in expand(name)]
    hits = {by_name[n] for n in by_name for g in globs if fnmatch.fnmatch(n, g)}
    if "/" in name:
        if hits or name.split("/")[0] in image_dirs:
            changed["image"] += 1
            return "files/" + name
    else:
        dirs = {h.split("/")[1] for h in hits}
        if len(dirs) == 1:
            changed["image"] += 1
            return f"files/{dirs.pop()}/{name}"
    left.append(m[0])
    return m[0]


REF = re.compile(r"(?<![\w/-])(?:\./)?briefs/(?:done/)?([\w.*{},<>/-]*[\w*}>/])")


def put(p):
    out = dst / p
    out.parent.mkdir(parents=True, exist_ok=True)
    if p.endswith(".md"):
        old = (src / p).read_text()
        new = REF.sub(fix, old) if images else old
        out.write_text(new)
    else:
        shutil.copy2(src / p, out, follow_symlinks=False)


for p, t in images.items():
    out = dst / t
    out.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(src / p, out)
    assert out.stat().st_size == (src / p).stat().st_size
for p in text:
    put(p)
put("STATUS.md")
lst.with_suffix(".commit").write_bytes(b"\0".join(os.fsencode(dst / p) for p in text + ["STATUS.md"]))

print(f"{rel}: {len(text) + 1} files for git, {len(images)} images, links changed {dict(changed)}")
if odd:
    print("  images with no brief of their name:", dict(odd))
if left:
    print("  image references left:", sorted(set(left)))
tracked = set(paths)
extra = [str(f.relative_to(src)) for d in ("plans", "briefs", "reflections", "investigations")
         for f in (src / d).rglob("*") if not f.is_dir() and str(f.relative_to(src)) not in tracked]
if extra:
    print("  untracked in the notes folders, not copied:", len(extra), extra[:20])
