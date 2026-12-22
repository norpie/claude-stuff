# Brief: a better full-screen image viewer in the app (zoom, pan)

Role: worker. Branch: `worktree-viewer` from `main`. Files it may touch: a new `crates/claude-app/ui/viewer.js`,
`crates/claude-app/ui/transcript.js` (only the viewer code and its callers), `crates/claude-app/ui/index.html`
(the `img-view` element and the script tag), `crates/claude-app/ui/style.css` (the viewer's rules),
`docs/code.md`, this brief. Not `queue.js`: the `attach` worker uses the viewer from there later.

## Where it stands

Not started.

## The deliverable

The viewer today is `openViewer` in `crates/claude-app/ui/transcript.js` (near line 519) and the `img-view`
element: it shows one image fitted to the screen, and a tap or back closes it. Move it to its own
`viewer.js`, exposed as a global (`Viewer.open(url, { label })`), so other screens can use it, and make it
better on a phone:

- pinch to zoom (about 1× to 8×), anchored at the fingers; double-tap to zoom in at that point and again
  to fit;
- drag to pan when zoomed, kept within the image's edges;
- a mouse wheel or trackpad zooms on the desktop build, drag pans;
- back (Android's back and the history state the current code uses) closes it; a tap closes it only at fit
  size, so a tap while zoomed doesn't lose the place; a close button in a corner;
- the image's label or file name and a save button that downloads the image (what the platform allows; on
  Android, to Downloads or the share sheet, whichever the app already has a path for).

Keep the existing callers (`thumbNode`, `toolImages`, the `[Image: <path>]` lines) working through
`Viewer.open`.

## What a good answer looks like

Checked on the Note20 (`workflow-lock --need note20`, `ANDROID_SERIAL`; never the user's S24 or tablet): a
transcript image opens, pinch and double-tap zoom, pan stays in bounds, back and the close button close it,
a tap at fit closes it. Screenshots in `briefs/viewer-shots/`. `docs/code.md` updated.

## Steps

<Written by the worker before any code.>

## Findings
